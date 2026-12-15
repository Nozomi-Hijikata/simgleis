//! One listener per registry. Serialize bind, reuse and shutdown independently
//! of lane operations. The URL is a capability scoped to the original owner.
use anyhow::{Context, Result, ensure};
use runtime::lanes::{Owner, Registry};
use tokio::{
    sync::{Mutex, oneshot, watch},
    task::JoinHandle,
    time::{Duration, timeout},
};

#[derive(Default)]
pub(super) struct Console(Mutex<Option<Server>>);

struct Server {
    owner: Owner,
    view_only: bool,
    port: u16,
    url: String,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<()>>,
}

impl Console {
    pub fn running(&self) -> bool {
        self.0.try_lock().map_or(true, |slot| {
            slot.as_ref().is_some_and(|s| !s.task.is_finished())
        })
    }

    pub async fn stop(&self, owner: Option<&Owner>) -> Result<()> {
        let mut slot = self.0.lock().await;
        if let Some(server) = slot.as_ref() {
            ensure!(
                owner.is_none_or(|o| o == &server.owner),
                "dashboard belongs to another worktree or agent"
            );
        }
        if let Some(mut server) = slot.take() {
            server.stop.send_replace(true);
            if timeout(Duration::from_secs(2), &mut server.task)
                .await
                .is_err()
            {
                server.task.abort();
                let _ = server.task.await;
            }
        }
        Ok(())
    }

    pub async fn open(
        &self,
        reg: Registry,
        owner: Owner,
        port: u16,
        view_only: bool,
    ) -> Result<String> {
        let mut slot = self.0.lock().await;
        if let Some(server) = slot.as_ref().filter(|s| !s.task.is_finished()) {
            ensure!(
                server.owner == owner,
                "dashboard belongs to another worktree or agent"
            );
            ensure!(
                server.view_only == view_only,
                "dashboard mode differs. Run simgleis dashboard --stop before changing mode"
            );
            ensure!(
                port == 0 || port == server.port,
                "dashboard already listening on port {}. Run simgleis dashboard --stop before changing port",
                server.port
            );
            return Ok(server.url.clone());
        }
        let (stop, abort) = watch::channel(false);
        let (ready, started) = oneshot::channel();
        let task = tokio::task::spawn_local(dashboard::serve(
            reg,
            owner.clone(),
            port,
            view_only,
            abort,
            Some(ready),
        ));
        let Ok((port, url)) = started.await else {
            task.await.context("dashboard task failed")??;
            anyhow::bail!("dashboard stopped before startup");
        };
        *slot = Some(Server {
            owner,
            view_only,
            port,
            url: url.clone(),
            stop,
            task,
        });
        Ok(url)
    }
}
