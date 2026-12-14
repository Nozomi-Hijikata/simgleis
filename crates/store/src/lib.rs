//! SQLite owns durable state. The catalog and lane file locks still coordinate
//! multi-step simulator operations across independent CLI processes.
pub mod atomic;
mod migration;
use serde::{Serialize, de::DeserializeOwned};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use std::fs;
use std::fs::File;
use std::path::PathBuf;

use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::time::Duration;

/// The runtime validates each record and coordinates legacy file locks.
pub trait Record: Serialize + DeserializeOwned {
    fn key(&self) -> &str;
    fn lease(&self) -> &str;
    fn validate(&self) -> Result<()>;
    fn lock_file(&self, root: &Path) -> Result<File>;
}
pub struct Database<T> {
    root: std::sync::Arc<Path>,
    db: SqlitePool,
    events: tokio::sync::broadcast::Sender<Option<String>>,
    monitoring: std::sync::Arc<std::sync::Once>,
    record: std::marker::PhantomData<fn() -> T>,
}
impl<T> Clone for Database<T> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            db: self.db.clone(),
            events: self.events.clone(),
            monitoring: self.monitoring.clone(),
            record: std::marker::PhantomData,
        }
    }
}
impl<T: Record> Database<T> {
    pub fn pool(&self) -> &SqlitePool {
        &self.db
    }
    pub async fn connect(root: PathBuf) -> Result<Self> {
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
            root: root.into(),
            db,
            events: tokio::sync::broadcast::channel(128).0,
            monitoring: Default::default(),
            record: std::marker::PhantomData,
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
    pub fn changes(&self) -> tokio::sync::broadcast::Receiver<Option<String>> {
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

    pub async fn entries(&self) -> Result<Vec<T>> {
        sqlx::query_scalar::<_, String>("SELECT record FROM lanes ORDER BY name")
            .fetch_all(&self.db)
            .await?
            .iter()
            .map(|s| decode(s))
            .collect()
    }

    pub async fn get(&self, key: &str) -> Result<Option<T>> {
        one(&self.db, "SELECT record FROM lanes WHERE key=?", key).await
    }

    pub async fn named(&self, name: &str) -> Result<T> {
        one(
            &self.db,
            "SELECT record FROM lanes WHERE name=? AND phase <> 'idle'",
            name,
        )
        .await?
        .context("lane not found. Run simgleis up")
    }
    pub async fn save(&self, entry: &T) -> Result<()> {
        sqlx::query("INSERT INTO lanes(key,record) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET record=excluded.record")
            .bind(entry.key()).bind(serde_json::to_string(entry)?).execute(&self.db).await?;
        let _ = self.events.send(Some(entry.key().into()));
        Ok(())
    }
    pub async fn remove(&self, entry: &T) -> Result<()> {
        let deleted = sqlx::query("DELETE FROM lanes WHERE key=? AND lease=? AND phase='deleting'")
            .bind(entry.key())
            .bind(entry.lease())
            .execute(&self.db)
            .await?;
        ensure!(deleted.rows_affected() == 1, "lane changed during removal");
        let _ = self.events.send(Some(entry.key().into()));
        Ok(())
    }
}

async fn one<T: Record>(db: &SqlitePool, sql: &str, arg: &str) -> Result<Option<T>> {
    sqlx::query_scalar::<_, String>(sql)
        .bind(arg)
        .fetch_optional(db)
        .await?
        .as_deref()
        .map(decode)
        .transpose()
}

fn decode<T: Record>(data: &str) -> Result<T> {
    let entry: T = serde_json::from_str(data)?;
    entry.validate()?;
    Ok(entry)
}
