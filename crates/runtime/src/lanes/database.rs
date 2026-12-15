use super::{Entry, Registry, lock};
use anyhow::{Context, Result, ensure};
use protocol::valid_name;
use std::{
    env,
    fs::File,
    path::{Path, PathBuf},
};
use uuid::Uuid;

impl Registry {
    pub(super) async fn connect(root: PathBuf) -> Result<Self> {
        let store = store::Database::connect(root.clone()).await?;
        Ok(Self {
            root,
            store,
            limits: None,
            shutdown: None,
            feeds: Default::default(),
            graph_ready: Default::default(),
            local: Default::default(),
            native: Default::default(),
            actors: Default::default(),
            recording: env::var_os("SIMGLEIS_STATS").is_none_or(|v| v != "0"),
        })
    }
    pub fn changes(&self) -> tokio::sync::broadcast::Receiver<Option<String>> {
        self.store.changes()
    }
    pub async fn guard(&self) -> Result<File> {
        self.store.guard().await
    }
    pub async fn entries(&self) -> Result<Vec<Entry>> {
        self.store.entries().await
    }
    pub(super) async fn get(&self, key: &str) -> Result<Option<Entry>> {
        self.store.get(key).await
    }
    pub(super) async fn named(&self, name: &str) -> Result<Entry> {
        self.store.named(name).await
    }
}

impl store::Record for Entry {
    fn key(&self) -> &str {
        &self.key
    }
    fn lease(&self) -> &str {
        &self.lease
    }
    fn lock_file(&self, root: &Path) -> Result<File> {
        lock(&root.join(format!("{}.lock", self.key)))
    }
    fn validate(&self) -> Result<()> {
        ensure!(valid_name(&self.name), "invalid lane name");
        Uuid::parse_str(&self.key)?;
        Uuid::parse_str(&self.lease)?;
        if let Some(id) = &self.udid {
            Uuid::parse_str(id)?;
        }
        Ok(())
    }
}
impl Entry {
    pub(super) async fn save(&self, reg: &Registry) -> Result<()> {
        reg.store.save(self).await
    }
    pub(super) async fn reload(&self, reg: &Registry) -> Result<Self> {
        reg.get(&self.key).await?.context("lane no longer exists")
    }
    pub(super) async fn remove(&self, reg: &Registry) -> Result<()> {
        reg.store.remove(self).await
    }
}
