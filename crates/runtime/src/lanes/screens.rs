//! Share only in-flight inventory reads across CLI, MCP and dashboard.
#[cfg(feature = "dashboard")]
use super::Owner;
use super::Registry;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use simulator::simctl;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

use std::sync::{Arc, Weak};
#[cfg(feature = "dashboard")]
use tokio::sync::Semaphore;
use tokio::sync::{Mutex, OnceCell};
pub(super) async fn inventory() -> Result<Arc<Value>> {
    static PENDING: Mutex<Weak<OnceCell<Arc<Value>>>> = Mutex::const_new(Weak::new());
    let cell = {
        let mut pending = PENDING.lock().await;
        if let Some(active) = pending.upgrade().filter(|cell| cell.get().is_none()) {
            active
        } else {
            let next = Arc::new(OnceCell::new());
            *pending = Arc::downgrade(&next);
            next
        }
    };
    cell.get_or_try_init(|| async { fetch().await.map(Arc::new) })
        .await
        .cloned()
}

async fn fetch() -> Result<Value> {
    Ok(serde_json::from_str(
        &simctl(&["list", "devices", "--json"]).await?,
    )?)
}

#[cfg(feature = "dashboard")]
pub struct Screens {
    slots: Semaphore,
    pub(super) startup: Semaphore,
}

#[cfg(feature = "dashboard")]
impl Default for Screens {
    fn default() -> Self {
        Self {
            slots: Semaphore::new(4),
            startup: Semaphore::new(4),
        }
    }
}
#[cfg(feature = "dashboard")]
impl Screens {
    pub(super) async fn devices(&self) -> Result<Arc<Value>> {
        inventory().await
    }

    pub async fn read(
        &self,
        reg: &Registry,
        owner: &Owner,
        name: &str,
        lease: &str,
    ) -> Result<Vec<u8>> {
        // Periodic snapshots must never monopolize the agent's command lock.
        // Recheck the generation after I/O in case the device was recycled.
        let _slot = self.slots.acquire().await?;
        let entry = {
            let _turn = reg.actors.enter(name).await?;
            reg.named(name).await?
        };
        ensure!(
            entry.lease == lease && entry.allowed(owner),
            "stale or inaccessible lease"
        );
        let devices = self.devices().await?;
        ensure!(
            entry.verify_in(&devices)?.as_deref() == Some("Booted"),
            "simulator unavailable. Resume with up"
        );
        let id = entry.udid.as_deref().context("missing device")?;
        let bytes = capture(reg, id).await?;
        let current = entry.reload(reg).await?;
        ensure!(
            current.lease == lease
                && current.name == name
                && current.udid == entry.udid
                && current.allowed(owner),
            "lease changed during capture"
        );
        Ok(bytes)
    }
}

struct TemporaryPng(PathBuf);
impl Drop for TemporaryPng {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) async fn capture(reg: &Registry, id: &str) -> Result<Vec<u8>> {
    let path = reg.root.join(format!("{}.png", Uuid::new_v4()));
    let _cleanup = TemporaryPng(path.clone());
    simctl(&[
        "io",
        id,
        "screenshot",
        "--type=png",
        path.to_str().context("invalid path")?,
    ])
    .await?;
    let bytes = fs::read(&path)?;
    ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "invalid screenshot"
    );
    Ok(bytes)
}
