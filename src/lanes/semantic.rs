//! Recompute references under the lane lock. Only transition fingerprints persist.
use super::{Entry, Registry};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn fingerprint(lease: &str, snapshot: &Value) -> String {
    let mut hash = Sha256::new();
    hash.update(lease);
    hash.update(snapshot.to_string());
    format!("{:x}", hash.finalize())[..16].to_owned()
}

pub(super) fn compact(lease: &str, snapshot: &Value) -> Value {
    let state = fingerprint(lease, snapshot);
    let mut items = vec![];
    for (index, el) in snapshot["elements"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if crate::driver::center(snapshot, el).is_err() {
            continue;
        }
        let mut item = json!({"ref":format!("@e{}-{}",index+1,state)});
        for key in ["id", "role", "type", "label"] {
            if let Some(value) = el[key].as_str().filter(|s| !s.is_empty()) {
                item[key] = json!(value.chars().take(120).collect::<String>());
            }
        }
        items.push(item);
    }
    json!({"state":state,"elements":items})
}

pub(super) fn resolve(lease: &str, snapshot: &Value, reference: &str) -> Result<[f64; 2]> {
    let (number, state) = reference
        .strip_prefix("@e")
        .and_then(|s| s.split_once('-'))
        .context("invalid reference: run observe --compact")?;
    ensure!(
        state == fingerprint(lease, snapshot),
        "stale reference: run observe --compact"
    );
    let index = number
        .parse::<usize>()?
        .checked_sub(1)
        .context("invalid reference")?;
    crate::driver::center(snapshot, &snapshot["elements"][index])
}

// Lazily add an auxiliary table to existing v1 registries. The foreign key
// removes an edge on retirement. Never carry a graph into the next lease.
async fn prepare(reg: &Registry) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS transitions (
            id INTEGER PRIMARY KEY,
            device_key TEXT NOT NULL REFERENCES lanes(key) ON DELETE CASCADE,
            generation TEXT NOT NULL, source TEXT NOT NULL,
            action TEXT NOT NULL, destination TEXT NOT NULL
         )",
    )
    .execute(&reg.db)
    .await?;
    Ok(())
}
pub(super) async fn record(
    reg: &Registry,
    e: &Entry,
    source: &Value,
    action: &str,
    destination: &Value,
) -> Result<()> {
    prepare(reg).await?;
    let mut tx = reg.db.begin().await?;
    let id = sqlx::query(
        "INSERT INTO transitions(device_key,generation,source,action,destination)
         VALUES (?,?,?,?,?)",
    )
    .bind(&e.key)
    .bind(&e.lease)
    .bind(fingerprint(&e.lease, source))
    .bind(action)
    .bind(fingerprint(&e.lease, destination))
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    sqlx::query("DELETE FROM transitions WHERE id <= ? OR (device_key=? AND generation<>?)")
        .bind(id - 10_000)
        .bind(&e.key)
        .bind(&e.lease)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
pub(super) async fn graph(reg: &Registry, e: &Entry) -> Result<Value> {
    prepare(reg).await?;
    let rows = sqlx::query_as::<_, (String, String, String, i64)>(
        "SELECT source,action,destination,count(*) FROM transitions
         WHERE device_key=? AND generation=?
         GROUP BY source,action,destination ORDER BY max(id) DESC LIMIT 200",
    )
    .bind(&e.key)
    .bind(&e.lease)
    .fetch_all(&reg.db)
    .await?;
    let edges = rows
        .into_iter()
        .map(|(from, action, to, count)| json!({"from":from,"action":action,"to":to,"count":count}))
        .collect::<Vec<_>>();
    Ok(json!({"edges":edges}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn references_include_the_generation_and_full_snapshot() {
        let mut s = json!({"screen":{"width":100,"height":200},"elements":[{"enabled":false},{"enabled":true,"label":"Buy","value":"omitted","frame":{"x":0,"y":0,"width":100,"height":200}}]});
        let result = compact("one", &s);
        assert_eq!(result["elements"].as_array().unwrap().len(), 1);
        assert!(!result.to_string().contains("omitted"));
        let r = result["elements"][0]["ref"].as_str().unwrap();
        assert_eq!(resolve("one", &s, r).unwrap(), [0.5, 0.5]);
        assert!(resolve("two", &s, r).is_err());
        s["elements"][1]["frame"]["x"] = json!(1);
        assert!(resolve("one", &s, r).is_err());
    }
}
