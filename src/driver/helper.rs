use super::{Group, Input, NORMAL, command, run};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::process::Stdio;
use std::{fs::File, net::TcpListener, path::Path, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    time::{Instant, sleep, timeout},
};

pub struct Helper {
    child: Option<Group>,
    pub(crate) ax: Option<super::Ax>,
    pub port: u16,
    pub input: Input,
    pub video: bool,
    pub(crate) frames: super::video::Video,
    url: String,
    device: String,
}

impl Helper {
    pub async fn start(id: &str, dir: &Path) -> Result<Self> {
        for attempt in 0..3 {
            match Self::start_once(id, dir).await {
                Err(err)
                    if attempt < 2
                        && std::fs::read_to_string(dir.join("helper.log")).is_ok_and(|log| {
                            log.contains("EADDRINUSE") || log.contains("Address already in use")
                        }) =>
                {
                    eprintln!("retrying helper after port collision: {err:#}");
                    sleep(Duration::from_millis(25)).await;
                }
                other => return other,
            }
        }
        unreachable!()
    }

    async fn start_once(id: &str, dir: &Path) -> Result<Self> {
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
            ax: ready["wsUrl"].is_string().then(super::Ax::default),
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
            ax: None,
            input: Input::Cli,
            video: false,
            frames: Default::default(),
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

    pub async fn snapshot(&mut self, limit: Duration) -> Result<Value> {
        if let Some(client) = &self.ax {
            return timeout(limit, client.read(self.port, &self.device))
                .await
                .context("AX request timed out")?;
        }
        Ok(serde_json::from_str(&self.request(&["ax"], limit).await?)?)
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

    pub async fn type_text(&self, text: &str) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let mut child = Group(
            command("serve-sim")
                .args(["type", "--stdin", "--url", &self.url, "-d", &self.device])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        timeout(NORMAL, async {
            let mut pipe = child.0.stdin.take().context("missing stdin")?;
            pipe.write_all(text.as_bytes()).await?;
            drop(pipe);
            ensure!(child.0.wait().await?.success(), "typing failed");
            Ok(())
        })
        .await?
    }
    pub async fn tap(&mut self, point: [f64; 2]) -> Result<()> {
        self.tap_point(point, false).await
    }

    pub async fn tap_point(&mut self, [x, y]: [f64; 2], raw: bool) -> Result<()> {
        match &mut self.input {
            Input::Direct(channel) => {
                return channel.tap(self.port, &self.device, [x, y], raw).await;
            }
            Input::Local(tx) => return super::Tap::send(tx, [x, y], raw).await,
            Input::Supervisor(address) => return Input::forward(address, [x, y], raw).await,
            Input::Cli => ensure!(!raw, "live input requires a persistent channel"),
        }
        self.request(&["tap", &x.to_string(), &y.to_string()], NORMAL)
            .await?;
        Ok(())
    }

    pub async fn tap_id(&mut self, identifier: &str) -> Result<()> {
        let snap = self.snapshot(NORMAL).await?;
        self.tap(element_center(&snap, identifier)?).await
    }

    pub(crate) fn changes(&self) -> super::video::Changes {
        super::video::Changes::new(
            self.video
                .then(|| self.frames.subscribe(self.port, &self.device)),
        )
    }
    pub async fn wait_for(&mut self, id: &str) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut changes = None;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!("wait_timeout: {id}");
            }
            let snap = match self.snapshot(remaining).await {
                Err(_) if Instant::now() >= deadline => bail!("wait_timeout: {id}"),
                result => result?,
            };

            let elements = snap["elements"]
                .as_array()
                .context("expected serve-sim AX elements")?;
            if elements.iter().any(|v| v["id"] == id) {
                anyhow::ensure!(
                    snap["errors"].as_array().is_none_or(Vec::is_empty),
                    "incomplete AX observation"
                );
                return Ok(snap);
            }
            changes
                .get_or_insert_with(|| self.changes())
                .pause(
                    Duration::from_millis(250)
                        .min(deadline.saturating_duration_since(Instant::now())),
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

pub(crate) fn element_center(snap: &Value, identifier: &str) -> Result<[f64; 2]> {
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
    center(snap, element)
}

pub(crate) fn center(snap: &Value, element: &Value) -> Result<[f64; 2]> {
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
    Ok([center("x", "width")?, center("y", "height")?])
}

#[cfg(test)]
mod tests;
