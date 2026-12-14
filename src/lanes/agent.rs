//! AX observations are ephemeral. Recordings and diagnostics require explicit paths.
use super::{Action, Entry, Owner, Registry, screens, warm};
use crate::driver::{Helper, NORMAL};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};
use tokio::time::{Instant, sleep, timeout};

pub(super) async fn tree(h: &mut Helper) -> Result<Value> {
    let v = h.snapshot(NORMAL).await?;
    ensure!(
        v["errors"].as_array().is_none_or(Vec::is_empty),
        "incomplete AX observation"
    );
    ensure!(v["elements"].is_array(), "missing AX elements");
    Ok(v)
}

// Compare multisets, since identifiers may be missing or duplicated.
fn delta(before: &Value, after: &Value) -> Result<Value> {
    let mut counts = BTreeMap::new();
    for (v, sign) in [(before, -1), (after, 1)] {
        for el in v["elements"]
            .as_array()
            .context("expected an observe snapshot")?
        {
            *counts.entry(el.to_string()).or_insert(0i64) += sign;
        }
    }
    let (mut added, mut removed) = (vec![], vec![]);
    for (key, n) in counts {
        if n == 0 {
            continue;
        }
        let target = if n > 0 { &mut added } else { &mut removed };
        target.extend(std::iter::repeat_n(
            serde_json::from_str::<Value>(&key)?,
            n.unsigned_abs() as usize,
        ));
    }
    let mut out = json!({"added":added,"removed":removed});
    if before["screen"] != after["screen"] {
        out["screen"] = after["screen"].clone();
    }
    Ok(out)
}
pub(super) async fn observe(h: &mut Helper, since: Option<&Path>) -> Result<String> {
    let current = tree(h).await?;
    Ok(match since {
        Some(path) => delta(&serde_json::from_slice(&fs::read(path)?)?, &current)?,
        None => current,
    }
    .to_string())
}

const POLL: Duration = Duration::from_millis(120);
const LIMIT: Duration = Duration::from_secs(10);

pub(super) async fn verify(h: &mut Helper, before: &Value) -> Result<Value> {
    timeout(LIMIT, async {
        let mut changes = None;
        loop {
            let current = tree(h).await?;
            if &current != before {
                return Ok(current);
            }
            changes.get_or_insert_with(|| h.changes()).pause(POLL).await;
        }
    })
    .await
    .context("AX change timed out")?
}

async fn owned(reg: &Registry, owner: &Owner, name: &str, lease: &str) -> Result<(Entry, File)> {
    loop {
        match reg.find(name).await {
            Err(e)
                if matches!(
                    e.downcast_ref::<std::fs::TryLockError>(),
                    Some(std::fs::TryLockError::WouldBlock)
                ) =>
            {
                sleep(POLL).await
            }
            result => {
                let (entry, lock) = result?;
                ensure!(
                    entry.owner == *owner && entry.allowed(owner) && entry.lease == lease,
                    "inactive or replaced lease"
                );
                return Ok((entry, lock));
            }
        }
    }
}
pub(super) async fn keep_alive(reg: &Registry, owner: &Owner, name: &str) -> Result<()> {
    let lease = reg.named(name).await?.lease;
    loop {
        let ttl = {
            let (mut entry, _lock) = owned(reg, owner, name, &lease).await?;
            ensure!(
                entry.ttl >= 2,
                "watch requires a TTL of at least two seconds"
            );
            entry.renew(reg).await?;
            entry.ttl
        };
        sleep(Duration::from_millis(ttl.min(120) * 250)).await;
    }
}

pub(super) struct WaitTarget<'a> {
    pub id: &'a str,
    pub gone: bool,
    pub enabled: bool,
    pub actionable: bool,
}
impl WaitTarget<'_> {
    fn matches(&self, current: &Value) -> bool {
        if self.actionable {
            return crate::driver::element_center(current, self.id).is_ok();
        }
        let found = current["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|el| el["id"] == self.id && (!self.enabled || el["enabled"] == true));
        found != self.gone
    }
}
pub(super) async fn wait_tree(
    reg: &Registry,
    owner: &Owner,
    name: &str,
    stable: bool,
    target: Option<WaitTarget<'_>>,
    timeout_ms: Option<u64>,
    on_error: Option<&Path>,
) -> Result<(String, Value)> {
    let lease = reg.named(name).await?.lease;
    let limit = timeout_ms.map(Duration::from_millis).unwrap_or(LIMIT);
    let result = timeout(limit, async {
        let mut previous = None;
        let mut changes = None;
        let mut since = Instant::now();
        loop {
            // Let another process supply the change between observations.
            let signal = {
                let _turn = reg.actors.enter(name).await?;
                let (mut e, _lock) = owned(reg, owner, name, &lease).await?;
                let id = e.ready_id().await?;
                let mut h = warm::connect(reg, &e, id).await?;
                let current = tree(&mut h).await?;
                if let Some(target) = &target {
                    if target.matches(&current) {
                        e.renew(reg).await?;
                        return Ok((lease.clone(), current));
                    }
                } else if previous.as_ref() != Some(&current) {
                    if previous.is_some() && !stable {
                        e.renew(reg).await?;
                        return Ok((lease.clone(), current));
                    }
                    previous = Some(current);
                    since = Instant::now();
                } else if stable && since.elapsed() >= Duration::from_millis(400) {
                    e.renew(reg).await?;
                    return Ok((lease.clone(), current));
                }
                changes.get_or_insert_with(|| h.changes())
            };
            signal.pause(POLL).await;
        }
    })
    .await
    .context("AX condition timed out")
    .and_then(|r| r);
    if let (Some(path), Err(error)) = (on_error, &result)
        && let Ok((entry, _lock)) = reg.find(name).await
        && entry.owner == *owner
        && entry.allowed(owner)
        && entry.lease == lease
        && let Err(err) = diagnostics(reg, &entry, path, "wait", error).await
    {
        eprintln!("warning: could not save all diagnostics: {err:#}");
    }
    result
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "kebab-case", deny_unknown_fields)]
enum Target {
    Tap { x: f64, y: f64 },
    TapId { identifier: String },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    target: Target,
    wait: bool,
    wait_for: Option<String>,
    #[serde(default)]
    changes: Option<Value>,
}

pub(super) struct Recording(File, Step);
impl Recording {
    pub(super) fn open(op: &Action) -> Result<Option<Self>> {
        let (path, step) = match op {
            Action::Tap {
                x,
                y,
                wait,
                wait_for,
                record: Some(path),
                ..
            } => (
                path,
                Step {
                    target: {
                        let [x, y] = x.point(*y)?.context(
                            "record coordinates or tap-id instead of a temporary reference",
                        )?;
                        Target::Tap { x, y }
                    },
                    wait: *wait,
                    wait_for: wait_for.clone(),
                    changes: None,
                },
            ),
            Action::TapId {
                identifier,
                wait,
                wait_for,
                record: Some(path),
                ..
            } => (
                path,
                Step {
                    target: Target::TapId {
                        identifier: identifier.clone(),
                    },
                    wait: *wait,
                    wait_for: wait_for.clone(),
                    changes: None,
                },
            ),
            _ => return Ok(None),
        };
        let file = File::options()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        ensure!(file.metadata()?.is_file(), "expected a recording file");
        Ok(Some(Self(file, step)))
    }
    pub(super) fn append(mut self, before: &Value, after: &Value) -> Result<()> {
        // Keep identifiers for review, omitting AX labels, values and typed text.
        let diff = delta(before, after)?;
        let ids = |key: &str| {
            diff[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].as_str())
                .collect::<Vec<_>>()
        };
        self.1.changes = Some(json!({"added":ids("added"),"removed":ids("removed")}));
        let mut line = serde_json::to_vec(&self.1)?;
        line.push(b'\n');
        self.0.write_all(&line)?;
        Ok(())
    }
}

pub(super) fn steps(path: &Path) -> Result<Vec<Action>> {
    let text = fs::read_to_string(path)?;
    ensure!(
        (1..=1000).contains(&text.lines().count()),
        "expected 1 to 1000 taps"
    );
    text.lines()
        .map(|line| {
            let Step {
                target,
                wait,
                wait_for,
                ..
            } = serde_json::from_str(line)?;
            ensure!(
                !(wait && wait_for.is_some()) && wait_for.as_deref() != Some(""),
                "invalid wait"
            );
            Ok(match target {
                Target::Tap { x, y } => {
                    ensure!(
                        (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y),
                        "invalid tap"
                    );
                    Action::Tap {
                        x: x.into(),
                        y: Some(y),
                        raw: false,
                        wait,
                        wait_for,
                        record: None,
                        changes: false,
                        observe: false,
                    }
                }
                Target::TapId { identifier } => {
                    ensure!(!identifier.is_empty(), "missing identifier");
                    Action::TapId {
                        identifier,
                        wait,
                        wait_for,
                        record: None,
                        changes: false,
                        observe: false,
                    }
                }
            })
        })
        .collect()
}

pub(super) async fn diagnostics(
    reg: &Registry,
    e: &Entry,
    path: &Path,
    operation: &str,
    err: &anyhow::Error,
) -> Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)?;
    let log = json!({"lane":e.name,"operation":operation,"error":format!("{err:#}"),"app":e.app});
    fs::write(path.join("failure.json"), log.to_string())?;
    let id = e.ready_id().await?;
    fs::write(path.join("screen.png"), screens::capture(reg, id).await?)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_duplicate_and_anonymous_elements() {
        let a = json!({"elements":[{}, {}, {"id":"a"}]});
        let b = json!({"elements":[{"id":"b"},{}]});
        let d = delta(&a, &b).unwrap();
        assert_eq!(d["removed"].as_array().unwrap().len(), 2);
        assert_eq!(d["added"], json!([{"id":"b"}]));
    }
}
