#[cfg(feature = "dashboard")]
use super::Screens;
use super::{Action, Entry, Owner, Phase, Registry, agent, screens, semantic, warm};
use crate::driver::{NORMAL, sim};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

async fn install(id: &str, app: &std::path::Path) -> Result<()> {
    let app = app.canonicalize()?;
    ensure!(
        app.is_dir() && app.extension().is_some_and(|s| s == "app"),
        "expected a Simulator .app"
    );
    sim(&["install", id, app.to_str().context("invalid path")?]).await?;
    Ok(())
}

async fn input(reg: &Registry, entry: &Entry, id: &str, op: &Action) -> Result<Option<String>> {
    let reference = if let Action::Tap { x, y, .. } = op {
        x.point(*y)?.is_none()
    } else {
        false
    };
    let observe = matches!(
        op,
        Action::Tap { observe: true, .. }
            | Action::TapId { observe: true, .. }
            | Action::Swipe { observe: true, .. }
            | Action::Type { observe: true, .. }
    );
    let mut h = reg
        .stage(&entry.name, "connect-helper", warm::connect(reg, entry, id))
        .await?;
    let recording = agent::Recording::open(op)?;
    let verify_change = matches!(
        op,
        Action::Tap { wait: true, .. } | Action::TapId { wait: true, .. }
    );
    let before = if recording.is_some() || verify_change || reference || observe {
        Some(agent::tree(&mut h).await?)
    } else {
        None
    };
    let expected = match op {
        Action::Tap {
            x,
            y,
            wait_for,
            raw,
            ..
        } => {
            let point = match x {
                super::cli::TapTarget::Reference(r) => semantic::resolve(
                    &entry.lease,
                    before.as_ref().context("missing observation")?,
                    r,
                )?,
                super::cli::TapTarget::Coordinate(_) => {
                    x.point(*y)?.context("expected coordinates")?
                }
            };
            reg.stage(&entry.name, "dispatch-tap", h.tap_point(point, *raw))
                .await?;
            wait_for
        }
        Action::TapId {
            identifier,
            wait_for,
            ..
        } => {
            if let Some(snapshot) = &before {
                h.tap(crate::driver::element_center(snapshot, identifier)?)
                    .await?;
            } else {
                h.tap_id(identifier).await?;
            }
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
        Action::Observe { compact: true, .. } => {
            return Ok(Some(
                semantic::compact(&entry.lease, &agent::tree(&mut h).await?).to_string(),
            ));
        }
        Action::Observe { since, .. } => {
            return agent::observe(&mut h, since.as_deref()).await.map(Some);
        }
        Action::Wait {
            identifier: Some(identifier),
            gone,
            enabled,
            ..
        } => {
            if !gone && !enabled {
                return h.wait_for(identifier).await.map(|_| None);
            }
            return agent::wait_id(&mut h, identifier, *gone)
                .await
                .map(|_| None);
        }
        Action::Swipe { points, raw, .. } => {
            let [x1, y1, x2, y2] = points.as_slice() else {
                bail!("expected four coordinates")
            };
            let (from, to, raw) = ([*x1, *y1], [*x2, *y2], *raw);
            ensure!(
                from.iter()
                    .chain(to.iter())
                    .all(|v| (0.0..=1.0).contains(v)),
                "invalid swipe"
            );
            let steps = (0..=12)
                .map(|i| {
                    let t = i as f64 / 12.;
                    let kind = match i {
                        0 => "begin",
                        12 => "end",
                        _ => "move",
                    };
                    json!({
                        "type":kind,
                        "x":from[0]+(to[0]-from[0])*t,
                        "y":from[1]+(to[1]-from[1])*t,
                        "delayMs":16
                    })
                })
                .collect::<Vec<_>>();
            let body = serde_json::to_string(&steps)?;
            let mut args = vec!["gesture", &body];
            if raw {
                args.push("--raw");
            }

            h.request(&args, NORMAL)
                .await
                .context("swipe not confirmed")?;
            &None
        }
        Action::Type { text, .. } => {
            let text = text.as_deref().context("missing input text")?;
            ensure!(
                !text.is_empty()
                    && text.len() <= 1024
                    && text.bytes().all(|b| (32..=126).contains(&b)),
                "expected printable ASCII"
            );
            h.type_text(text).await.context("typing not confirmed")?;
            &None
        }
        _ => bail!("invalid input operation"),
    };
    let changed = if let Some(before) = before.as_ref().filter(|_| verify_change) {
        Some(
            agent::verify(&mut h, before)
                .await
                .context("tap sent, AX verification failed. Inspect before retrying")?,
        )
    } else {
        None
    };
    if let Some(identifier) = expected {
        h.wait_for(identifier)
            .await
            .context("tap sent, verification failed. Inspect before retrying")?;
    }
    if (recording.is_some() || observe)
        && let Some(before) = before
    {
        let after = match changed {
            Some(v) => v,
            None => agent::tree(&mut h)
                .await
                .context("input sent, observation failed. Do not retry")?,
        };
        if let Some(recording) = recording {
            recording
                .append(&before, &after)
                .context("tap sent, could not save recording. Do not retry")?;
        }
        if observe {
            let mut output = semantic::compact(&entry.lease, &after);
            output["changed"] = json!(before != after);
            output["graphSaved"] = json!(
                semantic::record(reg, entry, &before, op.label().unwrap_or("input"), &after)
                    .await
                    .is_ok()
            );
            return Ok(Some(output.to_string()));
        }
    }
    Ok(None)
}

#[cfg(feature = "dashboard")]
pub struct LiveSource {
    pub port: u16,
    pub id: String,
    entry: Entry,
}

#[cfg(feature = "dashboard")]
impl LiveSource {
    pub fn matches(&self, entries: &[Entry], owner: &Owner) -> bool {
        entries.iter().any(|e| {
            e.key == self.entry.key
                && e.lease == self.entry.lease
                && e.name == self.entry.name
                && e.udid == self.entry.udid
                && e.allowed(owner)
        })
    }
    pub async fn current(&self, reg: &Registry, owner: &Owner) -> bool {
        self.entry.reload(reg).await.is_ok_and(|e| {
            e.name == self.entry.name
                && e.lease == self.entry.lease
                && e.udid == self.entry.udid
                && e.allowed(owner)
        })
    }
}

#[cfg(feature = "dashboard")]
pub async fn live_source(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    screens: &Screens,
) -> Result<LiveSource> {
    let _startup = screens.startup.acquire().await?;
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

#[cfg(feature = "dashboard")]
pub async fn web_action(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    lease: &str,
    op: Action,
    screens: &Screens,
) -> Result<Vec<u8>> {
    let (mut e, _lock) = reg.find(name).await?;
    ensure!(
        e.name == name && e.lease == lease && e.allowed(owner),
        "stale or inaccessible lease"
    );
    if matches!(op, Action::Release { .. } | Action::Install { .. }) {
        ensure!(&e.owner == owner, "only the lane owner may manage devices");
        if let Action::Install { app } = op {
            install(e.ready_id().await?, &app).await?;
            e.renew(reg).await?;
        } else {
            e.delete(reg).await?;
        }
        return Ok(b"{}".to_vec());
    }
    let id = reg
        .stage(name, "verify-device", async {
            let devices = screens.devices().await?;
            ensure!(
                e.verify_in(&devices)?.as_deref() == Some("Booted"),
                "simulator unavailable. Resume with up"
            );
            e.udid.as_deref().context("missing device")
        })
        .await?;
    let result = input(reg, &e, id, &op).await?;
    if matches!(
        op,
        Action::Tap { .. } | Action::Swipe { .. } | Action::Type { .. }
    ) {
        e.renew(reg).await?;
    }
    Ok(result.unwrap_or_else(|| "{}".into()).into_bytes())
}

pub(super) async fn operate(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    op: Action,
    on_error: Option<&std::path::Path>,
    abort: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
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
    let operation = op.label().unwrap_or("device");
    let result = device(reg, &mut e, owner, op, abort).await;
    if let (Some(path), Err(error)) = (on_error, &result)
        && let Err(err) = agent::diagnostics(reg, &e, path, operation, error).await
    {
        eprintln!("warning: could not save all diagnostics: {err:#}");
    }
    result
}

async fn device(
    reg: &Registry,
    e: &mut Entry,
    owner: &Owner,
    op: Action,
    abort: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    if matches!(op, Action::Graph) {
        println!("{}", semantic::graph(reg, e).await?);
        return Ok(());
    }
    let name = e.name.as_str();
    let id = reg.stage(name, "verify-device", e.ready_id()).await?;
    match &op {
        Action::Renew { .. } => {}
        Action::Resume => {
            let mut helper = warm::connect(reg, e, id).await?;
            let current = semantic::compact(&e.lease, &agent::tree(&mut helper).await?);
            e.renew(reg).await?;
            println!(
                "{}",
                json!({"lane":e.view(owner),"observation":current,"graph":semantic::graph(reg,e).await?})
            );
            return Ok(());
        }

        Action::Diff {
            before, tolerance, ..
        } => println!(
            "{}",
            super::visual::compare(before, &screens::capture(reg, id).await?, *tolerance)?
        ),
        Action::Replay { file } => {
            let steps = agent::steps(file)?;
            for (i, step) in steps.iter().enumerate() {
                ensure!(!*abort.borrow(), "replay interrupted");
                ensure!(!e.expired(), "lease expired during replay");
                input(reg, e, e.udid.as_deref().context("missing device")?, step)
                    .await
                    .with_context(|| {
                        format!("replay stopped at step {}. Inspect before retrying", i + 1)
                    })?;
                e.renew(reg).await?;
            }
            println!("{}", json!({"completed":steps.len()}));
        }
        Action::Install { app } => {
            install(id, app).await?;
        }
        Action::Launch {
            bundle,
            args,
            repair_input,
            no_repair_input,
        } => {
            if !no_repair_input {
                crate::driver::prepare_input(id, e.app.is_none() || *repair_input).await?;
            }
            let mut command = vec!["launch", id, bundle];
            command.extend(args.iter().map(String::as_str));
            println!("{}", sim(&command).await?);
            e.app = Some(bundle.clone());
            e.touch(reg).await?;
            return Ok(());
        }
        Action::Terminate { bundle } => {
            sim(&["terminate", id, bundle]).await?;
            if e.app.as_ref() == Some(bundle) {
                e.app = None;
                e.touch(reg).await?;
                return Ok(());
            }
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
        | Action::Type { .. }
        | Action::Swipe { .. }
        | Action::Observe { .. }
        | Action::Inspect { .. }
        | Action::Wait { .. } => {
            if let Some(raw) = input(reg, e, id, &op).await? {
                println!("{raw}");
            }
        }
        _ => bail!("invalid lane command"),
    }
    e.renew(reg).await?;
    if matches!(op, Action::Renew { .. }) {
        println!("{}", e.view(owner));
    }
    Ok(())
}

#[cfg(feature = "dashboard")]
impl Registry {
    pub async fn check_lane(&self, owner: &Owner, name: &str, lease: &str) -> Result<()> {
        let (entry, _guard) = self.find(name).await?;
        ensure!(
            entry.lease == lease && entry.allowed(owner),
            "inactive lease"
        );
        Ok(())
    }
    pub async fn create_lane(&self, owner: &Owner, name: &str) -> Result<()> {
        use super::{
            cli::Spec,
            lifecycle::{Request, acquire},
        };
        ensure!(crate::names::valid_name(name), "invalid lane name");
        acquire(
            self,
            Request {
                owner,
                name,
                spec: &Spec::default(),
                ttl: None,
                share: None,
                warm: None,
                create_only: true,
            },
        )
        .await?;
        Ok(())
    }
}
