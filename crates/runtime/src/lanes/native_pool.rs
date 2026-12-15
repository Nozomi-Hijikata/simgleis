//! Reuse the native device within one registry and lease. Device locks serialize
//! requests. The cache never holds a global mutex across a spawn or an AX read.
use super::{Entry, Phase, Registry, lock};
use anyhow::{Context, Result};
use native::{Device, Session};
use std::{
    collections::HashMap,
    fs::{File, TryLockError},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::{sleep, timeout};

#[derive(Default, Clone)]
pub(super) struct Pool(Arc<Mutex<HashMap<String, Arc<Device>>>>);
impl Pool {
    pub fn retire(&self, lease: &str) {
        self.0.lock().unwrap().remove(lease);
    }
    pub async fn connect(&self, reg: &Registry, e: &Entry, id: &str) -> Result<Session> {
        let cached = self.0.lock().unwrap().get(&e.lease).cloned();
        if let Some(client) = cached {
            return Ok(Session(client));
        }
        let guard = lock(&driver_lock(reg, id))
            .context("device driver already active. Use the same daemon or release the lane")?;
        let guard = Arc::new(guard);
        let client = Arc::new(Device::start(id, Some(guard)).await?);
        let mut events = reg.changes();
        self.0
            .lock()
            .unwrap()
            .insert(e.lease.clone(), client.clone());
        let weak = Arc::downgrade(&self.0);
        let current = Arc::downgrade(&client);
        let (db, key, lease) = (reg.store.clone(), e.key.clone(), e.lease.clone());
        let device = id.to_owned();
        let mut remaining = e.remaining().unwrap_or_default();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(remaining.min(std::time::Duration::from_secs(3600))) => {},
                    event = events.recv() => match event {
                        Ok(Some(changed)) if changed != key => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        _ => {},
                    }
                }
                if current.strong_count() == 0 {
                    break;
                }
                let Ok(Some(entry)) = db.get(&key).await else {
                    break;
                };
                if entry.lease != lease {
                    break;
                }
                if entry.udid.as_deref() != Some(device.as_str())
                    || entry.phase != Phase::Ready
                    || entry.expired()
                {
                    break;
                }
                remaining = entry.remaining().unwrap_or_default();
            }
            if let Some(pool) = weak.upgrade() {
                let mut map = pool.lock().unwrap();
                if map
                    .get(&lease)
                    .is_some_and(|s| current.ptr_eq(&Arc::downgrade(s)))
                {
                    map.remove(&lease);
                }
            }
        });
        Ok(Session(client))
    }
}

fn driver_lock(reg: &Registry, id: &str) -> PathBuf {
    reg.root.join(format!("driver-{id}.lock"))
}

// The caller holds the lane lock, so no new worker can open the file while
// we wait for the old control thread and any Live encoder to let go.
pub(super) async fn drain(reg: &Registry, entry: &Entry) -> Result<()> {
    reg.native.retire(&entry.lease);
    let Some(id) = &entry.udid else { return Ok(()) };
    let path = driver_lock(reg, id);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    timeout(driver::NORMAL + Duration::from_secs(4), async {
        loop {
            match file.try_lock() {
                Ok(()) => return std::fs::remove_file(&path),
                Err(TryLockError::WouldBlock) => sleep(Duration::from_millis(30)).await,
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
    })
    .await
    .context("previous driver session did not stop")??;
    Ok(())
}
