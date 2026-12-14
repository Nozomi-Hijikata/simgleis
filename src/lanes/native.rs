//! Reuse the control pipe within one registry and lease. Device locks serialize
//! requests. The cache never holds a global mutex across a spawn or an AX read.
use super::{Entry, Phase, Registry, lock};
use crate::driver::{Native, Session};
use anyhow::Result;
use std::{
    collections::HashMap,
    fs::File,
    sync::{Arc, Mutex},
};

#[derive(Default, Clone)]
pub(super) struct Pool(Arc<Mutex<HashMap<String, Slot>>>);
struct Slot {
    client: Arc<Native>,
    _guard: File,
}
impl Pool {
    pub fn retire(&self, lease: &str) {
        self.0.lock().unwrap().remove(lease);
    }
    pub async fn connect(&self, reg: &Registry, e: &Entry, id: &str) -> Result<Session> {
        let cached = self
            .0
            .lock()
            .unwrap()
            .get(&e.lease)
            .map(|s| s.client.clone());
        if let Some(client) = cached {
            if client.client.available() {
                return Ok(Session::Native(client));
            }
            self.retire(&e.lease);
        }
        let dir = reg.root.join(format!("logs-{id}"));
        std::fs::create_dir_all(&dir)?;
        let guard = lock(&dir.join("helper.lock")).map_err(|err| {
            err.context(
                "device helper already active. Use the same driver and daemon or release the lane",
            )
        })?;
        let client = Arc::new(Native::start(id).await?);
        let mut events = reg.changes();
        self.0.lock().unwrap().insert(
            e.lease.clone(),
            Slot {
                client: client.clone(),
                _guard: guard,
            },
        );
        let weak = Arc::downgrade(&self.0);
        let current = Arc::downgrade(&client);
        let (db, key, lease) = (reg.db.clone(), e.key.clone(), e.lease.clone());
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
                let record = sqlx::query_scalar::<_, String>(
                    "SELECT record FROM lanes WHERE key=? AND lease=?",
                )
                .bind(&key)
                .bind(&lease)
                .fetch_optional(&db)
                .await;
                let Some(entry) = record
                    .ok()
                    .flatten()
                    .and_then(|s| super::database::decode(&s).ok())
                else {
                    break;
                };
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
                    .is_some_and(|s| current.ptr_eq(&Arc::downgrade(&s.client)))
                {
                    map.remove(&lease);
                }
            }
        });
        Ok(Session::Native(client))
    }
}
