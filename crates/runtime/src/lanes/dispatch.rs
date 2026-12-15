use super::cli::Pool;
use super::{Action, Owner, Registry, lifecycle, operations};

use anyhow::Result;
use tokio::sync::watch;
use uuid::Uuid;

use lifecycle::{Request, acquire, prune};
use operations::operate;
pub async fn run(
    reg: &Registry,
    owner: Owner,
    name: &str,
    op: Action,
    abort: watch::Receiver<bool>,
    on_error: Option<std::path::PathBuf>,
    origin: &str,
) -> Result<String> {
    reg.measure(
        name,
        origin,
        op.label(),
        execute(reg.clone(), owner, name, op, abort, on_error),
    )
    .await
}
async fn execute(
    reg: Registry,
    owner: Owner,
    name: &str,
    op: Action,
    mut abort: watch::Receiver<bool>,
    on_error: Option<std::path::PathBuf>,
) -> Result<String> {
    match op {
        Action::Checkpoint { action } => {
            return super::checkpoint::manage(&reg, &owner, name, action).await;
        }
        Action::Fork { checkpoint } => {
            return super::checkpoint::copy(&reg, &owner, &checkpoint, name, false).await;
        }
        Action::Status => return Ok(serde_json::to_string_pretty(&reg.status(&owner).await?)?),
        Action::Pool {
            action: Pool::Drain,
        } => prune(&reg, true, false).await?,
        Action::Prune { idle } => prune(&reg, idle, true).await?,
        Action::Pool {
            action: Pool::Warm { count, spec },
        } => {
            anyhow::ensure!(
                count <= super::maintenance::POOL_LIMIT,
                "pool limit is {} devices",
                super::maintenance::POOL_LIMIT
            );
            for _ in 0..count {
                if *abort.borrow() {
                    break;
                }
                if acquire(
                    &reg,
                    Request {
                        create_only: false,
                        owner: &owner,
                        name: &format!("warm-{}", Uuid::new_v4()),
                        spec: &spec,
                        ttl: None,
                        share: None,
                        retention: None,
                        warm: Some(count),
                    },
                )
                .await?
                .is_none()
                {
                    break;
                }
            }
            return Ok(reg.status(&owner).await?.to_string());
        }
        Action::Up {
            spec,
            ttl,
            share,
            private,
            ephemeral,
            persistent,
        } => {
            return Ok(acquire(
                &reg,
                Request {
                    create_only: false,
                    owner: &owner,
                    name,
                    spec: &spec,
                    ttl,
                    share: (share || private).then_some(share),
                    retention: if ephemeral {
                        Some(super::Retention::Ephemeral)
                    } else if persistent {
                        Some(super::Retention::Persistent)
                    } else {
                        None
                    },
                    warm: None,
                },
            )
            .await?
            .unwrap_or_default());
        }
        Action::Renew { watch: true } => {
            tokio::select! {
              r=super::agent::keep_alive(&reg,&owner,name)=>r?,
              _=abort.changed()=>{}
            }
        }
        Action::Wait {
            identifier,
            gone,
            enabled,
            actionable,
            stable,
            timeout_ms,
            observe,
            ..
        } => {
            let target = identifier.as_deref().map(|id| super::agent::WaitTarget {
                id,
                gone,
                enabled,
                actionable,
            });
            let (lease, snapshot) = tokio::select! {
                r = super::agent::wait_tree(&reg,&owner,name,stable,target,timeout_ms,on_error.as_deref()) => r?,
                _ = abort.changed() => anyhow::bail!("wait interrupted"),
            };
            if observe {
                return Ok(super::semantic::compact(&lease, &snapshot).to_string());
            }
        }
        _ => return operate(&reg, &owner, name, op, on_error.as_deref(), abort).await,
    }
    Ok(String::new())
}
