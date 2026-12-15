use bytes::Bytes;
use std::sync::{Arc, Mutex, Weak};
use tokio::{
    sync::watch,
    time::{Duration, Instant, sleep_until},
};
#[derive(Default)]
pub struct Frame {
    pub jpeg: Bytes,
    pub sequence: u64,
}

#[derive(Clone)]
pub struct Changes {
    frames: Option<watch::Receiver<Frame>>,
    seen: u64,
}
impl Changes {
    pub fn new(mut frames: Option<watch::Receiver<Frame>>) -> Self {
        let seen = frames
            .as_mut()
            .map_or(0, |rx| rx.borrow_and_update().sequence);
        Self { frames, seen }
    }
    pub async fn pause(&mut self, fallback: Duration) {
        let start = Instant::now();
        let deadline = start + fallback;
        if let Some(rx) = &mut self.frames {
            let seen = self.seen;
            match tokio::time::timeout_at(deadline, async {
                rx.wait_for(|f| f.sequence != seen).await.map(|_| ())
            })
            .await
            {
                Ok(Ok(())) => {
                    // Coalesce animation bursts and include frames received during the AX read.
                    sleep_until(deadline.min(start + Duration::from_millis(50))).await;
                    self.seen = rx.borrow_and_update().sequence;
                    return;
                }
                Ok(Err(_)) => self.frames = None,
                Err(_) => return,
            }
        }
        sleep_until(deadline).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn idle_frames_heartbeat_without_advancing_sequence() {
        let (tx, mut rx) = watch::channel(Frame::default());
        let mut publisher = Publisher::default();
        let image = Bytes::from_static(b"first");
        publisher.push(&tx, image.clone());
        assert_eq!(rx.borrow_and_update().sequence, 1);
        publisher.push(&tx, image.clone());
        assert!(!rx.has_changed().unwrap());
        tokio::time::advance(Duration::from_millis(500)).await;
        publisher.push(&tx, Bytes::copy_from_slice(&image));
        assert!(rx.has_changed().unwrap());
        assert_eq!(rx.borrow_and_update().sequence, 1);
        publisher.push(&tx, Bytes::from_static(b"next"));
        assert_eq!(rx.borrow().sequence, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn change_hints_are_coalesced_and_heartbeats_are_ignored() {
        let (tx, rx) = watch::channel(Frame::default());
        let mut changes = Changes::new(Some(rx));
        let fallback = Duration::from_millis(250);
        let start = Instant::now();
        for sequence in 1..=3 {
            tx.send_replace(Frame {
                sequence,
                ..Default::default()
            });
        }
        changes.pause(fallback).await;
        assert_eq!(start.elapsed(), Duration::from_millis(50));
        tx.send_replace(Frame {
            sequence: 3,
            ..Default::default()
        });
        let start = Instant::now();
        changes.pause(fallback).await;
        assert_eq!(start.elapsed(), fallback);
    }

    #[tokio::test(start_paused = true)]
    async fn unavailable_video_preserves_poll_interval() {
        let (tx, rx) = watch::channel(Frame::default());
        let mut changes = Changes::new(Some(rx));
        drop(tx);
        let poll = Duration::from_millis(120);
        for _ in 0..2 {
            let start = Instant::now();
            changes.pause(poll).await;
            assert_eq!(start.elapsed(), poll);
        }
    }
}

#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Weak<watch::Sender<Frame>>>>);
impl Feed {
    pub fn active(&self) -> Option<watch::Receiver<Frame>> {
        let tx = self.0.lock().unwrap().upgrade()?;
        let rx = tx.subscribe();
        (tx.receiver_count() > 1).then_some(rx)
    }
    pub fn subscribe<F>(
        &self,
        start: impl FnOnce(Arc<watch::Sender<Frame>>) -> F + Send + 'static,
    ) -> watch::Receiver<Frame>
    where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let mut slot = self.0.lock().unwrap();
        if let Some(tx) = slot.upgrade() {
            // Subscribe before checking. A sender with no other readers may already be shutting down.
            let rx = tx.subscribe();
            if tx.receiver_count() > 1 {
                return rx;
            }
        }
        let (tx, rx) = watch::channel(Frame::default());
        let tx = Arc::new(tx);
        *slot = Arc::downgrade(&tx);

        tokio::spawn(async move {
            tokio::select! {
                _ = tx.closed() => {},
                _ = start(tx.clone()) => {},
            }
        });
        rx
    }
}

pub struct Publisher {
    last: Instant,
    sequence: u64,
}
impl Default for Publisher {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            sequence: 0,
        }
    }
}
impl Publisher {
    pub fn push(&mut self, tx: &watch::Sender<Frame>, jpeg: Bytes) {
        // The native encoder reuses the same Bytes allocation for an idle
        // surface. Keep the content comparison for freshly encoded frames.
        let changed = {
            let frame = tx.borrow();
            !std::ptr::eq(frame.jpeg.as_ref(), jpeg.as_ref()) && frame.jpeg != jpeg
        };
        if changed {
            self.sequence += 1
        } else if self.last.elapsed() < Duration::from_millis(500) {
            return;
        }
        self.last = Instant::now();
        tx.send_replace(Frame {
            jpeg,
            sequence: self.sequence,
        });
    }
}
