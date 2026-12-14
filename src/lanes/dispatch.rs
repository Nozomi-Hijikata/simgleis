use super::cli::Pool;
use super::{Action, Owner, Registry, Selector, lifecycle, operations};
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
        tolerance,
    } = &op
    {
        println!(
            "{}",
            super::visual::compare(before, &std::fs::read(after)?, *tolerance)?
        );
        return Ok(true);
    }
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
    let reg = Registry::open().await?;
    if let Action::Stats { limit } | Action::Trace { limit } = op {
        let history = reg
            .history(
                sel.lane.as_deref(),
                limit,
                matches!(op, Action::Trace { .. }),
            )
            .await?;
        println!("{}", serde_json::to_string_pretty(&history)?);
        return Ok(true);
    }
    let owner = Owner::current(&sel)?;
    let name = owner.name(&sel)?;
    reg.measure(
        &name,
        "cli",
        op.label(),
        execute(reg.clone(), owner, &name, op, abort, sel.on_error),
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
) -> Result<bool> {
    match op {
        #[cfg(feature = "dashboard")]
        Action::Dashboard { port, view_only } => {
            dashboard::serve(reg, owner, port, view_only, abort).await?
        }
        Action::Status => println!(
            "{}",
            serde_json::to_string_pretty(&reg.status(&owner).await?)?
        ),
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
                if !acquire(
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
            acquire(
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
            .await?;
        }
        Action::Renew { watch: true } => {
            tokio::select! {
              r=super::agent::keep_alive(&reg,&owner,name)=>r?,
              _=abort.changed()=>{}
            }
        }
        Action::Wait {
            identifier: None,
            stable,
            ..
        } => {
            tokio::select! {
              r=super::agent::wait_tree(&reg,&owner,name,stable,on_error.as_deref())=>r?,
              _=abort.changed()=>{}
            }
        }
        _ => operate(&reg, &owner, name, op, on_error.as_deref(), abort).await?,
    }
    Ok(true)
}
