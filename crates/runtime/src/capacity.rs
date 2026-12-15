//! Cross-process admission. Hold the registry lock only while counting/reserving.
use crate::lanes::Registry;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::{
    env,
    fs::{self, File},
};
use uuid::Uuid;

pub use protocol::Capacity;
#[derive(Clone, Copy, Serialize, serde::Deserialize)]
pub struct Limits {
    maximum: usize,
    per_lane_mb: usize,
    reserve_mb: usize,
}
impl Limits {
    pub fn current() -> Result<Self> {
        Ok(Self {
            maximum: setting("SIMGLEIS_MAX_LANES", 4)?,
            per_lane_mb: setting("SIMGLEIS_LANE_MB", 1536)?,
            reserve_mb: setting("SIMGLEIS_RESERVE_MB", 1024)?,
        })
    }
}

fn setting(key: &str, default: usize) -> Result<usize> {
    match env::var(key) {
        Ok(v) => v.parse().with_context(|| format!("invalid {key}")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(e) => Err(e.into()),
    }
}

#[cfg(target_os = "macos")]
fn available() -> Result<usize> {
    let output = std::process::Command::new("/usr/bin/vm_stat").output()?;
    ensure!(output.status.success(), "vm_stat failed");
    parse_vm(&String::from_utf8(output.stdout)?)
}

#[cfg(any(test, target_os = "macos"))]
fn parse_vm(text: &str) -> Result<usize> {
    let page_size: usize = text
        .split_once("page size of ")
        .context("missing page size")?
        .1
        .split_whitespace()
        .next()
        .context("page size")?
        .parse()?;
    let pages = |key: &str| -> Result<usize> {
        Ok(text
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .context("missing vm_stat counter")?
            .trim()
            .trim_end_matches('.')
            .parse()?)
    };
    Ok(
        (pages("Pages free:")? + pages("Pages inactive:")? + pages("Pages speculative:")?)
            * page_size
            / (1024 * 1024),
    )
}

#[cfg(not(target_os = "macos"))]
fn available() -> Result<usize> {
    let text = fs::read_to_string("/proc/meminfo")?;
    Ok(text
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .context("missing MemAvailable")?
        .split_whitespace()
        .next()
        .context("available memory")?
        .parse::<usize>()?
        / 1024)
}

// Host admission is shared even when clients use different SIMGLEIS_HOME
// directories. Inventory can deny admission, but never authorizes deletion.
pub(crate) struct Host {
    _guard: File,
    dir: std::path::PathBuf,
    pub catalog: serde_json::Value,
    live: HashSet<String>,
    duplicate: usize,
    batch: usize,
}

impl Host {
    pub async fn scan() -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let home = env::var_os("HOME").context("missing HOME")?;
        #[cfg(feature = "test-driver")]
        let home = if env::var_os("SIMGLEIS_TEST_DEVICE").is_some() {
            env::var_os("TEST_ROOT").context("missing test sandbox")?
        } else {
            home
        };
        let dir = std::path::PathBuf::from(home).join(".simgleis/admission-v1");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let guard = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("admission.lock"))?;
        let guard = tokio::task::spawn_blocking(move || {
            guard.lock()?;
            Ok::<_, std::io::Error>(guard)
        })
        .await??;
        let mut live = HashSet::new();
        let mut reservations = HashMap::<String, usize>::new();
        // Snapshot reservations before the inventory. A pending create can
        // finish during simctl list, so deduplicate by device key / batch run.
        for item in fs::read_dir(&dir)? {
            let path = item?.path();
            let Some(ext @ ("batch" | "live")) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            let file = File::options().read(true).write(true).open(&path)?;
            match file.try_lock() {
                Ok(()) => fs::remove_file(path)?,
                Err(std::fs::TryLockError::WouldBlock) => {
                    let name = path.file_stem().unwrap().to_string_lossy();
                    if ext == "live" {
                        live.insert(name.into_owned());
                    } else if let Some((run, _)) = name.split_once('.') {
                        *reservations.entry(run.to_owned()).or_default() += 1;
                    }
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        let catalog: serde_json::Value =
            serde_json::from_str(&simulator::simctl(&["list", "--json"]).await?)?;
        let mut seen = HashSet::new();
        let mut duplicate = 0;
        let mut batches = HashMap::<String, usize>::new();
        for group in catalog["devices"]
            .as_object()
            .context("missing devices")?
            .values()
        {
            for device in group.as_array().context("invalid devices")? {
                let Some(name) = device["name"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("simgleis-"))
                else {
                    continue;
                };
                if let Some(key) = name
                    .strip_prefix("live-")
                    .filter(|s| Uuid::parse_str(s).is_ok())
                {
                    duplicate += usize::from(!seen.insert(key));
                    live.insert(key.into());
                } else if let Some(run) = name.get(..36).filter(|s| Uuid::parse_str(s).is_ok())
                    && name.as_bytes().get(36) == Some(&b'-')
                    && name
                        .get(37..)
                        .and_then(|s| s.get(s.len().checked_sub(36)?..))
                        .is_some_and(|s| Uuid::parse_str(s).is_ok())
                {
                    *batches.entry(run.into()).or_default() += 1;
                }
            }
        }
        for (run, count) in batches {
            let n = reservations.entry(run).or_default();
            *n = (*n).max(count);
        }
        Ok(Self {
            _guard: guard,
            dir,
            catalog,
            live,
            duplicate,
            batch: reservations.values().sum(),
        })
    }

    pub fn capacity(&self, reg: &Registry, entries: &[crate::lanes::Entry]) -> Result<Capacity> {
        let mut managed = self.live.clone();
        managed.extend(entries.iter().map(|e| e.key.clone()));
        let host_managed = managed.len() + self.duplicate;
        let Limits {
            maximum,
            per_lane_mb,
            reserve_mb,
        } = match reg.limits {
            Some(limits) => limits,
            None => Limits::current()?,
        };
        ensure!(
            maximum > 0 && per_lane_mb > 0,
            "maximum and lane memory must be positive"
        );
        let available_mb = available()?;
        let free = maximum
            .saturating_sub(host_managed + self.batch)
            .min(available_mb.saturating_sub(reserve_mb) / per_lane_mb);
        Ok(Capacity {
            maximum,
            managed: entries.len(),
            host_managed,
            batch: self.batch,
            available_mb,
            per_lane_mb,
            reserve_mb,
            free,
        })
    }
    fn reserve(&self, name: String) -> Result<File> {
        let file = File::create_new(self.dir.join(name))?;
        file.try_lock()?;
        Ok(file)
    }
    pub fn creating(&self, key: &str) -> Result<File> {
        self.reserve(format!("{key}.live"))
    }
}

pub struct Batch(Vec<File>);
impl Batch {
    pub async fn reserve(requested: usize, run: &Uuid) -> Result<Self> {
        let reg = Registry::open().await?;
        reg.collect_due().await?;
        let host = Host::scan().await?;
        let _guard = reg.guard().await?;
        let cap = host.capacity(&reg, &reg.entries().await?)?;
        cap.require()?;
        let mut slots = Self(Vec::new());
        for index in 0..requested.min(cap.free) {
            slots.0.push(host.reserve(format!("{run}.{index}.batch"))?);
        }
        Ok(slots)
    }
    pub fn slots(&self) -> usize {
        self.0.len()
    }
}
// Keep reservation files until the next locked scan. Closing a descriptor
// releases the slot even after SIGKILL, without racing a concurrent scan.

#[cfg(test)]
mod tests {
    #[test]
    fn memory_pages() {
        assert_eq!(super::parse_vm("Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 64.\nPages inactive: 128.\nPages speculative: 0.").unwrap(),3);
    }
}
