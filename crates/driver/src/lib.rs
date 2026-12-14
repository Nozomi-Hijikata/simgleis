//! Shared single-device operations and accessibility coordinates.
mod device;
pub use device::DeviceDriver;
mod ax;
pub mod video;
use anyhow::{Context, Result, ensure};
pub use ax::{normalize, normalize_ref};
use serde_json::Value;
pub const NORMAL: std::time::Duration = std::time::Duration::from_secs(30);
pub fn element_center(snap: &Value, identifier: &str) -> Result<[f64; 2]> {
    let mut matches = snap["elements"]
        .as_array()
        .context("missing AX elements")?
        .iter()
        .filter(|e| e["id"] == identifier);
    let element = matches
        .next()
        .context("no matching accessibility element")?;
    ensure!(
        matches.next().is_none(),
        "ambiguous accessibility identifier"
    );
    center(snap, element)
}

pub fn center(snap: &Value, element: &Value) -> Result<[f64; 2]> {
    ensure!(element["enabled"] == true, "element is disabled");
    let center = |axis: &str, extent: &str| -> Result<f64> {
        let origin = element["frame"][axis]
            .as_f64()
            .context("missing element position")?;
        let size = element["frame"][extent]
            .as_f64()
            .context("missing element size")?;
        let screen = snap["screen"][extent]
            .as_f64()
            .context("missing screen dimensions")?;
        ensure!(size > 0.0 && screen > 0.0, "invalid dimensions");
        let value = (origin + size / 2.0) / screen;
        ensure!((0.0..=1.0).contains(&value), "element center is off screen");
        Ok(value)
    };
    Ok([center("x", "width")?, center("y", "height")?])
}

#[cfg(test)]
mod tests;

pub fn hold_ms() -> u64 {
    std::env::var("SIMGLEIS_TAP_MS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|ms| (8..=100).contains(ms))
        .unwrap_or(40)
}
