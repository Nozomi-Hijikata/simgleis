use super::cli::Pool;
use super::{Action, Owner, OwnerExt, Registry, Selector, lifecycle, operations};
#[cfg(feature = "dashboard")]
use crate::dashboard;
use anyhow::Result;
use tokio::sync::watch;
use uuid::Uuid;

use lifecycle::{Request, acquire, prune};
use operations::operate;
pub async fn dispatch(op: Action, sel: Selector, abort: watch::Receiver<bool>) -> Result<bool> {
    if let Action::Diff {
        before,
        after: Some(after),
        options,
    } = &op
    {
        let report = visual::files(before, after, options)?;
        println!("{report}");
        return Ok(report["passed"] == true);
    }
    let live_diff = matches!(op, Action::Diff { .. });
    let mut op = op;
    if let Action::Type {
        text, stdin: true, ..
    } = &mut op
    {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().take(1027).read_to_string(&mut s)?;
        if s.ends_with('\n') {
            s.pop();
            if s.ends_with('\r') {
                s.pop();
            }
        }
        *text = Some(s);
    }

    if let Action::Stats { limit, filter, .. } | Action::Trace { limit, filter } = &op {
        let report = match &op {
            Action::Stats {
                all_lanes, sort, ..
            } => Some(super::history::Summary {
                all_lanes: *all_lanes,
                sort: *sort,
            }),
            _ => None,
        };
        let history = Registry::open()
            .await?
            .history(sel.lane.as_deref(), *limit, filter, report)
            .await?;
        println!("{}", serde_json::to_string_pretty(&history)?);
        return Ok(true);
    }
    let owner = Owner::current(&sel)?;
    let name = owner.name(&sel)?;
    let output = if sel.on_error.is_none() && crate::daemon::enabled(&op) {
        crate::daemon::call(owner, &name, op, abort, false).await?
    } else {
        run(
            &Registry::open().await?,
            owner,
            &name,
            op,
            abort,
            sel.on_error,
            "cli",
        )
        .await?
    };
    if !output.is_empty() {
        println!("{output}");
    }
    if live_diff {
        return Ok(serde_json::from_str::<serde_json::Value>(&output)?["passed"] == true);
    }
    Ok(true)
}

pub(crate) async fn run(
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
        #[cfg(feature = "dashboard")]
        Action::Dashboard { port, view_only } => {
            dashboard::serve(reg, owner, port, view_only, abort, None).await?
        }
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
                        warm: Some(count),
                    },
                )
                .await?
                .is_none()
                {
                    break;
                }
            }
            println!("{}", reg.status(&owner).await?);
        }
        Action::Up {
            spec,
            ttl,
            share,
            private,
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
                _ = abort.changed() => return Ok(String::new()),
            };
            if observe {
                return Ok(super::semantic::compact(&lease, &snapshot).to_string());
            }
        }
        _ => return operate(&reg, &owner, name, op, on_error.as_deref(), abort).await,
    }
    Ok(String::new())
}
