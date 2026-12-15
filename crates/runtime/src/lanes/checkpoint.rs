//! Cold simulator copies. A pending clone is never a pool candidate or resumable lane.
use super::{Entry, Owner, Phase, Registry, native_pool};
use crate::capacity;
use anyhow::{Context, Result, ensure};
use protocol::valid_name;
use simulator::simctl;
use uuid::Uuid;

#[derive(clap::Subcommand, serde::Serialize, serde::Deserialize)]
pub enum Command {
    /// Shut down the source, clone its disk and boot the source again. Closes apps.
    Create { name: String },
    /// Show this owner's checkpoints.
    List,
    /// Delete one owned checkpoint.
    Delete { name: String },
}

pub(super) async fn manage(
    reg: &Registry,
    owner: &Owner,
    source: &str,
    cmd: Command,
) -> Result<String> {
    match cmd {
        Command::Create { name } => copy(reg, owner, source, &name, true).await,
        Command::List => {
            let entries = reg.entries().await?;
            let items = entries
                .iter()
                .filter(|e| e.checkpoint && e.owner == *owner)
                .map(|e| e.view(owner))
                .collect::<Vec<_>>();
            Ok(serde_json::to_string(&items)?)
        }
        Command::Delete { name } => {
            let (mut e, _lock) = reg.find(&name).await?;
            ensure!(
                e.name == name && e.checkpoint && e.owner == *owner,
                "not an owned checkpoint"
            );
            e.delete(reg).await?;
            Ok(String::new())
        }
    }
}

pub(super) async fn copy(
    reg: &Registry,
    owner: &Owner,
    source: &str,
    name: &str,
    freeze: bool,
) -> Result<String> {
    ensure!(
        valid_name(source) && valid_name(name) && source != name,
        "invalid source or target name"
    );
    reg.collect_due().await?;
    let (mut src, _source_lock) = reg.find(source).await?;
    ensure!(
        src.owner == *owner && src.name == source && !src.expired(),
        "inactive or foreign source"
    );
    ensure!(
        if freeze {
            src.phase == Phase::Ready && !src.checkpoint
        } else {
            src.checkpoint && src.phase == Phase::Recycling
        },
        "expected a ready lane for create or a checkpoint for fork"
    );
    let expected = if freeze { "Booted" } else { "Shutdown" };
    ensure!(
        src.verify().await?.as_deref() == Some(expected),
        "expected source to be {expected}"
    );
    simctl(&["help", "clone"])
        .await
        .context("simctl clone unavailable")?;
    let mut dst = Entry {
        key: Uuid::new_v4().to_string(),
        lease: Uuid::new_v4().to_string(),
        name: name.to_owned(),
        owner: owner.clone(),
        shared: false,
        app: None,
        device: src.device.clone(),
        runtime: src.runtime.clone(),
        udid: None,
        checkpoint: freeze,
        retention: super::Retention::Persistent,
        idle_since: None,
        suspended: false,
        cleanup_pending: false,
        ttl: if freeze { 86400 } else { 3600 },
        expires: 0,
        // Recover interrupted copies via release/prune, never by creating a blank device.
        phase: Phase::Deleting,
    };
    let host = capacity::Host::scan().await?;
    let (_target_lock, _reservation) = {
        let _guard = reg.guard().await?;
        let entries = reg.entries().await?;
        ensure!(
            !entries
                .iter()
                .any(|e| e.phase != Phase::Idle && e.name == name),
            "target name already exists"
        );
        host.capacity(reg, &entries)?.require()?;
        let lock = dst.lock(reg)?;
        dst.touch(reg).await?;
        (lock, host.creating(&dst.key)?)
    };
    drop(host);
    let result = async {
        if freeze {
            src.phase = Phase::Preparing;
            src.app = None;
            src.lease = Uuid::new_v4().to_string();
            src.touch(reg).await?;
            native_pool::drain(reg, &src).await?;
            simctl(&["shutdown", src.ready_id().await?]).await?;
        }
        ensure!(
            src.verify().await?.as_deref() == Some("Shutdown"),
            "source must be shut down"
        );
        let id = src.udid.as_deref().context("missing source device")?;
        let cloned = simctl(&["clone", id, &dst.sim_name()]).await?;
        Uuid::parse_str(&cloned).context("invalid clone identifier")?;
        ensure!(cloned != id, "clone returned source identifier");
        dst.udid = Some(cloned);
        dst.save(reg).await?;
        ensure!(
            dst.verify().await?.as_deref() == Some("Shutdown"),
            "unexpected clone state"
        );
        if freeze {
            // Keep a v1-compatible, non-interactive phase. Old clients cannot acquire it.
            dst.phase = Phase::Recycling;
        } else {
            dst.prepare(reg).await?;
            dst.phase = Phase::Ready;
        }
        dst.touch(reg).await
    }
    .await;
    let restore = async {
        if freeze {
            src.prepare(reg).await?;
            src.phase = Phase::Ready;
            src.touch(reg).await?;
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;
    if let Err(err) = result {
        if let Err(cleanup) = dst.delete(reg).await {
            eprintln!("unable to clean up {name}: {cleanup:#}");
        }
        if let Err(reboot) = restore {
            return Err(err.context(format!(
                "source restart failed ({reboot:#}). Run up --lane {source}"
            )));
        }
        return Err(err);
    }
    restore.with_context(|| {
        format!("created {name}, but source restart failed. Run up --lane {source}")
    })?;
    Ok(dst.view(owner).to_string())
}
