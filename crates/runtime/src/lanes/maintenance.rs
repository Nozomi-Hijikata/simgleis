//! Lease expiry revokes control immediately. Destructive work requires a
//! recorded policy, the current lease, the device lock and a verified identity.
use super::{Entry, Owner, Phase, Registry, Retention, native_pool, now};
use anyhow::Result;
use std::time::Duration;
use tokio::sync::watch;

pub(super) const POOL_LIMIT: usize = 2;
const IDLE_SECONDS: u64 = 30 * 60;
const GRACE_SECONDS: u64 = 24 * 60 * 60;

pub(super) fn pool_size(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|e| !e.checkpoint && matches!(e.phase, Phase::Idle | Phase::Recycling))
        .count()
}

impl Entry {
    pub(super) fn policy(&self) -> &'static str {
        if self.checkpoint {
            return "checkpoint";
        }
        if self.phase == Phase::Idle {
            return "pool";
        }
        match self.retention {
            Retention::Ephemeral => "ephemeral",
            Retention::Standard => "standard",
            Retention::Persistent => "persistent",
        }
    }

    pub(super) fn reclaim_at(&self) -> Option<u64> {
        if self.checkpoint {
            return None;
        }
        match self.phase {
            Phase::Idle => self.idle_since.map(|t| t.saturating_add(IDLE_SECONDS)),
            Phase::Ready => match self.retention {
                Retention::Persistent => None,
                Retention::Standard => Some(self.expires.saturating_add(GRACE_SECONDS)),
                Retention::Ephemeral => Some(self.expires),
            },
            _ => None,
        }
    }

    fn deadline(&self) -> Option<u64> {
        if self.checkpoint {
            return None;
        }
        if self.cleanup_pending && matches!(self.phase, Phase::Recycling | Phase::Deleting) {
            return Some(0);
        }
        if (self.phase == Phase::Preparing && self.retention == Retention::Ephemeral)
            || (self.phase == Phase::Ready && !self.suspended)
        {
            return Some(self.expires);
        }
        self.reclaim_at()
    }

    async fn collect(&mut self, reg: &Registry) -> Result<()> {
        if self.cleanup_pending && self.phase == Phase::Recycling && self.udid.is_some() {
            return self.recycle(reg).await;
        }
        if (self.cleanup_pending && matches!(self.phase, Phase::Recycling | Phase::Deleting))
            || (self.phase == Phase::Preparing && self.retention == Retention::Ephemeral)
        {
            return self.delete(reg).await;
        }
        if self.reclaim_at().is_some_and(|t| t <= now()) {
            return self.release(reg, false).await;
        }
        if self.phase == Phase::Ready && self.expired() && !self.suspended {
            native_pool::drain(reg, self).await?;
            if let (Some(state), Some(id)) = (self.verify().await?, &self.udid)
                && state != "Shutdown"
            {
                simulator::simctl(&["shutdown", id]).await?;
            }
            self.suspended = true;
            self.app = None;
            self.save(reg).await?;
        }
        Ok(())
    }
}

impl Registry {
    /// A stale scan must never retire a replacement or a renewed assignment.
    async fn collect_one(&self, old: &Entry) -> Result<()> {
        let (mut entry, _lock) = {
            let _guard = self.guard().await?;
            if self.get(&old.key).await?.is_none() {
                return Ok(());
            }
            let lock = match old.lock(self) {
                Ok(file) => file,
                Err(e)
                    if matches!(
                        e.downcast_ref::<std::fs::TryLockError>(),
                        Some(std::fs::TryLockError::WouldBlock)
                    ) =>
                {
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            (old.reload(self).await?, lock)
        };
        if entry.lease == old.lease && entry.deadline().is_some_and(|t| t <= now()) {
            entry.collect(self).await?;
        }
        Ok(())
    }

    pub(crate) async fn collect_due(&self) -> Result<()> {
        for old in self.entries().await? {
            if old.deadline().is_some_and(|t| t <= now())
                && let Err(e) = self.collect_one(&old).await
            {
                eprintln!("maintenance for {}: {e:#}", old.name);
            }
        }
        Ok(())
    }

    pub async fn has_deadlines(&self) -> bool {
        self.entries().await.map_or(true, |entries| {
            entries.iter().any(|e| e.deadline().is_some())
        })
    }

    pub async fn maintain(&self, mut stop: watch::Receiver<bool>) {
        let mut events = self.changes();
        while !*stop.borrow() {
            if let Err(err) = self.collect_due().await {
                eprintln!("lane maintenance: {err:#}");
            }
            // Recompute the next wakeup on acquisition or renewal. A failed
            // or busy lane backs off instead of spinning on an overdue TTL.
            let next = self
                .entries()
                .await
                .unwrap_or_default()
                .iter()
                .filter_map(Entry::deadline)
                .min()
                .map(|t| t.saturating_sub(now()).clamp(2, 30))
                .unwrap_or(30);
            tokio::select! {
                _ = stop.changed() => break,
                _ = tokio::time::sleep(Duration::from_secs(next)) => {},
                _ = events.recv() => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    while events.try_recv().is_ok() {}
                }
            }
        }
    }

    /// Return only the ephemeral assignment opened by this MCP session.
    pub async fn finish_ephemeral(&self, owner: &Owner, name: &str, lease: &str) -> Result<()> {
        let (mut entry, _lock) = self.find(name).await?;
        if entry.owner == *owner
            && entry.name == name
            && entry.lease == lease
            && entry.retention == Retention::Ephemeral
            && entry.phase == Phase::Ready
        {
            entry.release(self, false).await?;
        }
        Ok(())
    }
}
