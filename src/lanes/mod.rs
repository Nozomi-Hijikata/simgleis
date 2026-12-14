//! Persistent simulators. The catalog lock covers admission and lookup, never device I/O.
//! A separate lock per device serializes commands, recycling and lease transitions.
mod agent;
mod checkpoint;
mod cli;
mod database;
pub(crate) mod dispatch;
mod feed;
mod history;
mod lifecycle;
mod metrics;
mod migration;
mod native;
mod operations;
mod screens;
mod semantic;
pub(crate) mod sequence;
mod visual;
pub(crate) mod warm;

pub use cli::{Action, Selector, Spec};
pub use dispatch::dispatch;
#[cfg(feature = "dashboard")]
pub use operations::{LiveSource, live_source, web_action};
#[cfg(feature = "dashboard")]
pub use screens::Screens;

use crate::protocol::{Catalog, Lane};
use crate::{capacity::Capacity, names::valid_name};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Owner {
    worktree: PathBuf,
    agent: String,
}
impl Owner {
    pub(crate) fn current(sel: &Selector) -> Result<Self> {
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
    pub(crate) fn name(&self, sel: &Selector) -> Result<String> {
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
    pub(crate) limits: Option<crate::capacity::Limits>,
    pub(crate) recording: bool,
    pub(crate) shutdown: Option<tokio::sync::watch::Receiver<bool>>,
    events: tokio::sync::broadcast::Sender<Option<String>>,
    feeds: feed::Feeds,
    graph_ready: std::sync::Arc<tokio::sync::OnceCell<()>>,
    monitoring: std::sync::Arc<std::sync::Once>,
    native: native::Pool,
    local: warm::Sessions,
    pub(crate) actors: crate::actors::Actors,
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
    pub(crate) fn root() -> Result<PathBuf> {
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
        Ok(root)
    }
    pub async fn open() -> Result<Self> {
        Self::connect(Self::root()?).await
    }
    // The monitor needs a single consistent SQLite read, without a capacity
    // scan or the system memory probe used by full status requests.
    #[cfg(feature = "dashboard")]
    pub fn lane_views(entries: &[Entry], owner: &Owner) -> Result<Value> {
        Ok(serde_json::to_value(
            entries
                .iter()
                .map(|entry| entry.lane(owner))
                .collect::<Vec<_>>(),
        )?)
    }
    pub async fn status(&self, owner: &Owner) -> Result<Value> {
        let _guard = self.guard().await?;
        let entries = self.entries().await?;
        let lanes = entries.iter().map(|e| e.lane(owner)).collect::<Vec<_>>();
        Ok(serde_json::to_value(Catalog {
            capacity: Capacity::with_count(self, lanes.len())?,
            lanes,
            now: now(),
        })?)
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    checkpoint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<String>,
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
    pub(crate) fn remaining(&self) -> Option<std::time::Duration> {
        if self.phase == Phase::Idle {
            return None;
        }
        let until = std::time::Duration::from_secs(self.expires);
        until.checked_sub(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
        )
    }
    fn expired(&self) -> bool {
        self.phase != Phase::Idle && self.expires <= now()
    }
    fn allowed(&self, owner: &Owner) -> bool {
        self.phase == Phase::Ready && !self.expired() && (&self.owner == owner || self.shared)
    }
    fn lane(&self, owner: &Owner) -> Lane<'_> {
        Lane {
            app: self.allowed(owner).then_some(self.app.as_deref()).flatten(),
            name: &self.name,
            udid: self.udid.as_deref(),
            device: &self.device,
            runtime: &self.runtime,
            owner: (self.phase != Phase::Idle).then_some(&self.owner),
            state: if self.expired() {
                "expired"
            } else if self.checkpoint && self.phase == Phase::Recycling {
                "checkpoint"
            } else {
                match self.phase {
                    Phase::Ready => "ready",
                    Phase::Deleting => "deleting",
                    Phase::Preparing => "preparing",
                    Phase::Recycling => "recycling",
                    Phase::Idle => "idle",
                }
            },
            expires: self.expires,
            shared: self.shared,
            controllable: self.allowed(owner),
            lease: &self.lease,
        }
    }
    fn view(&self, owner: &Owner) -> Value {
        json!(self.lane(owner))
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
        self.verify_in(screens::inventory().await?.as_ref())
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
}

#[cfg(test)]
mod tests;
