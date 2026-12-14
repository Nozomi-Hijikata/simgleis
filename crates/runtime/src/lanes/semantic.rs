//! Recompute references under the lane lock. Only transition fingerprints persist.
use super::{Entry, Registry};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn fingerprint(lease: &str, snapshot: &Value) -> String {
    let mut hash = Sha256::new();
    hash.update(lease);
    hash.update(snapshot.to_string());
    let digest = hash.finalize();
    format!(
        "{:016x}",
        u64::from_be_bytes(digest[..8].try_into().unwrap())
    )
}

pub(super) fn compact(lease: &str, snapshot: &Value) -> Value {
    let state = fingerprint(lease, snapshot);

    let elements = snapshot["elements"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut items = Vec::with_capacity(elements.len());
    // tap-id checks the entire snapshot, including disabled and off-screen matches.
    let mut counts = std::collections::HashMap::new();
    for id in elements.iter().filter_map(selector) {
        *counts.entry(id).or_insert(0usize) += 1;
    }
    for (index, el) in elements.iter().enumerate() {
        if el["enabled"] != true || driver::center(snapshot, el).is_err() {
            continue;
        }
        let mut item = json!({"ref":format!("@e{}-{}",index+1,state)});
        // IDs are executable selectors. A shortened prefix may target a different control.
        if let Some(id) = el["id"].as_str().filter(|s| !s.is_empty()) {
            if id.len() <= 4096 && !id.contains('\0') {
                item["id"] = json!(id);
                let matches = counts[id];
                if matches > 1 {
                    item["idMatches"] = json!(matches);
                }
            } else {
                item["idOmitted"] = json!(true);
            }
        }
        for key in ["role", "type", "label"] {
            if let Some(value) = el[key].as_str().filter(|s| !s.is_empty()) {
                let end = if value.len() <= 120 {
                    value.len()
                } else {
                    value
                        .char_indices()
                        .nth(120)
                        .map_or(value.len(), |(i, _)| i)
                };
                item[key] = Value::String(value[..end].to_owned());
            }
        }
        items.push(item);
    }
    let mut result = json!({});
    result["state"] = Value::String(state);
    result["elements"] = Value::Array(items);
    result
}

fn selector(el: &Value) -> Option<&str> {
    el["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 4096 && !id.contains('\0'))
}

// Count exact identifiers, including repeats. Keep labels and AX values out of the diff.
pub(super) fn id_changes(before: &Value, compact_after: &Value) -> Value {
    let mut counts = std::collections::BTreeMap::new();
    for el in before["elements"].as_array().into_iter().flatten() {
        if let Some(id) = selector(el)
            && driver::center(before, el).is_ok()
        {
            *counts.entry(id).or_insert(0i64) -= 1;
        }
    }
    for id in compact_after["elements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|el| el["id"].as_str())
    {
        *counts.entry(id).or_insert(0) += 1;
    }
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut truncated = false;
    for (id, count) in counts {
        if count == 0 {
            continue;
        }
        let list = if count > 0 { &mut added } else { &mut removed };
        if list.len() == 20 {
            truncated = true;
            continue;
        }
        list.push(json!({"id":id,"count":count.abs()}));
    }
    json!({"added":added,"removed":removed,"truncated":truncated})
}

pub(super) fn resolve(
    lease: &str,
    snapshot: &Value,
    reference: &str,
) -> Result<([f64; 2], String)> {
    let (number, state) = reference
        .strip_prefix("@e")
        .and_then(|s| s.split_once('-'))
        .context("invalid reference: run observe --compact")?;
    let actual = fingerprint(lease, snapshot);
    ensure!(state == actual, "stale reference: run observe --compact");
    let index = number
        .parse::<usize>()?
        .checked_sub(1)
        .context("invalid reference")?;
    Ok((
        driver::center(snapshot, &snapshot["elements"][index])?,
        actual,
    ))
}

// Lazily add an auxiliary table to existing v1 registries. The foreign key
// removes an edge on retirement. Never carry a graph into the next lease.
async fn prepare(reg: &Registry) -> Result<()> {
    reg.graph_ready
        .get_or_try_init(|| async {
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS transitions (
            id INTEGER PRIMARY KEY,
            device_key TEXT NOT NULL REFERENCES lanes(key) ON DELETE CASCADE,
            generation TEXT NOT NULL, source TEXT NOT NULL,
            action TEXT NOT NULL, destination TEXT NOT NULL
         )",
            )
            .execute(reg.store.pool())
            .await?;
            sqlx::query(
                "CREATE INDEX IF NOT EXISTS transitions_lane ON transitions(device_key,generation)",
            )
            .execute(reg.store.pool())
            .await?;
            Ok::<_, sqlx::Error>(())
        })
        .await?;
    Ok(())
}
pub(super) async fn record(
    reg: &Registry,
    e: &Entry,
    source: &str,
    action: &str,
    destination: &str,
) -> Result<()> {
    prepare(reg).await?;
    let mut tx = reg.store.pool().begin().await?;
    let id = sqlx::query(
        "INSERT INTO transitions(device_key,generation,source,action,destination)
         VALUES (?,?,?,?,?)",
    )
    .bind(&e.key)
    .bind(&e.lease)
    .bind(source)
    .bind(action)
    .bind(destination)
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
    .fetch_all(reg.store.pool())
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
    fn identifier_diff_counts_repeats_and_bounds_output() {
        let mut items = vec![json!({"id":"a","label":"hidden"}); 2];
        items.extend((0..25).map(|i| json!({"id":format!("b{i}")})));
        let d = id_changes(&json!({"elements":[]}), &json!({"elements":items}));
        assert_eq!(d["added"][0], json!({"id":"a","count":2}));
        assert_eq!(d["added"].as_array().unwrap().len(), 20);
        assert_eq!(d["truncated"], true);
    }
    #[test]
    fn compact_ids_round_trip_even_when_the_prefix_is_another_target() {
        let prefix = "あ".repeat(120);
        let long = format!("{prefix}.submit");
        let element = |id: &str, x: u32| json!({"id":id,"label":long,"enabled":true,"frame":{"x":x,"y":0,"width":20,"height":20}});
        let tree = json!({"screen":{"width":100,"height":100},"elements":[element(&prefix,0),element(&long,40),element(&"あ".repeat(1366),60)]});
        let compact = compact("lease", &tree);
        let target = &compact["elements"][1];
        assert_eq!(target["label"], prefix);
        assert_eq!(target["id"], long);
        assert_eq!(
            driver::element_center(&tree, target["id"].as_str().unwrap()).unwrap(),
            [0.5, 0.1]
        );
        let omitted = &compact["elements"][2];
        assert!(omitted.get("id").is_none());
        assert_eq!(omitted["idOmitted"], true);
        assert_eq!(
            resolve("lease", &tree, omitted["ref"].as_str().unwrap())
                .unwrap()
                .0,
            [0.7, 0.1]
        );
    }

    #[test]
    fn references_include_the_generation_and_full_snapshot() {
        let mut s = json!({"screen":{"width":100,"height":200},"elements":[{"enabled":false},{"enabled":true,"label":"Buy","value":"omitted","frame":{"x":0,"y":0,"width":100,"height":200}}]});
        let result = compact("one", &s);
        assert_eq!(result["elements"].as_array().unwrap().len(), 1);
        assert!(!result.to_string().contains("omitted"));
        let r = result["elements"][0]["ref"].as_str().unwrap();
        assert_eq!(resolve("one", &s, r).unwrap().0, [0.5, 0.5]);
        assert!(resolve("two", &s, r).is_err());
        s["elements"][1]["frame"]["x"] = json!(1);
        assert!(resolve("one", &s, r).is_err());
    }
}
