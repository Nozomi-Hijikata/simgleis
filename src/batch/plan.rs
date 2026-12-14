use crate::names::valid_name;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plan {
    version: u32,
    sync_timeout_ms: Option<u64>,
    #[serde(skip)]
    pub(super) sync: super::sync::Sync,
    pub device_type: String,
    pub runtime: String,
    pub app: PathBuf,
    pub bundle_id: String,
    pub lanes: Vec<Lane>,
    pub slim_profile: Option<PathBuf>,
    #[serde(default)]
    pub requires: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    #[serde(default)]
    pub launch_args: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Signal(String),
    Await(String),
    Barrier(String),
    WaitFor(String),
    Tap([f64; 2]),
    Screenshot(String),
}

impl Lane {
    pub fn input(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s, Step::WaitFor(_) | Step::Tap(_)))
    }
    pub fn synchronized(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s, Step::Signal(_) | Step::Await(_) | Step::Barrier(_)))
    }
}

impl Plan {
    pub fn load(path: &Path) -> Result<Self> {
        let plan: Self = serde_json::from_slice(
            &fs::read(path).with_context(|| format!("reading {}", path.display()))?,
        )?;
        plan.validate(path.parent().unwrap_or(Path::new(".")))
    }
    fn validate(self, base: &Path) -> Result<Self> {
        let mut p = self;
        ensure!(p.version == 1, "expected version 1");
        ensure!(!p.lanes.is_empty(), "empty plan");
        for value in [&p.device_type, &p.runtime, &p.bundle_id] {
            ensure!(
                value.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
                "invalid identifier {value:?}"
            );
        }
        let mut names = HashSet::new();
        for lane in &p.lanes {
            ensure!(
                valid_name(&lane.name) && names.insert(&lane.name),
                "invalid or duplicate lane {:?}",
                lane.name
            );
            ensure!(!lane.steps.is_empty(), "{} has no steps", lane.name);
            ensure!(
                lane.launch_args.iter().all(|a| !a.contains('\0')),
                "invalid launch argument"
            );
            let mut shots = HashSet::new();
            for step in &lane.steps {
                match step {
                    Step::Signal(_) | Step::Await(_) | Step::Barrier(_) => {}
                    Step::Screenshot(s) => ensure!(
                        valid_name(s) && shots.insert(s),
                        "invalid or duplicate screenshot {s:?}"
                    ),
                    Step::Tap(xy) => ensure!(
                        xy.iter().all(|v| (0.0..=1.0).contains(v)),
                        "tap coordinates must be in [0,1]"
                    ),
                    Step::WaitFor(s) => {
                        ensure!(!s.trim().is_empty(), "missing accessibility identifier")
                    }
                }
            }
        }
        ensure!(
            p.app.extension().is_some_and(|s| s == "app"),
            "expected an .app directory"
        );
        p.app = base.join(&p.app);
        if let Some(profile) = &mut p.slim_profile {
            ensure!(!profile.as_os_str().is_empty(), "empty slimProfile");
            *profile = base.join(&profile);
        }
        ensure!(
            p.requires.is_empty() || p.slim_profile.is_some(),
            "requires needs slimProfile"
        );
        ensure!(
            p.requires.iter().all(|s| valid_name(s)),
            "invalid service name"
        );
        p.sync = super::sync::Sync::build(&p.lanes, p.sync_timeout_ms.unwrap_or(30000))?;
        Ok(p)
    }
}

#[cfg(test)]
mod tests;
