//! SQLite owns durable state. The catalog and lane file locks still coordinate
//! multi-step simulator operations across independent CLI processes.
use super::{Entry, Registry};
use crate::names::valid_name;
use anyhow::{Context, Result, ensure};
use std::env;
use std::fs;
use std::fs::File;
use std::path::PathBuf;
use uuid::Uuid;

use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::time::Duration;

impl Registry {
    pub(super) async fn connect(root: PathBuf) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(root.join("state.sqlite3"))
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            // data_version is connection-local. Keep this single connection stable.
            .max_lifetime(None)
            .idle_timeout(None)
            .connect_lazy_with(options);
        let reg = Self {
            root,
            db,
            limits: None,
            shutdown: None,
            events: tokio::sync::broadcast::channel(128).0,
            feeds: Default::default(),
            graph_ready: Default::default(),
            monitoring: Default::default(),
            native: Default::default(),
            local: Default::default(),
            actors: Default::default(),
            recording: env::var_os("SIMGLEIS_STATS").is_none_or(|v| v != "0"),
        };
        // The normal path needs no exclusive migration lock. Recheck under
        // the lock on first use or after an interrupted legacy import.
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&reg.db)
            .await?;
        ensure!(version <= 1, "registry requires a newer simgleis");
        if version == 0
            || fs::read_dir(&reg.root)?.any(|item| {
                item.map_or(true, |e| e.path().extension().is_some_and(|x| x == "json"))
            })
        {
            let _guard = reg.guard().await?;
            reg.migrate().await?;
        }
        Ok(reg)
    }

    // Same-process writes publish their key immediately. SQLite data_version
    // covers independent writers. One probe per pool, regardless of lane count.
    pub(crate) fn changes(&self) -> tokio::sync::broadcast::Receiver<Option<String>> {
        let rx = self.events.subscribe();
        self.monitoring.call_once(|| {
            let bus = self.events.downgrade();
            let db = self.db.clone();
            tokio::spawn(async move {
                let mut previous = None;
                loop {
                    let Some(events) = bus.upgrade() else { break };
                    if events.receiver_count() != 0 {
                        let version = sqlx::query_scalar::<_, i64>("PRAGMA data_version")
                            .fetch_one(&db)
                            .await
                            .ok();
                        if version.is_none() || previous != version {
                            let _ = events.send(None);
                        }
                        previous = version;
                    } else {
                        previous = None;
                    }
                    drop(events);
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            });
        });
        rx
    }

    pub async fn guard(&self) -> Result<File> {
        let f = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("registry.lock"))?;
        match f.try_lock() {
            Ok(()) => Ok(f),
            Err(std::fs::TryLockError::WouldBlock) => {
                tokio::task::spawn_blocking(move || {
                    f.lock()?;
                    Ok(f)
                })
                .await?
            }
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub async fn entries(&self) -> Result<Vec<Entry>> {
        sqlx::query_scalar::<_, String>("SELECT record FROM lanes ORDER BY name")
            .fetch_all(&self.db)
            .await?
            .iter()
            .map(|s| decode(s))
            .collect()
    }

    pub(super) async fn get(&self, key: &str) -> Result<Option<Entry>> {
        one(&self.db, "SELECT record FROM lanes WHERE key=?", key).await
    }

    pub(super) async fn named(&self, name: &str) -> Result<Entry> {
        one(
            &self.db,
            "SELECT record FROM lanes WHERE name=? AND phase <> 'idle'",
            name,
        )
        .await?
        .context("lane not found. Run simgleis up")
    }
}

async fn one(db: &SqlitePool, sql: &str, arg: &str) -> Result<Option<Entry>> {
    sqlx::query_scalar::<_, String>(sql)
        .bind(arg)
        .fetch_optional(db)
        .await?
        .as_deref()
        .map(decode)
        .transpose()
}

pub(super) fn decode(data: &str) -> Result<Entry> {
    let entry: Entry = serde_json::from_str(data)?;
    ensure!(valid_name(&entry.name), "invalid lane name");
    Uuid::parse_str(&entry.key)?;
    Uuid::parse_str(&entry.lease)?;
    if let Some(id) = &entry.udid {
        Uuid::parse_str(id)?;
    }
    Ok(entry)
}

impl Entry {
    pub(super) async fn save(&self, reg: &Registry) -> Result<()> {
        sqlx::query("INSERT INTO lanes(key,record) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET record=excluded.record")
            .bind(&self.key).bind(serde_json::to_string(self)?).execute(&reg.db).await?;
        let _ = reg.events.send(Some(self.key.clone()));
        Ok(())
    }
    pub(super) async fn reload(&self, reg: &Registry) -> Result<Self> {
        reg.get(&self.key).await?.context("lane no longer exists")
    }
    pub(super) async fn remove(&self, reg: &Registry) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM lanes WHERE key=? AND lease=? AND phase='deleting'")
            .bind(&self.key)
            .bind(&self.lease)
            .execute(&reg.db)
            .await?;
        ensure!(deleted.rows_affected() == 1, "lane changed during removal");
        let _ = reg.events.send(Some(self.key.clone()));
        Ok(())
    }
}
