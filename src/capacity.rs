//! Cross-process admission. Hold the registry lock only while counting/reserving.
use crate::lanes::Registry;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    env,
    fs::{self, File},
};

pub use protocol::Capacity;
#[derive(Clone, Copy, Serialize, serde::Deserialize)]
pub(crate) struct Limits {
    maximum: usize,
    per_lane_mb: usize,
    reserve_mb: usize,
}
impl Limits {
    pub(crate) fn current() -> Result<Self> {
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

pub async fn read(reg: &Registry) -> Result<Capacity> {
    with_count(reg, reg.entries().await?.len())
}

pub fn with_count(reg: &Registry, managed: usize) -> Result<Capacity> {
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
    let mut batch = 0;
    for file in fs::read_dir(&reg.root)? {
        let path = file?.path();
        if path.extension().is_some_and(|s| s == "batch") {
            let lock = File::options().read(true).write(true).open(&path)?;
            match lock.try_lock() {
                Ok(()) => fs::remove_file(path)?,
                Err(std::fs::TryLockError::WouldBlock) => batch += 1,
                Err(e) => return Err(e.into()),
            }
        }
    }
    let free = maximum
        .saturating_sub(managed + batch)
        .min(available_mb.saturating_sub(reserve_mb) / per_lane_mb);
    Ok(Capacity {
        maximum,
        managed,
        batch,
        available_mb,
        per_lane_mb,
        reserve_mb,
        free,
    })
}

pub struct Batch(Vec<File>);
impl Batch {
    pub async fn reserve(requested: usize) -> Result<Self> {
        let reg = Registry::open().await?;
        let _guard = reg.guard().await?;
        let cap = read(&reg).await?;
        cap.require()?;
        let mut slots = Self(Vec::new());
        for _ in 0..requested.min(cap.free) {
            let path = reg.root.join(format!("{}.batch", uuid::Uuid::new_v4()));
            let file = File::create_new(&path)?;
            file.try_lock()?;
            slots.0.push(file);
        }
        Ok(slots)
    }
    pub fn len(&self) -> usize {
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
