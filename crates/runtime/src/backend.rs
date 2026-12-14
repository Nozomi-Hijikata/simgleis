//! Choose a backend before dispatch. An uncertain input never crosses backends.
use anyhow::{Result, bail};
use driver::{DeviceDriver, video::Changes};
pub use native::Device as Native;
use serde_json::Value;
use serve_sim::Helper;
use std::{path::Path, sync::Arc, time::Duration};

pub fn native() -> Result<bool> {
    match std::env::var("SIMGLEIS_DRIVER") {
        Ok(mode) if mode == "native" => Ok(true),
        Ok(mode) if mode == "serve-sim" => Ok(false),
        Err(std::env::VarError::NotPresent) => Ok(false),
        _ => bail!("SIMGLEIS_DRIVER must be native or serve-sim"),
    }
}

pub async fn prepare_input(id: &str, allow_restart: bool) -> Result<bool> {
    if native()? {
        serve_sim::prepare_input(id, false).await.map_err(|err| {
            if err.to_string().starts_with("input repair required") {
                anyhow::anyhow!("input repair required. Repair with the default driver first")
            } else {
                err
            }
        })
    } else {
        serve_sim::prepare_input(id, allow_restart).await
    }
}
pub enum Session {
    Serve(Box<Helper>),
    Native(Arc<Native>),
}
impl Session {
    pub async fn start(id: &str, dir: &Path) -> Result<Self> {
        if native()? {
            Ok(Self::Native(Arc::new(Native::start(id).await?)))
        } else {
            Ok(Self::Serve(Box::new(Helper::start(id, dir).await?)))
        }
    }
    pub async fn stop(self) {
        if let Self::Serve(h) = self {
            h.stop().await
        }
    }
    #[cfg(feature = "dashboard")]
    pub fn subscribe(self, id: &str) -> Result<tokio::sync::watch::Receiver<driver::video::Frame>> {
        match self {
            Self::Serve(h) if h.video => Ok(h.frames.subscribe(h.port, id)),
            Self::Serve(_) => bail!("no stream advertised"),
            Self::Native(h) => Ok(h.subscribe(id)),
        }
    }
}
impl DeviceDriver for Session {
    async fn snapshot(&mut self, limit: Duration) -> Result<Value> {
        match self {
            Self::Serve(h) => h.snapshot(limit).await,
            Self::Native(h) => {
                let Value::Array(roots) = h.client.snapshot(limit).await? else {
                    bail!("expected native AX roots")
                };
                driver::normalize(roots)
            }
        }
    }
    async fn tap_point(&mut self, p: [f64; 2], raw: bool) -> Result<()> {
        match self {
            Self::Serve(h) => h.tap_point(p, raw).await,
            Self::Native(h) => h.client.touch(p, None, driver::hold_ms()).await,
        }
    }
    async fn type_text(&self, text: &str) -> Result<()> {
        match self {
            Self::Serve(h) => h.type_text(text).await,
            Self::Native(h) => h.client.type_text(text).await,
        }
    }
    async fn swipe(&mut self, from: [f64; 2], to: [f64; 2], raw: bool) -> Result<()> {
        match self {
            Self::Serve(h) => h.swipe(from, to, raw).await,
            Self::Native(h) => h.client.touch(from, Some(to), 16).await,
        }
    }
    fn changes(&self) -> Changes {
        match self {
            Self::Serve(h) => h.changes(),
            // Never launch a video encoder just to check an AX condition.
            Self::Native(h) => h.changes(),
        }
    }
}
