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
            .connect_lazy_with(options);
        let reg = Self {
            root,
            db,
            recording: env::var_os("SIMGLEIS_STATS").is_none_or(|v| v != "0"),
        };
        let _guard = reg.guard().await?;
        reg.migrate().await?;
        Ok(reg)
    }

    async fn migrate(&self) -> Result<()> {
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&self.db)
            .await?;
        ensure!(version <= 1, "registry requires a newer simgleis");
        let mut legacy = Vec::new();
        let mut locks = Vec::new();
        for file in fs::read_dir(&self.root)? {
            let path = file?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let data = fs::read_to_string(&path)?;
            let e =
                decode(&data).with_context(|| format!("invalid registry {}", path.display()))?;
            ensure!(
                path == self.root.join(format!("{}.json", e.key)),
                "invalid registry key"
            );
            locks.push(e.lock(self)?);
            legacy.push((path, e));
        }
        if version == 0 {
            let mut tx = self.db.begin().await?;
            sqlx::raw_sql(include_str!("schema.sql"))
                .execute(&mut *tx)
                .await?;
            for (_, entry) in &legacy {
                sqlx::query("INSERT INTO lanes(key,record) VALUES (?,?)")
                    .bind(&entry.key)
                    .bind(serde_json::to_string(entry)?)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
        }
        // A crash after commit can leave part of the old catalog in place.
        // Only archive exact matches. Never import stale state over a newer row.
        for (path, e) in legacy {
            let current = self
                .get(&e.key)
                .await?
                .context("unexpected legacy record, stop older simgleis versions")?;
            ensure!(
                serde_json::to_value(&current)? == serde_json::to_value(&e)?,
                "conflicting legacy record {}",
                path.display()
            );
            let archive = self.root.join("legacy");
            fs::create_dir_all(&archive)?;
            let backup = archive.join(format!("{}.json", e.key));
            ensure!(!backup.try_exists()?, "legacy backup already exists");
            fs::rename(path, backup)?;
        }
        Ok(())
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

fn decode(data: &str) -> Result<Entry> {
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
        Ok(())
    }
}
