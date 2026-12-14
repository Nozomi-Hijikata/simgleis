//! A foreground serve-sim process owned by a small supervisor per active lease.
//! Clients hold the lane lock. Only the supervisor holds helper.lock, including
//! while starting or stopping. Never signal a PID read from the filesystem.
use super::{Entry, Phase, Registry, lock};
use crate::driver::{Helper, NORMAL};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use tokio::sync::watch;
use uuid::Uuid;

use crate::driver::Input;
use std::{fs::TryLockError, process::Stdio, time::Duration};
use tokio::net::TcpListener;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::{sleep, timeout},
};

#[derive(Serialize, Deserialize)]
struct Endpoint {
    lease: String,
    device: String,
    port: u16,
    #[serde(default)]
    socket: Option<(u16, [u8; 16])>,
    #[serde(default)]
    video: bool,
}

impl Endpoint {
    fn attach(self) -> Helper {
        let mut helper = Helper::attach(&self.device, self.port);
        if let Some(address) = self.socket {
            helper.input = Input::Supervisor(address);
        }
        helper.video = self.video;
        helper
    }
}

fn running(dir: &Path) -> Result<bool> {
    let file = File::open(dir.join("helper.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) async fn drain(reg: &Registry, entry: &Entry) -> Result<()> {
    let Some(id) = &entry.udid else { return Ok(()) };
    let dir = reg.root.join(format!("logs-{id}"));
    if !dir.join("helper.lock").try_exists()? {
        return Ok(());
    }
    timeout(NORMAL + Duration::from_secs(4), async {
        while running(&dir)? {
            sleep(Duration::from_millis(30)).await;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("previous input helper did not stop")?
}

pub(super) async fn connect(reg: &Registry, entry: &Entry, id: &str) -> Result<Helper> {
    let dir = reg.root.join(format!("logs-{id}"));
    fs::create_dir_all(&dir)?;
    let path = dir.join("endpoint");
    if let Ok(raw) = fs::read(&path)
        && let Ok(ep) = serde_json::from_slice::<Endpoint>(&raw)
        && ep.lease == entry.lease
        && ep.device == id
        && ep.port != 0
        && running(&dir)?
    {
        return Ok(ep.attach());
    }

    drain(reg, entry).await?;
    // A stale file from an interrupted supervisor must never be published again.
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let port = if let Some(abort) = reg.shutdown.clone() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (reg, key, lease) = (reg.clone(), entry.key.clone(), entry.lease.clone());
        tokio::spawn(async move {
            if let Err(e) = run(reg, key, lease, abort, Some(tx)).await {
                eprintln!("helper: {e:#}");
            }
        });
        timeout(NORMAL + Duration::from_secs(3), rx)
            .await?
            .context("helper startup failed, see simgleis daemon logs")?
    } else {
        let mut supervisor = Command::new(env::current_exe()?)
            .args(["__helper", &entry.key, &entry.lease])
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(File::create(dir.join("supervisor.log"))?)
            .spawn()?;
        let mut lines = BufReader::new(supervisor.stdout.take().unwrap()).lines();
        let line = timeout(NORMAL + Duration::from_secs(3), lines.next_line())
            .await??
            .with_context(|| format!("input helper failed, see {}", dir.display()))?;
        let port = line.parse::<u16>()?;
        ensure!(port != 0 && running(&dir)?, "input helper unavailable");
        tokio::spawn(async move {
            let _ = supervisor.wait().await;
        });
        port
    };
    let ep: Endpoint = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        ep.port == port && ep.device == id && ep.lease == entry.lease,
        "helper changed during startup"
    );
    Ok(ep.attach())
}

pub(crate) async fn supervise(
    key: String,
    lease: String,
    abort: watch::Receiver<bool>,
) -> Result<bool> {
    run(Registry::open().await?, key, lease, abort, None).await
}
async fn run(
    reg: Registry,
    key: String,
    lease: String,
    mut abort: watch::Receiver<bool>,
    ready: Option<tokio::sync::oneshot::Sender<u16>>,
) -> Result<bool> {
    let entry = reg.get(&key).await?.context("missing lane")?;
    let id = entry.udid.as_deref().context("missing device")?;
    let dir = reg.root.join(format!("logs-{id}"));
    let _guard = lock(&dir.join("helper.lock"))?;
    let current = || async {
        entry.reload(&reg).await.is_ok_and(|e| {
            e.lease == lease && e.udid == entry.udid && e.phase == Phase::Ready && !e.expired()
        })
    };
    ensure!(current().await, "inactive lease");
    let token = *Uuid::new_v4().as_bytes();
    let mut helper = Helper::start(id, &dir).await?;

    let path = dir.join("endpoint");
    let result = async {
        ensure!(current().await, "lease changed during startup");
        let listener = if matches!(helper.input, Input::Direct(_)) {
            Some(TcpListener::bind(("127.0.0.1", 0)).await?)
        } else {
            None
        };
        let socket = listener.as_ref()
            .map(TcpListener::local_addr)
            .transpose()?
            .map(|addr| (addr.port(), token));
        crate::atomic::write(
            &path,
            &Endpoint {
                lease: lease.clone(),
                device: id.to_owned(),
                port: helper.port,
                socket,
                video: helper.video,
            },
        )?;
        if let Some(tx) = ready {
            let _ = tx.send(helper.port);
        } else {
            writeln!(std::io::stdout(), "{}", helper.port)?;
        }

        loop {
            tokio::select! {
                peer = async { listener.as_ref().unwrap().accept().await }, if listener.is_some() => {
                    let (peer, _) = peer?;
                    if let Input::Direct(channel) = &mut helper.input
                        && let Err(err) = channel.serve(peer, helper.port, id, token, current).await
                    {
                        eprintln!("{err:#}");
                    }
                }
                _ = helper.exited() => break,
                _ = abort.changed() => break,
                _ = sleep(Duration::from_millis(250)) => if !current().await {break},
            }
        }
        Ok(true)
    }
    .await;
    let _ = fs::remove_file(path);
    helper.stop().await;
    result
}
