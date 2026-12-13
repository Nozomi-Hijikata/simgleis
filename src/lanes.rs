//! Persistent simulators. The catalog lock covers admission and lookup, never device I/O.
//! A separate lock per device serializes commands, recycling and lease transitions.
mod database;
mod metrics;
mod screens;
pub(crate) mod warm;
use crate::{
    capacity::Capacity,
    dashboard,
    plan::valid_name,
    process::{Helper, NORMAL, sim},
    store,
};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
pub use screens::Screens;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    io::Write,
    num::NonZeroU64,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Args)]
pub struct Selector {
    /// Explicit lane name. Defaults to the current worktree and agent.
    #[arg(long, alias = "name", global = true)]
    pub lane: Option<String>,
    /// Distinguish agents sharing a worktree. Also settable via SIMGLEIS_AGENT.
    #[arg(long, global = true)]
    pub agent: Option<String>,
}
#[derive(Args, Default)]
pub struct Spec {
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    runtime: Option<String>,
}
#[derive(Subcommand)]
pub enum Action {
    /// Acquire or resume a background simulator.
    #[command(alias = "acquire")]
    Up {
        #[command(flatten)]
        spec: Spec,
        /// Lease duration in seconds. Defaults to one hour.
        #[arg(long)]
        ttl: Option<NonZeroU64>,
        /// Allow other local dashboard owners to view and operate this lane.
        #[arg(long, conflicts_with = "private")]
        share: bool,
        /// Revoke dashboard sharing.
        #[arg(long)]
        private: bool,
    },
    /// List all managed devices and available capacity as JSON.
    #[command(alias = "list")]
    Status,
    /// Summarize recent operations by lane, origin and command.
    Stats {
        #[arg(long, default_value_t=1000, value_parser=clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
    },
    /// Export recent operations as Chrome Trace Event JSON.
    Trace {
        #[arg(long, default_value_t=1000, value_parser=clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
    },
    /// Extend the current lease.
    Renew,
    /// Install a prebuilt Simulator app.
    Install { app: PathBuf },
    /// Launch a bundle, optionally followed by -- and app arguments.
    Launch {
        bundle: String,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Terminate a running app.
    Terminate { bundle: String },
    /// Query the accessibility tree.
    Inspect {
        /// Return screen dimensions and all exact matches for one accessibility identifier.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        id: Option<String>,
    },
    /// Tap normalized coordinates on the current device.
    Tap {
        x: f64,
        y: f64,
        #[arg(skip)]
        raw: bool,
        /// Verify this identifier within ten seconds while holding the lane lock.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        wait_for: Option<String>,
    },
    /// Tap the center of one enabled, on-screen accessibility element.
    TapId {
        identifier: String,
        /// Verify this identifier within ten seconds while holding the lane lock.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        wait_for: Option<String>,
    },
    /// Wait for an accessibility identifier.
    Wait { identifier: String },
    /// Save a PNG without overwriting existing files.
    Screenshot {
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Delete the device or erase and reboot it for the pool.
    #[command(alias = "down")]
    Release {
        #[arg(long)]
        pool: bool,
    },
    /// Manage clean, prebooted devices.
    Pool {
        #[command(subcommand)]
        action: Pool,
    },
    /// Delete expired lanes and optionally idle pool devices.
    Prune {
        #[arg(long)]
        idle: bool,
    },
    /// Serve the local dashboard without opening a window.
    Dashboard {
        /// Allow only device listing and simctl screenshots.
        #[arg(long)]
        view_only: bool,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
}
#[derive(Subcommand)]
pub enum Pool {
    /// Ensure at least COUNT clean matching simulators are ready.
    Warm {
        #[arg(default_value_t = 1)]
        count: usize,
        #[command(flatten)]
        spec: Spec,
    },
    /// Delete only idle devices.
    Drain,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Owner {
    worktree: PathBuf,
    agent: String,
}
impl Owner {
    fn current(sel: &Selector) -> Result<Self> {
        let agent = sel
            .agent
            .clone()
            .or_else(|| env::var("SIMGLEIS_AGENT").ok())
            .unwrap_or_else(|| "default".into());
        ensure!(valid_name(&agent), "invalid agent name");
        let git = std::process::Command::new("git")
            .args(["rev-parse", "--show-toplevel"])
            .output();
        let worktree = match git {
            Ok(out) if out.status.success() => {
                PathBuf::from(String::from_utf8(out.stdout)?.trim_end()).canonicalize()?
            }
            _ => env::current_dir()?.canonicalize()?,
        };
        Ok(Self { worktree, agent })
    }
    fn name(&self, sel: &Selector) -> Result<String> {
        if let Some(s) = &sel.lane {
            ensure!(valid_name(s), "invalid lane name");
            return Ok(s.clone());
        }
        let mut hash = 0xcbf29ce484222325u64;
        for byte in self
            .worktree
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .chain([0].iter())
            .chain(self.agent.as_bytes())
        {
            hash = (hash ^ *byte as u64).wrapping_mul(0x100000001b3);
        }
        Ok(format!("wt-{hash:016x}"))
    }
}

#[derive(Clone)]
pub struct Registry {
    pub root: PathBuf,
    db: sqlx::SqlitePool,
    recording: bool,
}
fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock()
        .context("lane busy, retry after the current operation")?;
    Ok(file)
}
impl Registry {
    pub async fn open() -> Result<Self> {
        let root = match env::var_os("SIMGLEIS_HOME") {
            Some(path) => PathBuf::from(path),
            None => PathBuf::from(env::var_os("HOME").context("missing HOME")?).join(".simgleis"),
        };
        ensure!(root.is_absolute(), "SIMGLEIS_HOME must be absolute");
        let root = root.join("registry-v1");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        Self::connect(root).await
    }
    pub async fn status(&self, owner: &Owner) -> Result<Value> {
        let _guard = self.guard().await?;
        let lanes = self
            .entries()
            .await?
            .iter()
            .map(|e| e.view(owner))
            .collect::<Vec<_>>();
        Ok(json!({"capacity":Capacity::with_count(self,lanes.len())?,"lanes":lanes,"now":now()}))
    }
    async fn find(&self, name: &str) -> Result<(Entry, File)> {
        let _guard = self.guard().await?;
        let entry = self.named(name).await?;
        let file = entry.lock(self)?;
        // A command can update its lease atomically while we are looking it up.
        Ok((entry.reload(self).await?, file))
    }
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Preparing,
    Ready,
    Recycling,
    Idle,
    Deleting,
}
#[derive(Serialize, Deserialize)]
pub struct Entry {
    key: String,
    name: String,
    udid: Option<String>,
    device: String,
    runtime: String,
    owner: Owner,
    phase: Phase,
    lease: String,
    ttl: u64,
    expires: u64,
    shared: bool,
}
impl Entry {
    fn lock(&self, reg: &Registry) -> Result<File> {
        lock(&reg.root.join(format!("{}.lock", self.key)))
    }
    fn sim_name(&self) -> String {
        format!("simgleis-live-{}", self.key)
    }
    fn expired(&self) -> bool {
        self.phase != Phase::Idle && self.expires <= now()
    }
    fn allowed(&self, owner: &Owner) -> bool {
        self.phase == Phase::Ready && !self.expired() && (&self.owner == owner || self.shared)
    }
    fn view(&self, owner: &Owner) -> Value {
        json!({"name":self.name,"udid":self.udid,"device":self.device,"runtime":self.runtime,
            "owner":if self.phase==Phase::Idle{None}else{Some(&self.owner)},
            "state":if self.expired(){json!("expired")}else{json!(self.phase)},
            "expires":self.expires,"shared":self.shared,"controllable":self.allowed(owner),"lease":self.lease})
    }
    // Ordinary commands only renew the lease. Acquisition must always save
    // because it can also change ownership, visibility or lifecycle state.
    async fn renew(&mut self, reg: &Registry) -> Result<()> {
        if now().checked_add(self.ttl) == Some(self.expires) {
            return Ok(());
        }
        self.touch(reg).await
    }
    async fn touch(&mut self, reg: &Registry) -> Result<()> {
        self.expires = now()
            .checked_add(self.ttl)
            .context("invalid lease duration")?;
        self.save(reg).await
    }
    // Only use the recorded identifier after confirming the exact generated name.
    async fn verify(&self) -> Result<Option<String>> {
        self.verify_in(&screens::inventory().await?)
    }
    fn verify_in(&self, all: &Value) -> Result<Option<String>> {
        let mut state = None;
        let expected = self.sim_name();
        for group in all["devices"]
            .as_object()
            .context("missing devices")?
            .values()
        {
            for d in group.as_array().context("invalid devices")? {
                let id = d["udid"].as_str().context("missing UDID")?;
                if self.udid.as_deref() == Some(id) || d["name"] == expected {
                    ensure!(
                        state.is_none()
                            && self.udid.as_deref() == Some(id)
                            && d["name"] == expected,
                        "device identity mismatch. Inspect {} manually",
                        self.sim_name()
                    );
                    state = Some(
                        d["state"]
                            .as_str()
                            .context("missing simulator state")?
                            .into(),
                    );
                }
            }
        }
        Ok(state)
    }
    async fn ready_id(&self) -> Result<&str> {
        ensure!(
            self.verify().await?.as_deref() == Some("Booted"),
            "simulator unavailable. Resume with up"
        );
        self.udid.as_deref().context("missing device")
    }
    async fn prepare(&mut self, reg: &Registry) -> Result<()> {
        if self.udid.is_none() {
            ensure!(self.verify().await?.is_none(), "ambiguous device");
            let id = sim(&["create", &self.sim_name(), &self.device, &self.runtime]).await?;
            Uuid::parse_str(&id)?;
            self.udid = Some(id);
            self.save(reg).await?;
        }
        let id = self.udid.as_deref().unwrap();
        let state = self
            .verify()
            .await?
            .context("device missing. Release this lane and retry")?;
        if state == "Shutdown" {
            sim(&["boot", id]).await?;
        }
        // Monitoring an already booted device can stall on some Xcode versions.
        if state != "Booted" {
            sim(&["bootstatus", id]).await?;
        }
        self.ready_id().await?;
        Ok(())
    }
    async fn delete(&mut self, reg: &Registry) -> Result<()> {
        let state = self.verify().await?;
        self.phase = Phase::Deleting;
        self.save(reg).await?;
        warm::drain(reg, self).await?;
        if let (Some(state), Some(id)) = (state, &self.udid) {
            if state != "Shutdown" {
                sim(&["shutdown", id]).await?;
            }
            sim(&["delete", id]).await?;
        }
        let _guard = reg.guard().await?;
        self.remove(reg).await?;
        let _ = fs::remove_file(reg.root.join(format!("{}.lock", self.key)));
        Ok(())
    }
    async fn recycle(&mut self, reg: &Registry) -> Result<()> {
        let state = self.verify().await?.context("device missing")?;
        self.phase = Phase::Recycling;
        self.save(reg).await?;
        warm::drain(reg, self).await?;
        let id = self.udid.as_deref().context("no device")?;
        if state != "Shutdown" {
            sim(&["shutdown", id]).await?;
        }
        sim(&["erase", id]).await?;
        self.prepare(reg).await?;
        self.idle(reg).await
    }
    async fn idle(&mut self, reg: &Registry) -> Result<()> {
        self.name = format!("idle-{}", self.key);
        self.phase = Phase::Idle;
        self.expires = 0;
        self.shared = false;
        self.save(reg).await
    }
}

async fn resolve(spec: &Spec) -> Result<(String, String)> {
    let catalog: Value = serde_json::from_str(&sim(&["list", "--json"]).await?)?;
    let types = catalog["devicetypes"]
        .as_array()
        .context("missing device types")?;
    let mut runtimes = catalog["runtimes"]
        .as_array()
        .context("missing runtimes")?
        .iter()
        .filter(|r| {
            r["isAvailable"] != false
                && r["identifier"].as_str().is_some_and(|s| {
                    s.contains(".iOS-") && spec.runtime.as_deref().is_none_or(|v| s == v)
                })
        })
        .collect::<Vec<_>>();
    runtimes.sort_by_cached_key(|r| {
        r["version"]
            .as_str()
            .unwrap_or("")
            .split('.')
            .filter_map(|s| s.parse::<u32>().ok())
            .collect::<Vec<_>>()
    });
    for r in runtimes.into_iter().rev() {
        let available = r["supportedDeviceTypes"]
            .as_array()
            .filter(|a| !a.is_empty())
            .unwrap_or(types);
        for d in available {
            if let Some(id) = d["identifier"].as_str()
                && spec
                    .device
                    .as_deref()
                    .map_or_else(|| id.contains(".iPhone-"), |v| id == v)
            {
                return Ok((id.into(), r["identifier"].as_str().unwrap().into()));
            }
        }
    }
    bail!("no matching iOS device and runtime. Check xcrun simctl list")
}

struct Request<'a> {
    owner: &'a Owner,
    name: &'a str,
    spec: &'a Spec,
    ttl: Option<NonZeroU64>,
    share: Option<bool>,
    warm: Option<usize>,
}
async fn acquire(reg: &Registry, q: Request<'_>) -> Result<bool> {
    let choice = resolve(q.spec).await;
    let (mut e, _lock) = {
        let _guard = reg.guard().await?;
        let mut entries = reg.entries().await?;
        let existing = entries
            .iter()
            .position(|e| e.phase != Phase::Idle && e.name == q.name);
        let (mut e, file) = if let Some(i) = existing {
            let old = entries.swap_remove(i);
            let f = old.lock(reg)?;
            let e = old.reload(reg).await?;
            ensure!(
                e.owner == *q.owner,
                "lane belongs to another worktree or agent"
            );
            ensure!(
                e.name == q.name && matches!(e.phase, Phase::Ready | Phase::Preparing),
                "incomplete transition, release this lane first"
            );
            ensure!(
                q.spec.device.as_ref().is_none_or(|s| *s == e.device)
                    && q.spec.runtime.as_ref().is_none_or(|s| *s == e.runtime),
                "lane configuration differs. Release it first"
            );
            (e, f)
        } else {
            let (device, runtime) = choice?;
            let mut idle = entries
                .into_iter()
                .filter(|e| e.phase == Phase::Idle && e.device == device && e.runtime == runtime)
                .collect::<Vec<_>>();
            if let Some(n) = q.warm
                && idle.len() >= n
            {
                return Ok(false);
            }
            let mut e = if q.warm.is_none() && !idle.is_empty() {
                idle.pop().unwrap()
            } else {
                Capacity::read(reg).await?.require()?;
                Entry {
                    key: Uuid::new_v4().to_string(),
                    name: String::new(),
                    device,
                    runtime,
                    owner: q.owner.clone(),
                    ttl: 3600,
                    expires: 0,
                    lease: String::new(),
                    shared: false,
                    phase: Phase::Preparing,
                    udid: None,
                }
            };
            let f = e.lock(reg)?;
            e.name = q.name.into();
            e.owner = q.owner.clone();
            e.expires = 0;
            e.ttl = 3600;
            (e, f)
        };
        if e.phase == Phase::Idle
            || e.expired()
            || q.share.is_some_and(|visible| visible != e.shared)
        {
            e.lease = Uuid::new_v4().to_string();
            e.shared = false;
        }
        if let Some(ttl) = q.ttl {
            e.ttl = ttl.get();
        }
        if let Some(share) = q.share {
            e.shared = share;
        }
        e.phase = Phase::Preparing;
        e.touch(reg).await?;
        (e, file)
    };
    e.prepare(reg).await.with_context(|| {
        format!(
            "could not prepare {}. Retry up or release --lane {}",
            e.name, e.name
        )
    })?;
    if q.warm.is_some() {
        e.idle(reg).await?;
    } else {
        e.phase = Phase::Ready;
        e.touch(reg).await?;
        println!("{}", e.view(q.owner));
    }
    Ok(true)
}

async fn prune(reg: &Registry, idle: bool, expired: bool) -> Result<()> {
    let keys = {
        let _guard = reg.guard().await?;
        reg.entries().await?
    };
    let mut failed = false;
    for old in keys {
        if !(idle && old.phase == Phase::Idle || expired && old.expired()) {
            continue;
        }
        let (mut e, _lock) = {
            let _guard = reg.guard().await?;
            if reg.get(&old.key).await?.is_none() {
                continue;
            }
            let Ok(lock) = old.lock(reg) else {
                eprintln!("Skipping busy device {}", old.name);
                continue;
            };
            let e = old.reload(reg).await?;
            if e.lease != old.lease || !(idle && e.phase == Phase::Idle || expired && e.expired()) {
                continue;
            }
            (e, lock)
        };
        if let Err(err) = e.delete(reg).await {
            failed = true;
            eprintln!("[{}] {err:#}", e.name);
        } else {
            println!("Deleted {}", e.name);
        }
    }
    ensure!(!failed, "some devices could not be removed");
    Ok(())
}

async fn input(reg: &Registry, entry: &Entry, id: &str, op: &Action) -> Result<Option<String>> {
    if let Action::Tap { x, y, .. } = op {
        ensure!(
            (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y),
            "coordinates must be in [0,1]"
        );
    }
    let mut h = reg
        .stage(&entry.name, "connect-helper", warm::connect(reg, entry, id))
        .await?;
    let expected = match op {
        Action::Tap {
            x,
            y,
            wait_for,
            raw,
        } => {
            reg.stage(&entry.name, "dispatch-tap", h.tap_point([*x, *y], *raw))
                .await?;
            wait_for
        }
        Action::TapId {
            identifier,
            wait_for,
        } => {
            h.tap_id(identifier).await?;
            wait_for
        }
        Action::Inspect { id } => {
            let raw = h.request(&["ax"], NORMAL).await?;
            let Some(identifier) = id else {
                return Ok(Some(raw));
            };
            let mut snapshot: Value = serde_json::from_str(&raw)?;
            let elements = snapshot["elements"]
                .as_array_mut()
                .context("missing AX elements")?;
            elements.retain(|element| element["id"] == identifier.as_str());
            return Ok(Some(
                json!({"screen":snapshot["screen"],"elements":snapshot["elements"]}).to_string(),
            ));
        }
        Action::Wait { identifier } => return h.wait_for(identifier).await.map(|_| None),
        _ => bail!("invalid input operation"),
    };
    if let Some(identifier) = expected {
        h.wait_for(identifier)
            .await
            .context("tap sent, verification failed. Inspect before retrying")?;
    }
    Ok(None)
}

pub struct LiveSource {
    pub port: u16,
    pub id: String,
    entry: Entry,
}

impl LiveSource {
    pub async fn current(&self, reg: &Registry, owner: &Owner) -> bool {
        self.entry.reload(reg).await.is_ok_and(|e| {
            e.name == self.entry.name
                && e.lease == self.entry.lease
                && e.udid == self.entry.udid
                && e.allowed(owner)
        })
    }
}

pub async fn live_source(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    screens: &Screens,
) -> Result<LiveSource> {
    let (entry, _lock) = reg.find(name).await?;
    ensure!(
        entry.name == name && entry.lease == lease && entry.allowed(owner),
        "stale or inaccessible lease"
    );
    let devices = screens.devices().await?;
    ensure!(
        entry.verify_in(&devices)?.as_deref() == Some("Booted"),
        "simulator unavailable. Resume with up"
    );
    let id = entry.udid.clone().context("missing device")?;
    let helper = warm::connect(reg, &entry, &id).await?;
    ensure!(helper.video, "no stream advertised");
    Ok(LiveSource {
        port: helper.port,
        id,
        entry,
    })
}

pub async fn web_action(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    op: Action,
) -> Result<Vec<u8>> {
    let (mut e, _lock) = reg.find(name).await?;
    ensure!(
        e.name == name && e.lease == lease && e.allowed(owner),
        "stale or inaccessible lease"
    );
    let id = reg.stage(name, "verify-device", e.ready_id()).await?;
    let result = input(reg, &e, id, &op).await?;
    if matches!(op, Action::Tap { .. }) {
        e.renew(reg).await?;
    }
    Ok(result.unwrap_or_else(|| "{}".into()).into_bytes())
}

async fn operate(reg: &Registry, owner: &Owner, name: &str, op: Action) -> Result<()> {
    let (mut e, _lock) = reg.find(name).await?;
    ensure!(
        e.name == name && e.owner == *owner,
        "lane belongs to another worktree or agent"
    );
    if let Action::Release { pool } = op {
        if pool {
            e.recycle(reg).await?;
        } else {
            e.delete(reg).await?;
        }
        return Ok(());
    }
    ensure!(
        e.phase == Phase::Ready && !e.expired(),
        "lease expired or unavailable. Run up"
    );
    let id = reg.stage(name, "verify-device", e.ready_id()).await?;
    match &op {
        Action::Renew => {}
        Action::Install { app } => {
            let app = app.canonicalize()?;
            ensure!(
                app.is_dir() && app.extension().is_some_and(|s| s == "app"),
                "expected a Simulator .app"
            );
            sim(&["install", id, app.to_str().context("invalid path")?]).await?;
        }
        Action::Launch { bundle, args } => {
            let mut command = vec!["launch", id, bundle];
            command.extend(args.iter().map(String::as_str));
            println!("{}", sim(&command).await?);
        }
        Action::Terminate { bundle } => {
            sim(&["terminate", id, bundle]).await?;
        }
        Action::Screenshot { output } => {
            let path = output
                .clone()
                .unwrap_or_else(|| PathBuf::from(format!("{name}-{}.png", Uuid::new_v4())));
            let data = screens::capture(reg, id).await?;
            File::create_new(&path)?.write_all(&data)?;
            println!("{}", path.display());
        }
        Action::Tap { .. }
        | Action::TapId { .. }
        | Action::Inspect { .. }
        | Action::Wait { .. } => {
            if let Some(raw) = input(reg, &e, id, &op).await? {
                println!("{raw}");
            }
        }
        _ => bail!("invalid lane command"),
    }
    e.renew(reg).await?;
    if matches!(op, Action::Renew) {
        println!("{}", e.view(owner));
    }
    Ok(())
}

pub async fn dispatch(op: Action, sel: Selector, abort: watch::Receiver<bool>) -> Result<bool> {
    let reg = Registry::open().await?;
    if let Action::Stats { limit } | Action::Trace { limit } = op {
        let history = reg
            .history(
                sel.lane.as_deref(),
                limit,
                matches!(op, Action::Trace { .. }),
            )
            .await?;
        println!("{}", serde_json::to_string_pretty(&history)?);
        return Ok(true);
    }
    let owner = Owner::current(&sel)?;
    let name = owner.name(&sel)?;
    reg.measure(
        &name,
        "cli",
        op.label(),
        execute(reg.clone(), owner, &name, op, abort),
    )
    .await
}

async fn execute(
    reg: Registry,
    owner: Owner,
    name: &str,
    op: Action,
    abort: watch::Receiver<bool>,
) -> Result<bool> {
    match op {
        Action::Dashboard { port, view_only } => {
            dashboard::serve(reg, owner, port, view_only, abort).await?
        }
        Action::Status => println!(
            "{}",
            serde_json::to_string_pretty(&reg.status(&owner).await?)?
        ),
        Action::Pool {
            action: Pool::Drain,
        } => prune(&reg, true, false).await?,
        Action::Prune { idle } => prune(&reg, idle, true).await?,
        Action::Pool {
            action: Pool::Warm { count, spec },
        } => {
            for _ in 0..count {
                if *abort.borrow() {
                    break;
                }
                if !acquire(
                    &reg,
                    Request {
                        owner: &owner,
                        name: &format!("warm-{}", Uuid::new_v4()),
                        spec: &spec,
                        ttl: None,
                        share: None,
                        warm: Some(count),
                    },
                )
                .await?
                {
                    break;
                }
            }
            println!("{}", reg.status(&owner).await?);
        }
        Action::Up {
            spec,
            ttl,
            share,
            private,
        } => {
            acquire(
                &reg,
                Request {
                    owner: &owner,
                    name,
                    spec: &spec,
                    ttl,
                    share: (share || private).then_some(share),
                    warm: None,
                },
            )
            .await?;
        }
        _ => operate(&reg, &owner, name, op).await?,
    }
    Ok(true)
}
