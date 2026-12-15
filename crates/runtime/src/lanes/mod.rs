//! Persistent simulators. The catalog lock covers admission and lookup, never device I/O.
//! A separate lock per device serializes commands, recycling and lease transitions.
mod agent;
mod checkpoint;
mod cli;
mod database;
pub mod dispatch;
mod feed;
mod history;
mod lifecycle;
mod maintenance;
mod metrics;

mod native_pool;
mod operations;
mod screens;
mod semantic;
pub mod sequence;

pub use cli::{Action, Selector, Spec};
pub use history::Summary;
#[cfg(feature = "dashboard")]
pub use operations::{LiveSource, live_source, web_action};
#[cfg(feature = "dashboard")]
pub use screens::Screens;

use crate::capacity;
use anyhow::{Context, Result, ensure};
use protocol::valid_name;
use protocol::{Catalog, Lane};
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
pub use protocol::Owner;
pub trait OwnerExt: Sized {
    fn current(sel: &Selector) -> Result<Self>;
    fn name(&self, sel: &Selector) -> Result<String>;
}
impl OwnerExt for Owner {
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
    store: store::Database<Entry>,
    pub limits: Option<crate::capacity::Limits>,
    pub recording: bool,

    feeds: feed::Feeds,
    graph_ready: std::sync::Arc<tokio::sync::OnceCell<()>>,

    native: native_pool::Pool,
    pub actors: crate::actors::Actors,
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
    pub fn root() -> Result<PathBuf> {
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
        let host = capacity::Host::scan().await?;
        let entries = self.entries().await?;
        let lanes = entries
            .iter()
            .map(|e| {
                let mut lane = e.lane(owner);
                lane.disk_bytes = e
                    .verified_device(&host.catalog)
                    .ok()
                    .flatten()
                    .and_then(|device| device["dataPathSize"].as_u64());
                lane
            })
            .collect::<Vec<_>>();
        Ok(serde_json::to_value(Catalog {
            capacity: host.capacity(self, &entries)?,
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
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Retention {
    Ephemeral,
    Standard,
    #[default]
    Persistent,
}

#[derive(Serialize, Deserialize)]
pub struct Entry {
    // A missing policy predates automatic deletion. Never infer consent from age.
    #[serde(default)]
    retention: Retention,
    #[serde(default)]
    suspended: bool,
    // Old records and in-flight checkpoint clones can also be "deleting" or
    // "recycling". Only replay an explicitly journaled cleanup.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cleanup_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle_since: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    checkpoint: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<String>,
    pub(crate) key: String,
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
        store::Record::lock_file(self, &reg.root)
    }
    fn sim_name(&self) -> String {
        format!("simgleis-live-{}", self.key)
    }
    pub fn remaining(&self) -> Option<std::time::Duration> {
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
    fn prunable(&self, owner: &Owner) -> bool {
        self.expired() && !self.checkpoint && &self.owner == owner
    }
    fn allowed(&self, owner: &Owner) -> bool {
        self.phase == Phase::Ready && !self.expired() && (&self.owner == owner || self.shared)
    }
    fn lane(&self, owner: &Owner) -> Lane<'_> {
        Lane {
            retention: self.policy(),
            reclaim_at: self.reclaim_at(),
            suspended: self.suspended,
            disk_bytes: None,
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
            prunable: self.prunable(owner),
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
        self.verified_device(all)?
            .map(|device| {
                device["state"]
                    .as_str()
                    .context("missing simulator state")
                    .map(str::to_owned)
            })
            .transpose()
    }
    fn verified_device<'a>(&self, all: &'a Value) -> Result<Option<&'a Value>> {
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
                    state = Some(d);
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
