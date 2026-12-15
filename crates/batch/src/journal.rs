use anyhow::{Context, Result, bail, ensure};
use protocol::valid_name;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use simulator::simctl;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};
use store::atomic::write;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    run: String,
    lane: String,
    pub device: String,
    pub udid: Option<String>,
    clean: bool,
}

impl Record {
    pub fn new(run: &str, lane: &str) -> Self {
        Self {
            run: run.into(),
            lane: lane.into(),
            device: format!("simgleis-{run}-{lane}-{}", Uuid::new_v4()),
            udid: None,
            clean: false,
        }
    }
    fn validate(&self, run: &str, lane: &str) -> Result<()> {
        ensure!(
            self.run == run && self.lane == lane && valid_name(lane),
            "invalid journal identity"
        );
        let suffix = self
            .device
            .strip_prefix(&format!("simgleis-{run}-{lane}-"))
            .context("invalid device name")?;
        Uuid::parse_str(suffix)?;
        if let Some(id) = &self.udid {
            Uuid::parse_str(id)?;
        }
        Ok(())
    }
    pub async fn cleanup(&mut self, path: &Path) -> Result<()> {
        if self.clean {
            return Ok(());
        }
        let Some(id) = &self.udid else {
            bail!("no recorded UDID for {}. Inspect manually", self.device)
        };
        let list: Value = serde_json::from_str(&simctl(&["list", "devices", "--json"]).await?)?;
        let mut found = false;
        for group in list["devices"]
            .as_object()
            .context("missing devices")?
            .values()
        {
            for device in group.as_array().context("invalid devices")? {
                let current = device["udid"].as_str().context("missing device UDID")?;
                if current.eq_ignore_ascii_case(id) {
                    ensure!(
                        !found && device["name"] == self.device,
                        "ownership mismatch for {id}"
                    );
                    found = true;
                }
            }
        }
        if found {
            // A device may already be shut down. Deletion is the final check.
            let _ = simctl(&["shutdown", id]).await;
            simctl(&["delete", id]).await?;
        }
        self.clean = true;
        write(path, self)
    }
}

pub struct Run {
    pub root: PathBuf,
    pub id: String,
    _lock: File,
}

impl Run {
    pub fn create(output: &Path) -> Result<Self> {
        fs::create_dir_all(output)?;
        let id = Uuid::new_v4().to_string();
        let root = output.join(&id);
        fs::create_dir(&root)?;
        let lock = File::create_new(root.join(".lock"))?;
        lock.try_lock()?;
        fs::create_dir(root.join(".devices"))?;
        Ok(Self {
            root,
            id,
            _lock: lock,
        })
    }
    pub fn journal(&self, name: &str) -> PathBuf {
        self.root.join(".devices").join(format!("{name}.json"))
    }
}

pub async fn recover(root: &Path) -> Result<bool> {
    let id = root
        .file_name()
        .and_then(|s| s.to_str())
        .context("expected run directory")?;
    Uuid::parse_str(id)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .open(root.join(".lock"))?;
    lock.try_lock().context("cannot lock run (still active?)")?;
    let mut records = Vec::new();
    for entry in fs::read_dir(root.join(".devices"))? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|s| s == "tmp") {
            continue;
        }
        ensure!(
            entry.file_type()?.is_file() && path.extension().is_some_and(|s| s == "json"),
            "unexpected journal entry"
        );
        let record: Record = serde_json::from_slice(&fs::read(&path)?)?;
        record.validate(
            id,
            path.file_stem()
                .and_then(|s| s.to_str())
                .context("invalid lane")?,
        )?;
        records.push((path, record));
    }
    let mut ok = true;
    for (path, mut record) in records {
        if let Err(e) = record.cleanup(&path).await {
            eprintln!("[{}] {e:#}", record.lane);
            ok = false;
        }
    }
    Ok(ok)
}
