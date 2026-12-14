//! Bounded FIFO mailboxes. A lane is serial, independent lanes run concurrently.
//! Weak senders let the task retire as soon as the last pending caller leaves.
use anyhow::{Result, anyhow};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{mpsc, oneshot};

type Ticket = oneshot::Sender<oneshot::Sender<()>>;

// The mailbox grants one turn at a time. The caller drives its own future,
// so local MCP jobs and Send dashboard tasks can use the same queue.
pub struct Turn {
    _done: oneshot::Sender<()>,
    _mailbox: mpsc::Sender<Ticket>,
}
#[derive(Default, Clone)]
pub struct Actors(Arc<Mutex<HashMap<String, mpsc::WeakSender<Ticket>>>>);
impl Actors {
    fn reserve(&self, name: &str) -> Result<impl Future<Output = Result<Turn>> + Send + use<>> {
        let (reply, response) = oneshot::channel();
        let mut lanes = self.0.lock().unwrap();
        lanes.retain(|_, v| v.strong_count() != 0);
        let tx = if let Some(tx) = lanes.get(name).and_then(|v| v.upgrade()) {
            tx
        } else {
            let (tx, mut inbox) = mpsc::channel::<Ticket>(32);
            lanes.insert(name.to_owned(), tx.downgrade());
            tokio::spawn(async move {
                while let Some(next) = inbox.recv().await {
                    let (done, wait) = oneshot::channel();
                    if next.send(done).is_ok() {
                        let _ = wait.await;
                    }
                }
            });
            tx
        };
        tx.try_send(reply)
            .map_err(|_| anyhow!("lane busy, mailbox full"))?;
        Ok(async move {
            Ok(Turn {
                _done: response.await?,
                _mailbox: tx,
            })
        })
    }
    pub async fn enter(&self, name: &str) -> Result<Turn> {
        self.reserve(name)?.await
    }

    pub fn enqueue<T: 'static, F: Future<Output = Result<T>> + 'static>(
        &self,
        name: &str,
        work: F,
    ) -> Result<impl Future<Output = Result<T>> + use<T, F>> {
        let ticket = self.reserve(name)?;
        let (reply, response) = oneshot::channel();
        tokio::task::spawn_local(async move {
            if let Ok(_turn) = ticket.await
                && !reply.is_closed()
            {
                let _ = reply.send(work.await);
            }
        });
        Ok(async move { response.await? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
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
