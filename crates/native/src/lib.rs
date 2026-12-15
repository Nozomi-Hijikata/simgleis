//! In-process Simulator driver. One serial control thread per active device.
//! Cancellation never frees a device lock underneath a native call.
use anyhow::{Context, Result, ensure};
use driver::video::{Changes, Feed, Frame};
use serde_json::Value;
use std::{
    fs::File,
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::sync::{Mutex, OwnedMutexGuard, oneshot, watch};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
mod grid;
#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
mod keyboard;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod apple {
    use super::*;
    pub fn check() -> Result<()> {
        anyhow::bail!("native input requires Apple Silicon and Xcode")
    }
    pub fn run(_: &str, _: mpsc::Receiver<Work>, ready: oneshot::Sender<Result<()>>) {
        let _ = ready.send(check());
    }
    pub fn stream(_: &str, _: &watch::Sender<Frame>) -> Result<()> {
        check()
    }
}

#[cfg(feature = "test-driver")]
mod double;

pub fn check() -> Result<()> {
    #[cfg(feature = "test-driver")]
    if double::active() {
        return Ok(());
    }
    apple::check()
}

/// Presence is only for a yes/no assertion. It may omit hit-tested elements
/// when the fresh tree already contains the requested normalized identifier.
pub enum Query {
    Adaptive,
    Exhaustive,
    Presence(String),
}
impl Query {
    pub fn configured() -> Self {
        if std::env::var_os("SIMGLEIS_AX_MODE").is_some_and(|m| m == "exhaustive") {
            Self::Exhaustive
        } else {
            Self::Adaptive
        }
    }
}
pub struct Sample {
    pub snapshot: Value,
    pub probes: usize,
    /// Translator requests for the successful tree walk, before hit testing.
    pub walk_requests: usize,
    /// Translator requests for this walk and any subsequent hit testing.
    pub requests: usize,
    pub walk: Duration,
    pub grid: Duration,
}

#[cfg_attr(
    not(all(target_os = "macos", target_arch = "aarch64")),
    allow(dead_code)
)]
enum Op {
    Ax(std::time::Instant, Query),
    Touch([f64; 2], Option<[f64; 2]>, u64),
    Type(String),
}
#[cfg_attr(
    not(all(target_os = "macos", target_arch = "aarch64")),
    allow(dead_code)
)]
struct Work {
    op: Op,
    reply: oneshot::Sender<Result<Option<Sample>>>,
    _turn: OwnedMutexGuard<()>,
}

pub struct Device {
    id: String,
    lease: Option<Arc<File>>,
    tx: mpsc::Sender<Work>,
    turn: Arc<Mutex<()>>,
    frames: Feed,
}
impl Device {
    pub async fn start(id: &str, lease: Option<Arc<File>>) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (ready, opened) = oneshot::channel();
        let device = id.to_owned();
        let guard = lease.clone();
        std::thread::Builder::new()
            .name("simgleis-control".into())
            .spawn(move || {
                let _lease = guard;
                #[cfg(feature = "test-driver")]
                if double::active() {
                    return double::run(&device, rx, ready);
                }
                apple::run(&device, rx, ready);
            })?;
        tokio::time::timeout(Duration::from_secs(10), opened)
            .await
            .context("native open timed out")???;
        Ok(Self {
            id: id.into(),
            lease,
            tx,
            turn: Arc::default(),
            frames: Feed::default(),
        })
    }
    async fn call(&self, op: Op, limit: Duration) -> Result<Option<Sample>> {
        let turn = self
            .turn
            .clone()
            .try_lock_owned()
            .context("lane busy: native operation still in flight")?;
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Work {
                op,
                reply,
                _turn: turn,
            })
            .map_err(|_| anyhow::anyhow!("native worker stopped"))?;
        tokio::time::timeout(limit, rx)
            .await
            .context("native operation timed out. Inspect before retrying")??
    }
    pub async fn read(&self, query: Query, limit: Duration) -> Result<Sample> {
        self.call(Op::Ax(std::time::Instant::now() + limit, query), limit)
            .await?
            .context("missing AX observation")
    }
    pub async fn snapshot(&self, limit: Duration) -> Result<Value> {
        Ok(self.read(Query::configured(), limit).await?.snapshot)
    }
    pub async fn touch(&self, from: [f64; 2], to: Option<[f64; 2]>, hold: u64) -> Result<()> {
        ensure!(
            from.iter()
                .chain(to.iter().flatten())
                .all(|v| (0.0..=1.0).contains(v))
                && (8..=100).contains(&hold),
            "invalid touch"
        );
        self.call(Op::Touch(from, to, hold), driver::NORMAL).await?;
        Ok(())
    }
    pub async fn type_text(&self, text: &str) -> Result<()> {
        ensure!(
            (1..=1024).contains(&text.len()) && text.bytes().all(|c| (32..=126).contains(&c)),
            "expected printable ASCII"
        );
        self.call(Op::Type(text.to_owned()), driver::NORMAL).await?;
        Ok(())
    }
    pub fn changes(&self) -> Changes {
        Changes::new(self.frames.active())
    }
    pub fn subscribe(&self) -> watch::Receiver<Frame> {
        let (id, guard) = (self.id.clone(), self.lease.clone());
        self.frames.subscribe(move |tx| async move {
            tokio::task::spawn_blocking(move || {
                let _lease = guard;
                #[cfg(feature = "test-driver")]
                if double::active() {
                    return double::stream(&id, &tx);
                }
                apple::stream(&id, &tx)
            })
            .await?
        })
    }
}

/// Shared worker for one lease, or one disposable batch device.
#[derive(Clone)]
pub struct Session(pub Arc<Device>);

impl driver::DeviceDriver for Session {
    async fn snapshot(&mut self, limit: Duration) -> Result<Value> {
        self.0.snapshot(limit).await
    }
    async fn presence_sample(&mut self, id: &str, limit: Duration) -> Result<Value> {
        let query = match Query::configured() {
            Query::Exhaustive => Query::Exhaustive,
            _ => Query::Presence(id.into()),
        };
        Ok(self.0.read(query, limit).await?.snapshot)
    }
    async fn tap_point(&mut self, p: [f64; 2], _raw: bool) -> Result<()> {
        self.0.touch(p, None, driver::hold_ms()).await
    }
    async fn type_text(&self, text: &str) -> Result<()> {
        self.0.type_text(text).await
    }
    async fn swipe(&mut self, from: [f64; 2], to: [f64; 2], _raw: bool) -> Result<()> {
        self.0.touch(from, Some(to), 16).await
    }
    fn changes(&self) -> Changes {
        self.0.changes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn harness() -> (Device, mpsc::Receiver<Work>) {
        let (tx, rx) = mpsc::channel();
        (
            Device {
                id: "test".into(),
                tx,
                lease: None,
                turn: Arc::default(),
                frames: Feed::default(),
            },
            rx,
        )
    }
    #[tokio::test]
    async fn validate_before_dispatch() {
        let (device, rx) = harness();
        for text in ["", "\n", "日本語", &"a".repeat(1025)] {
            assert!(device.type_text(text).await.is_err());
        }
        for p in [[f64::NAN, 0.5], [1.1, 0.5], [-0.2, 0.5]] {
            assert!(device.touch([0.5, 0.5], Some(p), 16).await.is_err());
        }
        assert!(rx.try_recv().is_err());
    }
    #[tokio::test]
    async fn timeout_keeps_turn_until_worker_finishes() {
        let (device, rx) = harness();
        assert!(
            device
                .call(Op::Touch([0.5, 0.5], None, 40), Duration::ZERO)
                .await
                .is_err()
        );
        let request = rx.try_recv().unwrap();
        assert!(request.reply.is_closed());
        assert!(device.touch([0.5, 0.5], None, 40).await.is_err());
        assert!(rx.try_recv().is_err());
        drop(request);
        assert!(device.turn.try_lock().is_ok());
    }
}
