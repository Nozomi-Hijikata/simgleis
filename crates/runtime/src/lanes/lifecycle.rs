use super::cli::Spec;
use super::{Entry, Owner, Phase, Registry, Retention, native_pool};
use crate::capacity;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use simulator::simctl;
use std::fs;
use std::num::NonZeroU64;
use uuid::Uuid;

impl Entry {
    pub(super) async fn prepare(&mut self, reg: &Registry) -> Result<()> {
        if self.udid.is_none() {
            ensure!(self.verify().await?.is_none(), "ambiguous device");
            let id = simctl(&["create", &self.sim_name(), &self.device, &self.runtime]).await?;
            Uuid::parse_str(&id)?;
            self.udid = Some(id);
            self.save(reg).await?;
        }
        let id = self.udid.as_deref().unwrap();
        let state = self
            .verify()
            .await?
            .context("device missing. Release this lane and retry")?;
        // Rotating a lease does not close the tracked app. Clear it before a
        // new boot, even if bootstatus fails and the next up finds it booted.
        if state != "Booted" && self.app.take().is_some() {
            self.save(reg).await?;
        }
        if state == "Shutdown" {
            simctl(&["boot", id]).await?;
        }
        // Monitoring an already booted device can stall on some Xcode versions.
        if state != "Booted" {
            simctl(&["bootstatus", id]).await?;
        }
        self.ready_id().await?;
        self.suspended = false;
        Ok(())
    }
    pub(super) async fn delete(&mut self, reg: &Registry) -> Result<()> {
        let state = self.verify().await?;
        if self.phase != Phase::Deleting || !self.cleanup_pending {
            self.phase = Phase::Deleting;
            self.cleanup_pending = true;
            self.save(reg).await?;
        }
        native_pool::drain(reg, self).await?;
        if let (Some(state), Some(id)) = (state, &self.udid) {
            if state != "Shutdown" {
                simctl(&["shutdown", id]).await?;
            }
            simctl(&["delete", id]).await?;
        }
        let _guard = reg.guard().await?;
        self.remove(reg).await?;
        let _ = fs::remove_file(reg.root.join(format!("{}.lock", self.key)));
        Ok(())
    }
    pub(super) async fn release(&mut self, reg: &Registry, pool: bool) -> Result<()> {
        if pool || (self.retention == Retention::Ephemeral && self.phase == Phase::Ready) {
            ensure!(!self.checkpoint, "cannot pool a checkpoint");
            // Serialize the reservation, never the expensive erase/boot sequence.
            {
                let _guard = reg.guard().await?;
                if super::maintenance::pool_size(&reg.entries().await?)
                    < super::maintenance::POOL_LIMIT
                {
                    self.phase = Phase::Recycling;
                    self.cleanup_pending = true;
                    self.save(reg).await?;
                } else {
                    drop(_guard);
                    return self.delete(reg).await;
                }
            }
            return self.recycle(reg).await;
        }
        self.delete(reg).await
    }
    pub(super) async fn recycle(&mut self, reg: &Registry) -> Result<()> {
        let state = self.verify().await?.context("device missing")?;

        native_pool::drain(reg, self).await?;
        let id = self.udid.as_deref().context("no device")?;
        if state != "Shutdown" {
            simctl(&["shutdown", id]).await?;
        }
        simctl(&["erase", id]).await?;
        self.prepare(reg).await?;
        self.idle(reg).await
    }
    pub(super) async fn idle(&mut self, reg: &Registry) -> Result<()> {
        self.name = format!("idle-{}", self.key.to_ascii_lowercase());
        self.app = None;
        self.phase = Phase::Idle;
        self.cleanup_pending = false;
        self.idle_since = Some(super::now());
        self.retention = Retention::Standard;
        self.lease = Uuid::new_v4().to_string();
        self.expires = 0;
        self.shared = false;
        self.save(reg).await
    }
}

fn resolve(spec: &Spec, catalog: &Value) -> Result<(String, String)> {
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

pub(super) struct Request<'a> {
    pub(super) owner: &'a Owner,
    pub(super) name: &'a str,
    pub(super) spec: &'a Spec,
    pub(super) ttl: Option<NonZeroU64>,
    pub(super) share: Option<bool>,
    pub(super) warm: Option<usize>,
    pub(super) retention: Option<Retention>,
    pub(super) create_only: bool,
}
pub(super) async fn acquire(reg: &Registry, q: Request<'_>) -> Result<Option<String>> {
    reg.collect_due().await?;
    let host = capacity::Host::scan().await?;
    let choice = resolve(q.spec, &host.catalog);
    let (mut e, _lock, _reservation) = {
        let _guard = reg.guard().await?;
        let mut entries = reg.entries().await?;
        let existing = entries
            .iter()
            .position(|e| e.phase != Phase::Idle && e.name == q.name);
        let (mut e, file) = if let Some(i) = existing {
            ensure!(!q.create_only, "lane already exists");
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
            if e.udid.is_none() {
                // An earlier create failed before recording a device. A different
                // registry may have claimed the last slot in the meantime.
                host.capacity(reg, &entries)?.require()?;
            }
            (e, f)
        } else {
            let (device, runtime) = choice?;
            let mut idle = entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    (e.phase == Phase::Idle && e.device == device && e.runtime == runtime)
                        .then_some(i)
                })
                .collect::<Vec<_>>();
            if let Some(n) = q.warm
                && idle.len() >= n
            {
                return Ok(None);
            }
            let mut e = if q.warm.is_none() && !idle.is_empty() {
                entries.swap_remove(idle.pop().unwrap())
            } else {
                if q.warm.is_some() {
                    ensure!(
                        super::maintenance::pool_size(&entries) < super::maintenance::POOL_LIMIT,
                        "pool is full"
                    );
                }
                host.capacity(reg, &entries)?.require()?;
                Entry {
                    retention: Retention::Standard,
                    idle_since: None,
                    suspended: false,
                    cleanup_pending: false,
                    checkpoint: false,
                    app: None,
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
            e.retention = Retention::Standard;
            e.idle_since = None;
            (e, f)
        };
        if let Some(policy) = q.retention {
            ensure!(
                policy != Retention::Ephemeral || existing.is_none() || e.retention == policy,
                "cannot convert an existing lane into a disposable lane. Choose a new name"
            );
            e.retention = policy;
        }
        if e.phase == Phase::Idle
            || e.retention == Retention::Ephemeral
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
        e.cleanup_pending = q.warm.is_some();
        e.phase = if q.warm.is_some() {
            Phase::Recycling
        } else {
            Phase::Preparing
        };
        e.touch(reg).await?;
        let slot = e
            .udid
            .is_none()
            .then(|| host.creating(&e.key))
            .transpose()?;
        (e, file, slot)
    };
    drop(host);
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
        if !q.create_only {
            return Ok(Some(e.view(q.owner).to_string()));
        }
    }
    Ok(Some(String::new()))
}

pub(super) async fn prune(reg: &Registry, idle: bool, expired: bool) -> Result<()> {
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
