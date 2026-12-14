//! One in-flight AX sample per lease. No completed sample is used for new reads.
use super::{Entry, Owner, Registry, agent, warm};
use crate::driver::{DeviceDriver, video::Changes};
use anyhow::Result;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::{OnceCell, watch};

#[derive(Clone, Default)]
pub(super) struct Feeds(Arc<Mutex<HashMap<String, Weak<Feed>>>>);
#[derive(Default)]
pub(super) struct Feed {
    pending: Mutex<Weak<OnceCell<Sample>>>,
    wake: watch::Sender<()>,
    // Keep a single subscription for the lifetime of this group of waiters.
    // A closed stream falls back to polling without reconnecting on every AX sample.
    frames: std::sync::OnceLock<Changes>,
}
#[derive(Clone)]
pub(super) struct Sample {
    pub tree: Arc<Value>,
    pub frames: Changes,
}
impl Feeds {
    pub fn subscribe(&self, lease: &str) -> Arc<Feed> {
        let mut feeds = self.0.lock().unwrap();
        feeds.retain(|_, f| f.strong_count() > 0);
        if let Some(f) = feeds.get(lease).and_then(Weak::upgrade) {
            return f;
        }
        let f = Arc::new(Feed::default());
        feeds.insert(lease.into(), Arc::downgrade(&f));
        f
    }
    pub fn notify(&self, entry: &Entry) {
        if let Some(feed) = self
            .0
            .lock()
            .unwrap()
            .get(&entry.lease)
            .and_then(Weak::upgrade)
        {
            feed.wake.send_replace(());
        }
    }
}
impl Feed {
    fn slot(&self) -> Arc<OnceCell<Sample>> {
        let mut pending = self.pending.lock().unwrap();
        if let Some(active) = pending.upgrade().filter(|s| s.get().is_none()) {
            return active;
        }
        let cell = Arc::new(OnceCell::new());
        *pending = Arc::downgrade(&cell);
        cell
    }
    pub fn events(&self) -> watch::Receiver<()> {
        self.wake.subscribe()
    }
    pub async fn sample(
        &self,
        reg: &Registry,
        owner: &Owner,
        name: &str,
        lease: &str,
    ) -> Result<Sample> {
        self.slot()
            .get_or_try_init(|| async {
                let _turn = reg.actors.enter(name).await?;
                let (e, _lock) = agent::owned(reg, owner, name, lease).await?;
                let id = e.ready_id().await?;
                let mut h = warm::connect(reg, &e, id).await?;
                let frames = self.frames.get_or_init(|| h.changes()).clone();
                let tree = Arc::new(agent::tree(&mut h).await?);
                Ok(Sample { tree, frames })
            })
            .await
            .cloned()
    }
}
#[cfg(test)]
#[test]
fn active_readers_share_only_within_one_generation() {
    let feeds = Feeds::default();
    let f = feeds.subscribe("one");
    let first = f.slot();
    assert!(Arc::ptr_eq(&first, &feeds.subscribe("one").slot()));
    assert!(!Arc::ptr_eq(&first, &feeds.subscribe("two").slot()));
    assert!(
        first
            .set(Sample {
                tree: Arc::new(Value::Null),
                frames: Changes::new(None)
            })
            .is_ok()
    );
    assert!(!Arc::ptr_eq(&first, &f.slot()));
}
