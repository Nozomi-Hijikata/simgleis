//! A foreground serve-sim process owned by a small supervisor per active lease.
//! Clients hold the lane lock. Only the supervisor holds helper.lock, including
//! while starting or stopping. Never signal a PID read from the filesystem.
use super::*;
use std::{fs::TryLockError, process::Stdio, time::Duration};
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
        return Ok(Helper::attach(id, ep.port));
    }

    drain(reg, entry).await?;
    // A stale file from an interrupted supervisor must never be published again.
    if path.try_exists()? {
        fs::remove_file(&path)?;
    }
    let mut supervisor = Command::new(env::current_exe()?)
        .args(["__helper", &entry.key, &entry.lease])
        .env("TOKIO_WORKER_THREADS", "1")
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
    Ok(Helper::attach(id, port))
}

pub(crate) async fn supervise(
    key: String,
    lease: String,
    mut abort: watch::Receiver<bool>,
) -> Result<bool> {
    let reg = Registry::open()?;
    let guard = reg.guard()?;
    let entry = reg
        .entries()?
        .into_iter()
        .find(|e| e.key == key)
        .context("missing lane")?;
    drop(guard);
    let id = entry.udid.as_deref().context("missing device")?;
    let dir = reg.root.join(format!("logs-{id}"));
    let _guard = lock(&dir.join("helper.lock"))?;
    let current = || {
        entry.reload(&reg).is_ok_and(|e| {
            e.lease == lease && e.udid == entry.udid && e.phase == Phase::Ready && !e.expired()
        })
    };
    ensure!(current(), "inactive lease");
    let mut helper = Helper::start(id, &dir).await?;
    let path = dir.join("endpoint");
    let result = async {
        ensure!(current(), "lease changed during startup");
        store::write(
            &path,
            &Endpoint {
                lease: lease.clone(),
                device: id.to_owned(),
                port: helper.port,
            },
        )?;
        writeln!(std::io::stdout(), "{}", helper.port)?;

        loop {
            tokio::select! {
                _ = helper.exited() => break,
                _ = abort.changed() => break,
                _ = sleep(Duration::from_millis(250)) => if !current() {break},
            }
        }
        Ok(true)
    }
    .await;
    let _ = fs::remove_file(path);
    helper.stop().await;
    result
}
