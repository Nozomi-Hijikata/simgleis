//! Native transport selection is explicit. Never resend a failed operation.
mod ffi;
mod ipc;
use anyhow::{Result, ensure};
pub use ffi::check as check_ffi;
pub use ipc::PROGRAM;
use serde_json::Value;
use std::{fs::File, sync::Arc, time::Duration};
const START: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ffi,
    Ipc,
}
fn validate_touch(from: [f64; 2], to: Option<[f64; 2]>, hold_ms: u64) -> Result<()> {
    ensure!(
        from.iter()
            .chain(to.iter().flatten())
            .all(|v| (0.0..=1.0).contains(v)),
        "invalid touch"
    );
    ensure!((8..=100).contains(&hold_ms), "invalid tap duration");
    Ok(())
}
fn validate_text(text: &str) -> Result<()> {
    ensure!(
        (1..=1024).contains(&text.len()) && text.bytes().all(|b| (32..=126).contains(&b)),
        "expected printable ASCII"
    );
    Ok(())
}

enum Client {
    Ffi(ffi::Client),
    Ipc(Box<ipc::Client>),
}
pub struct Device {
    client: Client,
    frames: driver::video::Feed,
}
impl Device {
    pub async fn start(id: &str, mode: Mode, lease: Option<Arc<File>>) -> Result<Self> {
        let client = match mode {
            Mode::Ffi => Client::Ffi(ffi::Client::open(id, lease).await?),
            Mode::Ipc => Client::Ipc(Box::new(ipc::Client::start(id).await?)),
        };
        Ok(Self {
            client,
            frames: Default::default(),
        })
    }
    pub fn available(&self) -> bool {
        match &self.client {
            Client::Ipc(c) => c.available(),
            Client::Ffi(_) => true,
        }
    }
    pub async fn snapshot(&self, limit: Duration) -> Result<Value> {
        match &self.client {
            Client::Ipc(c) => c.snapshot(limit).await,
            Client::Ffi(c) => c.snapshot(limit).await,
        }
    }
    pub async fn touch(&self, from: [f64; 2], to: Option<[f64; 2]>, hold: u64) -> Result<()> {
        match &self.client {
            Client::Ipc(c) => c.touch(from, to, hold).await,
            Client::Ffi(c) => c.touch(from, to, hold).await,
        }
    }
    pub async fn type_text(&self, text: &str) -> Result<()> {
        match &self.client {
            Client::Ipc(c) => c.type_text(text).await,
            Client::Ffi(c) => c.type_text(text).await,
        }
    }
    pub fn changes(&self) -> driver::video::Changes {
        driver::video::Changes::new(self.frames.active())
    }
    pub fn subscribe(&self, id: &str) -> tokio::sync::watch::Receiver<driver::video::Frame> {
        if let Client::Ffi(client) = &self.client {
            return client.subscribe(&self.frames);
        }
        let id = id.to_owned();
        self.frames.subscribe(move |tx| async move {
            let mut stream = ipc::Video::start(&id).await?;
            let mut publisher = driver::video::Publisher::default();
            loop {
                publisher.push(&tx, bytes::Bytes::from(stream.next_frame().await?));
            }
        })
    }
}
