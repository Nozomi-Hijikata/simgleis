//! Bounded FIFO mailboxes. A lane is serial, independent lanes run concurrently.
//! Weak senders let the task retire as soon as the last pending caller leaves.
use anyhow::{Result, anyhow};
use std::{cell::RefCell, collections::HashMap, pin::Pin};
use tokio::sync::{mpsc, oneshot};

type Job = Pin<Box<dyn Future<Output = ()>>>;
#[derive(Default)]
pub struct Actors(RefCell<HashMap<String, mpsc::WeakSender<Job>>>);
impl Actors {
    pub fn enqueue<T: 'static, F: Future<Output = Result<T>> + 'static>(
        &self,
        name: &str,
        work: F,
    ) -> Result<impl Future<Output = Result<T>> + use<T, F>> {
        let (reply, response) = oneshot::channel();
        let mut lanes = self.0.borrow_mut();
        lanes.retain(|_, v| v.strong_count() != 0);
        let tx = if let Some(tx) = lanes.get(name).and_then(|v| v.upgrade()) {
            tx
        } else {
            let (tx, mut inbox) = mpsc::channel::<Job>(32);
            lanes.insert(name.to_owned(), tx.downgrade());
            tokio::task::spawn_local(async move {
                while let Some(job) = inbox.recv().await {
                    job.await;
                }
            });
            tx
        };
        tx.try_send(Box::pin(async move {
            if !reply.is_closed() {
                let _ = reply.send(work.await);
            }
        }))
        .map_err(|_| anyhow!("lane busy, mailbox full"))?;
        Ok(async move {
            let result = response.await;
            drop(tx);
            result?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn fifo_is_bounded_and_other_lanes_make_progress() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let actors = Actors::default();
                let (release, gate) = oneshot::channel();
                let first = actors
                    .enqueue("buyer", async move {
                        gate.await?;
                        Ok(())
                    })
                    .unwrap();
                tokio::task::yield_now().await;
                let mut pending = Vec::new();
                let seen = std::rc::Rc::new(RefCell::new(Vec::new()));
                for i in 0..32 {
                    let seen = seen.clone();
                    pending.push(
                        actors
                            .enqueue("buyer", async move {
                                seen.borrow_mut().push(i);
                                Ok(())
                            })
                            .unwrap(),
                    );
                }
                assert!(actors.enqueue("buyer", async { Ok(()) }).is_err());
                actors
                    .enqueue("seller", async { Ok(()) })
                    .unwrap()
                    .await
                    .unwrap();
                assert!(seen.borrow().is_empty());
                release.send(()).unwrap();
                first.await.unwrap();
                for job in pending {
                    job.await.unwrap();
                }
                assert_eq!(*seen.borrow(), (0..32).collect::<Vec<_>>());
            })
            .await;
    }
}
