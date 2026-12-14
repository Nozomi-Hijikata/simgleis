use super::cli::{HistoryFilter, SortBy};
use super::{Registry, metrics::event};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[derive(Default)]
pub(crate) struct Summary {
    pub all_lanes: bool,
    pub sort: Option<SortBy>,
}

impl Registry {
    pub async fn history(
        &self,
        lane: Option<&str>,
        limit: u32,
        filter: &HistoryFilter,
        report: Option<Summary>,
    ) -> Result<Value> {
        const COLUMNS: &str =
            "SELECT lane,origin,operation,started_us,duration_us,success,pid FROM operations";
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(COLUMNS);
        query.push(" WHERE 1");
        if let Some(name) = lane {
            query.push(" AND lane=").push_bind(name);
        }
        if let Some(op) = &filter.operation {
            query.push(" AND operation=").push_bind(op);
        }
        if let Some(origin) = &filter.origin {
            query.push(" AND origin=").push_bind(origin);
        }
        if let Some(pid) = filter.pid {
            query.push(" AND pid=").push_bind(pid);
        }
        if let Some(ms) = filter.min_ms {
            query
                .push(" AND duration_us>=")
                .push_bind(i64::from(ms) * 1000);
        }
        if let Some(seconds) = filter.last_secs {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_micros() as i64;
            query
                .push(" AND started_us BETWEEN ")
                .push_bind(now - i64::from(seconds) * 1_000_000)
                .push(" AND ")
                .push_bind(now);
        }
        if filter.succeeded {
            query.push(" AND success=1");
        }
        if filter.failed {
            query.push(" AND success=0");
        }
        query.push(" ORDER BY id DESC LIMIT ").push_bind(limit);
        let rows = query
            .build_query_as::<(String, String, String, i64, i64, bool, i64)>()
            .fetch_all(&self.db)
            .await?;
        let Some(Summary { all_lanes, sort }) = report else {
            let events = rows
                .into_iter()
                .rev()
                .map(|(lane, origin, op, ts, dur, ok, pid)| {
                    event(&lane, &origin, &op, ts, dur, ok, pid)
                })
                .collect::<Vec<_>>();
            return Ok(json!({"traceEvents":events,"displayTimeUnit":"ms"}));
        };
        let count = rows.len();
        let mut groups = BTreeMap::new();
        for (lane, origin, op, _, duration, ok, _) in rows {
            let (times, failures) = groups
                .entry(((!all_lanes).then_some(lane), origin, op))
                .or_insert_with(|| (Vec::new(), Vec::new()));
            if ok {
                times.push(duration);
            } else {
                failures.push(duration);
            }
        }
        let mut stats = groups
            .into_iter()
            .map(|((lane, origin, op), (mut times, mut failures))| {
                times.sort_unstable();
                failures.sort_unstable();
                let n = times.len() + failures.len();
                let total = times.iter().chain(&failures).sum::<i64>();
                let p95 = percentile(&times, 95);
                let key = sort.map(|order| match order {
                    SortBy::P95 => p95.unwrap_or(-1),
                    SortBy::Count => n as i64,
                    SortBy::Failures => failures.len() as i64,
                    SortBy::Total => total,
                });
                (
                    key,
                    json!({"lane":lane,"origin":origin,"operation":op,"count":n,
                "failures":failures.len(),"failureRate":failures.len() as f64/n as f64,
                "failedP95Ms":percentile(&failures,95).map(ms),"totalMs":ms(total),
                "p50Ms":percentile(&times,50).map(ms),"p95Ms":p95.map(ms),
                "p99Ms":percentile(&times,99).map(ms),"maxMs":times.last().copied().map(ms)}),
                )
            })
            .collect::<Vec<_>>();
        if sort.is_some() {
            stats.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
        }
        let operations = stats.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
        Ok(json!({"samples":count,"operations":operations}))
    }
}

fn ms(us: i64) -> f64 {
    us as f64 / 1000.0
}

fn percentile(sorted: &[i64], pct: usize) -> Option<i64> {
    (sorted.len() * pct)
        .div_ceil(100)
        .checked_sub(1)
        .map(|i| sorted[i])
}
