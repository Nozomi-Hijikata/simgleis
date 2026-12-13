use crate::input::Input;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{fs::File, net::TcpListener, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::{Child, Command},
    time::{Instant, sleep, timeout},
};

pub const NORMAL: Duration = Duration::from_secs(30);

// Every invocation owns a new process group, including the Node helper's children.
pub struct Group(Child);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0.id() {
            // SAFETY: the unreaped child is the leader of this private group.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}

fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if tool == "serve-sim" {
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("SERVE_SIM_") {
                cmd.env_remove(name);
            }
        }
        cmd.env("SERVE_SIM_CONTROL", "0");
    }
    cmd
}

pub async fn run(tool: &str, args: &[&str], limit: Duration) -> Result<String> {
    let action = args.first().copied().unwrap_or("");
    let mut child = Group(
        command(tool)
            .args(args)
            .spawn()
            .with_context(|| format!("cannot start {tool}"))?,
    );
    let mut stdout = child.0.stdout.take().unwrap();
    let mut stderr = child.0.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (status, _, _) = timeout(limit, async {
        tokio::try_join!(
            child.0.wait(),
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err)
        )
    })
    .await
    .with_context(|| format!("{tool} {action} timed out"))??;
    ensure!(
        status.success(),
        "{tool} {action} {status}: {}",
        String::from_utf8_lossy(&err).trim()
    );
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

pub async fn sim(args: &[&str]) -> Result<String> {
    let limit = if args.first() == Some(&"bootstatus") {
        Duration::from_secs(120)
    } else {
        NORMAL
    };
    run("xcrun", &[&["simctl"][..], args].concat(), limit).await
}

pub struct Helper {
    child: Option<Group>,
    pub port: u16,
    pub input: Input,
    pub video: bool,
    url: String,
    device: String,
}

impl Helper {
    pub async fn start(id: &str, dir: &Path) -> Result<Self> {
        let port = TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port()
            .to_string();
        let log = File::create(dir.join("helper.log"))?;
        let mut child = Group(
            command("serve-sim")
                .args(["--no-preview", "--quiet", "--port", &port, id])
                .stderr(log)
                .spawn()?,
        );
        let mut lines = BufReader::new(child.0.stdout.take().unwrap()).lines();
        let line = timeout(NORMAL, lines.next_line())
            .await
            .context("helper startup timed out")??
            .context("helper exited before readiness (see helper.log)")?;
        let ready: Value =
            serde_json::from_str(&line).context("invalid serve-sim readiness JSON")?;
        ensure!(
            ready["device"] == id,
            "unexpected helper device: {}",
            ready["device"]
        );
        let port = ready["port"]
            .as_u64()
            .filter(|p| (1..=65535).contains(p))
            .context("invalid helper port")?;
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Self {
            child: Some(child),
            input: if ready["wsUrl"].is_string() {
                Input::Direct(Box::default())
            } else {
                Input::Cli
            },
            video: ready["streamUrl"].is_string(),
            ..Self::attach(id, port as u16)
        })
    }

    pub fn attach(id: &str, port: u16) -> Self {
        Self {
            child: None,
            input: Input::Cli,
            video: false,
            port,
            url: format!("http://127.0.0.1:{port}"),
            device: id.to_owned(),
        }
    }

    pub async fn exited(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.0.wait().await;
        }
    }

    pub async fn request(&mut self, args: &[&str], limit: Duration) -> Result<String> {
        if let Some(child) = &mut self.child {
            ensure!(
                child.0.try_wait()?.is_none(),
                "helper exited (see helper.log)"
            );
        }
        let target = ["--url", self.url.as_str(), "-d", self.device.as_str()];
        run("serve-sim", &[args, &target].concat(), limit).await
    }

    pub async fn tap(&mut self, point: [f64; 2]) -> Result<()> {
        self.tap_point(point, false).await
    }

    pub async fn tap_point(&mut self, [x, y]: [f64; 2], raw: bool) -> Result<()> {
        match &mut self.input {
            Input::Direct(channel) => {
                return channel.tap(self.port, &self.device, [x, y], raw).await;
            }
            Input::Supervisor(address) => return Input::forward(address, [x, y], raw).await,
            Input::Cli => ensure!(!raw, "live input requires a persistent channel"),
        }
        self.request(&["tap", &x.to_string(), &y.to_string()], NORMAL)
            .await?;
        Ok(())
    }

    pub async fn tap_id(&mut self, identifier: &str) -> Result<()> {
        let snap: Value = serde_json::from_str(&self.request(&["ax"], NORMAL).await?)?;
        let mut matches = snap["elements"]
            .as_array()
            .context("missing AX elements")?
            .iter()
            .filter(|e| e["id"] == identifier);
        let element = matches
            .next()
            .context("no matching accessibility element")?;
        ensure!(
            matches.next().is_none(),
            "ambiguous accessibility identifier"
        );
        ensure!(element["enabled"] == true, "element is disabled");
        let center = |axis: &str, extent: &str| -> Result<f64> {
            let origin = element["frame"][axis]
                .as_f64()
                .context("missing element position")?;
            let size = element["frame"][extent]
                .as_f64()
                .context("missing element size")?;
            let screen = snap["screen"][extent]
                .as_f64()
                .context("missing screen dimensions")?;
            ensure!(size > 0.0 && screen > 0.0, "invalid dimensions");
            let value = (origin + size / 2.0) / screen;
            ensure!((0.0..=1.0).contains(&value), "element center is off screen");
            Ok(value)
        };
        self.tap([center("x", "width")?, center("y", "height")?])
            .await
    }

    pub async fn wait_for(&mut self, id: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("wait_timeout: {id}");
            }
            let raw = match self.request(&["ax"], remaining).await {
                Err(_) if Instant::now() >= deadline => bail!("wait_timeout: {id}"),
                result => result?,
            };
            let snap: Value = serde_json::from_str(&raw)?;
            let elements = snap["elements"]
                .as_array()
                .context("expected serve-sim AX elements")?;
            if elements.iter().any(|v| v["id"] == id) {
                return Ok(());
            }
            sleep(
                Duration::from_millis(250).min(deadline.saturating_duration_since(Instant::now())),
            )
            .await;
        }
    }

    pub async fn stop(mut self) {
        if let Some(child) = &mut self.child
            && let Some(pid) = child.0.id()
        {
            // SAFETY: only signal this invocation's process group.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
            if timeout(Duration::from_secs(2), child.0.wait())
                .await
                .is_err()
            {
                drop(self);
            }
        }
    }
}
