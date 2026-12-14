//! One private socket per registry. One request per connection makes EOF a
//! cancellation signal. Only connection establishment can be retried.
use anyhow::{Context, Result, bail, ensure};
use runtime::lanes::{Action, Owner, Registry, dispatch};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::Path,
    process::Stdio,
    rc::Rc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
    task::JoinSet,
    time::{sleep, timeout},
};

mod transport;
use transport::Stream;
const SOCKET: &str = "runtime.sock";
const MAX: usize = 8 * 1024 * 1024;
const VERSION: u8 = 1;

#[derive(clap::Subcommand)]
pub enum Command {
    /// Start the runtime if needed.
    Start,
    /// Print the current PID and protocol, or stopped.
    Status,
    /// Drain active requests and stop the runtime.
    Stop,
    /// Disconnect dashboards and restart with the current environment.
    Restart,
    /// Show runtime diagnostics.
    Logs,
    #[command(hide = true)]
    Serve,
}

#[derive(Serialize, Deserialize)]
enum Request {
    Status,
    Stop,
    Run(Run),
    NativeRun(Run),
    FfiRun(Run),
}
#[derive(Serialize, Deserialize)]
struct Run {
    owner: Owner,
    name: String,
    action: Box<Action>,
    mcp: bool,
    recording: bool,
    limits: Option<runtime::capacity::Limits>,
}
type Reply = std::result::Result<String, String>;

fn supported(op: &Action) -> bool {
    match op {
        Action::Up { .. }
        | Action::Status
        | Action::Renew { watch: false }
        | Action::Observe { since: None, .. }
        | Action::Resume
        | Action::Sequence { .. }
        | Action::Graph
        | Action::Install { .. }
        | Action::Launch { .. }
        | Action::Terminate { .. }
        | Action::Inspect { .. }
        | Action::Tap { record: None, .. }
        | Action::TapId { record: None, .. }
        | Action::Swipe { .. }
        | Action::Type { .. }
        | Action::Wait { .. }
        | Action::Release { .. } => true,
        #[cfg(feature = "dashboard")]
        Action::Dashboard { .. } => true,
        _ => false,
    }
}
pub fn enabled(op: &Action) -> bool {
    supported(op)
        && env::var_os("SIMGLEIS_TRACE_FILE").is_none()
        && env::var_os("SIMGLEIS_DAEMON").is_none_or(|s| s != "0")
}
fn root() -> Result<std::path::PathBuf> {
    let root = Registry::root()?;
    let meta = root.symlink_metadata()?;
    // SAFETY: geteuid takes no pointers or arguments.
    ensure!(
        meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "expected a private registry directory (0700)"
    );
    Ok(root)
}
async fn write(s: &mut Stream, value: &impl Serialize) -> Result<()> {
    let data = serde_json::to_vec(&(VERSION, value))?;
    ensure!(data.len() <= MAX, "runtime message too large");
    s.write_u32(data.len() as u32).await?;
    s.write_all(&data).await?;
    Ok(())
}
async fn read<T: serde::de::DeserializeOwned>(s: &mut Stream) -> Result<T> {
    let size = s.read_u32().await? as usize;
    ensure!(size <= MAX, "runtime message too large");
    let mut buf = vec![0; size];
    s.read_exact(&mut buf).await?;
    let (version, data): (u8, T) = serde_json::from_slice(&buf)?;
    ensure!(
        version == VERSION,
        "incompatible runtime, run simgleis daemon restart"
    );
    Ok(data)
}
async fn connect(dir: &Path) -> Result<Option<Stream>> {
    match transport::connect(&dir.join(SOCKET)).await {
        Ok(s) => Ok(Some(s)),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}
fn lock(dir: &Path, file: &str) -> Result<File> {
    let f = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(file))?;
    f.try_lock()?;
    Ok(f)
}
async fn start(dir: &Path) -> Result<Stream> {
    let mut guard = None;
    for _ in 0..250 {
        if let Some(stream) = connect(dir).await? {
            return Ok(stream);
        }
        if guard.is_none()
            && let Ok(f) = lock(dir, "startup.lock")
        {
            guard = Some(f);
            if let Some(stream) = connect(dir).await? {
                return Ok(stream);
            }
            let mut child = std::process::Command::new(env::current_exe()?)
                .env_remove("SIMGLEIS_TRACE_FILE")
                .args(["daemon", "serve"])
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(
                    File::options()
                        .append(true)
                        .create(true)
                        .open(dir.join("runtime.log"))?,
                )
                .spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        sleep(Duration::from_millis(20)).await;
    }
    bail!("daemon startup timed out, see simgleis daemon logs")
}
async fn exchange(s: &mut Stream, req: Request) -> Result<String> {
    write(s, &req).await?;
    read::<Reply>(s)
        .await
        .context("daemon disconnected, check lane state before retrying")?
        .map_err(anyhow::Error::msg)
}
pub async fn call(
    owner: Owner,
    name: &str,
    mut action: Action,
    mut abort: watch::Receiver<bool>,
    mcp: bool,
) -> Result<String> {
    if let Action::Install { app } = &mut action {
        *app = app.canonicalize()?;
    }
    #[cfg(feature = "dashboard")]
    let dashboard = matches!(action, Action::Dashboard { .. });
    let native = runtime::backend::native()?;
    let mut s = start(&root()?).await?;
    ensure!(!*abort.borrow(), "cancelled");
    let limits = match &action {
        Action::Status | Action::Up { .. } => Some(runtime::capacity::Limits::current()?),
        #[cfg(feature = "dashboard")]
        Action::Dashboard { .. } => Some(runtime::capacity::Limits::current()?),
        _ => None,
    };
    let run = Run {
        limits,
        owner,
        name: name.into(),
        action: Box::new(action),
        mcp,
        recording: env::var_os("SIMGLEIS_STATS").is_none_or(|v| v != "0"),
    };
    let request = match native {
        Some(runtime::backend::Mode::Ffi) => Request::FfiRun(run),
        Some(runtime::backend::Mode::Ipc) => Request::NativeRun(run),
        None => Request::Run(run),
    };
    let text = tokio::select! {
        result = exchange(&mut s, request) => result?,
        _ = abort.changed() => bail!("interrupted"),
    };
    #[cfg(feature = "dashboard")]
    if dashboard {
        println!("{text}");
        tokio::select! {
            _ = abort.wait_for(|v| *v) => {},
            _ = s.read_u8() => bail!("dashboard stopped"),
        }
        return Ok(String::new());
    }
    Ok(text)
}

pub async fn manage(cmd: Command, abort: watch::Receiver<bool>) -> Result<bool> {
    let dir = root()?;
    if matches!(cmd, Command::Serve) {
        return serve(&dir, abort).await.map(|_| true);
    }
    if matches!(cmd, Command::Logs) {
        let path = dir.join("runtime.log");
        if path.exists() {
            print!("{}", fs::read_to_string(path)?);
        }
        return Ok(true);
    }
    if matches!(cmd, Command::Stop | Command::Restart) {
        if let Some(mut s) = connect(&dir).await? {
            exchange(&mut s, Request::Stop).await?;
            timeout(Duration::from_secs(35), async {
                while lock(&dir, "runtime.lock").is_err() {
                    sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .context("daemon still draining")?;
        }
        if matches!(cmd, Command::Stop) {
            println!("stopped");
            return Ok(true);
        }
    }
    let mut s = if matches!(cmd, Command::Status) {
        let Some(s) = connect(&dir).await? else {
            println!("stopped");
            return Ok(true);
        };
        s
    } else {
        start(&dir).await?
    };
    println!("{}", exchange(&mut s, Request::Status).await?);
    Ok(true)
}
struct Runtime {
    reg: Registry,

    stop: watch::Sender<bool>,
}
async fn serve(dir: &Path, mut abort: watch::Receiver<bool>) -> Result<()> {
    let _lock = lock(dir, "runtime.lock")?;
    let path = dir.join(SOCKET);
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let mut reg = Registry::open().await?;
    let (shutdown, rx) = watch::channel(false);
    reg.shutdown = Some(rx);
    let (stop, mut stopping) = watch::channel(false);
    let state = Rc::new(Runtime { reg, stop });
    let listener = transport::Listener::bind(&path).await?;
    let mut peers = JoinSet::new();
    loop {
        tokio::select! {
            _ = abort.changed() => break,
            _ = stopping.changed() => break,
            _ = sleep(Duration::from_secs(300)), if peers.is_empty() => break,
            Some(_) = peers.join_next(), if !peers.is_empty() => {},
            result = listener.accept(), if peers.len() < 128 => {
                let Ok((mut s, proof)) = result else {
                    sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let state = state.clone();
                peers.spawn_local(async move {
                    let check = transport::identify(&mut s, proof);
                    if let Ok(Ok(())) = timeout(Duration::from_secs(2), check).await {
                        let _ = peer(state, s).await;
                    }
                });
            }
        }
    }
    drop(listener);
    fs::remove_file(path)?;
    state.stop.send_replace(true);
    drop(state);
    let _ = timeout(Duration::from_secs(25), async {
        while peers.join_next().await.is_some() {}
    })
    .await;
    shutdown.send_replace(true);
    let _ = timeout(Duration::from_secs(5), shutdown.closed()).await;
    Ok(())
}
async fn peer(state: Rc<Runtime>, mut s: Stream) -> Result<()> {
    let req = timeout(Duration::from_secs(5), read::<Request>(&mut s)).await??;
    let wants_native = match &req {
        Request::FfiRun(_) => Some(runtime::backend::Mode::Ffi),
        Request::NativeRun(_) => Some(runtime::backend::Mode::Ipc),
        _ => None,
    };
    let reply = match req {
        Request::Status => Ok(format!(
            "running pid={} protocol={VERSION}",
            std::process::id()
        )),
        Request::Stop => {
            state.stop.send_replace(true);
            Ok("stopping".into())
        }
        Request::Run(run) | Request::NativeRun(run) | Request::FfiRun(run) => {
            if wants_native != runtime::backend::native()? {
                return write(&mut s, &Reply::Err("driver mismatch. Run simgleis daemon restart with the selected SIMGLEIS_DRIVER".into())).await;
            }
            let Run {
                owner,
                name,
                action,
                mcp,
                recording,
                limits,
            } = run;
            ensure!(
                supported(&action) && protocol::valid_name(&name),
                "invalid runtime request"
            );
            let (tx, rx) = watch::channel(false);
            let mut stop = state.stop.subscribe();
            let mut reg = state.reg.clone();
            reg.recording = recording;
            reg.limits = limits;
            #[cfg(feature = "dashboard")]
            if let Action::Dashboard { port, view_only } = *action {
                let (ready, url) = tokio::sync::oneshot::channel();
                let mut server = Box::pin(dashboard::serve(
                    reg,
                    owner,
                    port,
                    view_only,
                    rx,
                    Some(ready),
                ));
                let result: Reply = tokio::select! {
                    r = &mut server => Err(format!("dashboard startup failed: {r:?}")),
                    v = url => Ok(v?),
                };
                write(&mut s, &result).await?;
                if result.is_ok() {
                    tokio::select! {
                        _ = s.read_u8() => {},
                        _ = stop.changed() => {},
                        r = &mut server => return r,
                    }
                    tx.send_replace(true);
                    let _ = timeout(Duration::from_secs(2), server).await;
                }
                return Ok(());
            }
            let independent = matches!(*action, Action::Status | Action::Wait { .. });
            let route = if independent {
                uuid::Uuid::new_v4().to_string()
            } else {
                name.clone()
            };
            let work = state.reg.actors.enqueue(&route, async move {
                ensure!(!*rx.borrow(), "cancelled");
                dispatch::run(
                    &reg,
                    owner,
                    &name,
                    *action,
                    rx,
                    None,
                    if mcp { "mcp" } else { "cli" },
                )
                .await
            });
            match work {
                Err(e) => Err(e),
                Ok(job) => {
                    tokio::pin!(job);
                    tokio::select! {
                        result = &mut job => result,
                        _ = s.read_u8() => { tx.send_replace(true); job.await },
                        _ = stop.changed() => { tx.send_replace(true); job.await },
                    }
                }
            }
        }
    };
    write(&mut s, &reply.map_err(|e| format!("{e:#}"))).await
}
