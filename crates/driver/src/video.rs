use bytes::Bytes;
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
