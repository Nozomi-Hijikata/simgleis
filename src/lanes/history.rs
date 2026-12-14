use super::{Registry, metrics::event};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
impl Registry {
    pub async fn history(
        &self,
        lane: Option<&str>,
        limit: u32,
        trace: bool,
        operation: Option<&str>,
        failed: bool,
    ) -> Result<Value> {
        const COLUMNS: &str =
            "SELECT lane,origin,operation,started_us,duration_us,success,pid FROM operations";
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(COLUMNS);
        query.push(" WHERE 1");
        if let Some(name) = lane {
            query.push(" AND lane=").push_bind(name);
        }
        if let Some(op) = operation {
            query.push(" AND operation=").push_bind(op);
        }
        if failed {
            query.push(" AND success=0");
        }
        query.push(" ORDER BY id DESC LIMIT ").push_bind(limit);
        let rows = query
            .build_query_as::<(String, String, String, i64, i64, bool, i64)>()
            .fetch_all(&self.db)
            .await?;
        if trace {
            let events = rows
                .into_iter()
                .rev()
                .map(|(lane, origin, op, ts, dur, ok, pid)| {
                    event(&lane, &origin, &op, ts, dur, ok, pid)
                })
                .collect::<Vec<_>>();
            return Ok(json!({"traceEvents":events,"displayTimeUnit":"ms"}));
        }
        let count = rows.len();
        let mut groups = BTreeMap::new();
        for (lane, origin, op, _, duration, ok, _) in rows {
            let (times, failures) = groups
                .entry((lane, origin, op))
                .or_insert((Vec::new(), 0usize));
            if ok {
                times.push(duration);
            } else {
                *failures += 1;
            }
        }
        let stats = groups.into_iter().map(|((lane, origin, op), (mut times, failures))| {
            times.sort_unstable();
            let quantile = |pct: usize| {
                (times.len() * pct).div_ceil(100).checked_sub(1).map(|i| times[i] as f64 / 1000.)
            };
            json!({"lane":lane,"origin":origin,"operation":op,"count":times.len()+failures,
                "failures":failures,"p50Ms":quantile(50),"p95Ms":quantile(95),"p99Ms":quantile(99),"maxMs":quantile(100)})
        }).collect::<Vec<_>>();
        Ok(json!({"samples":count,"operations":stats}))
    }
}
