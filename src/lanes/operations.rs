use super::Screens;
use super::{Action, Entry, Owner, Phase, Registry, screens, warm};
use crate::driver::{NORMAL, sim};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

async fn input(reg: &Registry, entry: &Entry, id: &str, op: &Action) -> Result<Option<String>> {
    if let Action::Tap { x, y, .. } = op {
        ensure!(
            (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y),
            "coordinates must be in [0,1]"
        );
    }
    let mut h = reg
        .stage(&entry.name, "connect-helper", warm::connect(reg, entry, id))
        .await?;
    let expected = match op {
        Action::Tap {
            x,
            y,
            wait_for,
            raw,
        } => {
            reg.stage(&entry.name, "dispatch-tap", h.tap_point([*x, *y], *raw))
                .await?;
            wait_for
        }
        Action::TapId {
            identifier,
            wait_for,
        } => {
            h.tap_id(identifier).await?;
            wait_for
        }
        Action::Inspect { id } => {
            let raw = h.request(&["ax"], NORMAL).await?;
            let Some(identifier) = id else {
                return Ok(Some(raw));
            };
            let mut snapshot: Value = serde_json::from_str(&raw)?;
            let elements = snapshot["elements"]
                .as_array_mut()
                .context("missing AX elements")?;
            elements.retain(|element| element["id"] == identifier.as_str());
            return Ok(Some(
                json!({"screen":snapshot["screen"],"elements":snapshot["elements"]}).to_string(),
            ));
        }
        Action::Wait { identifier } => return h.wait_for(identifier).await.map(|_| None),
        _ => bail!("invalid input operation"),
    };
    if let Some(identifier) = expected {
        h.wait_for(identifier)
            .await
            .context("tap sent, verification failed. Inspect before retrying")?;
    }
    Ok(None)
}

pub struct LiveSource {
    pub port: u16,
    pub id: String,
    entry: Entry,
}

impl LiveSource {
    pub async fn current(&self, reg: &Registry, owner: &Owner) -> bool {
        self.entry.reload(reg).await.is_ok_and(|e| {
            e.name == self.entry.name
                && e.lease == self.entry.lease
                && e.udid == self.entry.udid
                && e.allowed(owner)
        })
    }
}

pub async fn live_source(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    screens: &Screens,
) -> Result<LiveSource> {
    let (entry, _lock) = reg.find(name).await?;
    ensure!(
        entry.name == name && entry.lease == lease && entry.allowed(owner),
        "stale or inaccessible lease"
    );
    let devices = screens.devices().await?;
    ensure!(
        entry.verify_in(&devices)?.as_deref() == Some("Booted"),
        "simulator unavailable. Resume with up"
    );
    let id = entry.udid.clone().context("missing device")?;
    let helper = warm::connect(reg, &entry, &id).await?;
    ensure!(helper.video, "no stream advertised");
    Ok(LiveSource {
        port: helper.port,
        id,
        entry,
    })
}

pub async fn web_action(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    op: Action,
) -> Result<Vec<u8>> {
    let (mut e, _lock) = reg.find(name).await?;
    ensure!(
        e.name == name && e.lease == lease && e.allowed(owner),
        "stale or inaccessible lease"
    );
    let id = reg.stage(name, "verify-device", e.ready_id()).await?;
    let result = input(reg, &e, id, &op).await?;
    if matches!(op, Action::Tap { .. }) {
        e.renew(reg).await?;
    }
    Ok(result.unwrap_or_else(|| "{}".into()).into_bytes())
}

pub(super) async fn operate(reg: &Registry, owner: &Owner, name: &str, op: Action) -> Result<()> {
    let (mut e, _lock) = reg.find(name).await?;
    ensure!(
        e.name == name && e.owner == *owner,
        "lane belongs to another worktree or agent"
    );
    if let Action::Release { pool } = op {
        if pool {
            e.recycle(reg).await?;
        } else {
            e.delete(reg).await?;
        }
        return Ok(());
    }
    ensure!(
        e.phase == Phase::Ready && !e.expired(),
        "lease expired or unavailable. Run up"
    );
    let id = reg.stage(name, "verify-device", e.ready_id()).await?;
    match &op {
        Action::Renew => {}
        Action::Install { app } => {
            let app = app.canonicalize()?;
            ensure!(
                app.is_dir() && app.extension().is_some_and(|s| s == "app"),
                "expected a Simulator .app"
            );
            sim(&["install", id, app.to_str().context("invalid path")?]).await?;
        }
        Action::Launch { bundle, args } => {
            let mut command = vec!["launch", id, bundle];
            command.extend(args.iter().map(String::as_str));
            println!("{}", sim(&command).await?);
        }
        Action::Terminate { bundle } => {
            sim(&["terminate", id, bundle]).await?;
        }
        Action::Screenshot { output } => {
            let path = output
                .clone()
                .unwrap_or_else(|| PathBuf::from(format!("{name}-{}.png", Uuid::new_v4())));
            let data = screens::capture(reg, id).await?;
            File::create_new(&path)?.write_all(&data)?;
            println!("{}", path.display());
        }
        Action::Tap { .. }
        | Action::TapId { .. }
        | Action::Inspect { .. }
        | Action::Wait { .. } => {
            if let Some(raw) = input(reg, &e, id, &op).await? {
                println!("{raw}");
            }
        }
        _ => bail!("invalid lane command"),
    }
    e.renew(reg).await?;
    if matches!(op, Action::Renew) {
        println!("{}", e.view(owner));
    }
    Ok(())
}
