use super::{Database, Record, decode};
use anyhow::{Context, Result, ensure};
use std::fs;

impl<T: Record> Database<T> {
    pub(super) async fn migrate(&self) -> Result<()> {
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
            let e: T =
                decode(&data).with_context(|| format!("invalid registry {}", path.display()))?;
            ensure!(
                path == self.root.join(format!("{}.json", e.key())),
                "invalid registry key"
            );
            locks.push(e.lock_file(&self.root)?);
            legacy.push((path, e));
        }
        if version == 0 {
            let mut tx = self.db.begin().await?;
            sqlx::raw_sql(include_str!("schema.sql"))
                .execute(&mut *tx)
                .await?;
            for (_, entry) in &legacy {
                sqlx::query("INSERT INTO lanes(key,record) VALUES (?,?)")
                    .bind(entry.key())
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
                .get(e.key())
                .await?
                .context("unexpected legacy record, stop older simgleis versions")?;
            ensure!(
                serde_json::to_value(&current)? == serde_json::to_value(&e)?,
                "conflicting legacy record {}",
                path.display()
            );
            let archive = self.root.join("legacy");
            fs::create_dir_all(&archive)?;
            let backup = archive.join(format!("{}.json", e.key()));
            ensure!(!backup.try_exists()?, "legacy backup already exists");
            fs::rename(path, backup)?;
        }
        Ok(())
    }
}
