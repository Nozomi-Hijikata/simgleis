//! Choose a backend before dispatch. An uncertain input never crosses backends.
use super::{
    DeviceDriver, Helper, ax,
    video::{Changes, Video},
};
use anyhow::{Result, bail};
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Duration};

pub(crate) fn native() -> Result<bool> {
    match std::env::var("SIMGLEIS_DRIVER") {
        Ok(mode) if mode == "native" => Ok(true),
        Ok(mode) if mode == "serve-sim" => Ok(false),
        Err(std::env::VarError::NotPresent) => Ok(false),
        _ => bail!("SIMGLEIS_DRIVER must be native or serve-sim"),
    }
}

pub(crate) struct Native {
    pub client: simgleis_native::Client,
    pub frames: Video,
}
impl Native {
    pub async fn start(id: &str) -> Result<Self> {
        Ok(Self {
            client: simgleis_native::Client::start(id).await?,
            frames: Video::default(),
        })
    }
}

pub(crate) enum Session {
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
    pub fn video(self) -> Result<(Video, Option<u16>)> {
        match self {
            Self::Serve(h) if h.video => Ok((h.frames, Some(h.port))),
            Self::Serve(_) => bail!("no stream advertised"),
            Self::Native(h) => Ok((h.frames.clone(), None)),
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
                ax::normalize(roots)
            }
        }
    }
    async fn tap_point(&mut self, p: [f64; 2], raw: bool) -> Result<()> {
        match self {
            Self::Serve(h) => h.tap_point(p, raw).await,
            Self::Native(h) => h.client.touch(p, None, super::input::hold_ms()).await,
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
            Self::Native(h) => Changes::new(h.frames.active()),
        }
    }
}
