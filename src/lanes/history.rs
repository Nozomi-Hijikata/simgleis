use super::cli::{HistoryFilter, SortBy};
use super::{Registry, metrics::event};
use anyhow::Result;
use futures_util::TryStreamExt;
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
        let columns = match &report {
            None => {
                "SELECT lane,origin,operation,started_us,duration_us,success,pid FROM operations"
            }
            Some(Summary {
                all_lanes: true, ..
            }) => "SELECT NULL,origin,operation,duration_us,success FROM operations",
            Some(_) => "SELECT lane,origin,operation,duration_us,success FROM operations",
        };
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(columns);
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
        let Some(Summary { sort, .. }) = report else {
            let mut rows = query
                .build_query_as::<(String, String, String, i64, i64, bool, i64)>()
                .fetch(self.store.pool());
            let mut events = Vec::new();
            while let Some((lane, origin, op, ts, dur, ok, pid)) = rows.try_next().await? {
                events.push(event(&lane, &origin, &op, ts, dur, ok, pid));
            }
            events.reverse();
            let mut result = json!({"displayTimeUnit":"ms"});
            result["traceEvents"] = Value::Array(events);
            return Ok(result);
        };
        let mut groups = BTreeMap::new();
        let mut count = 0;
        let mut rows = query
            .build_query_as::<(Option<String>, String, String, i64, bool)>()
            .fetch(self.store.pool());
        while let Some((lane, origin, op, duration, ok)) = rows.try_next().await? {
            count += 1;
            let (times, failures) = groups
                .entry((lane, origin, op))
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
                "failedP95Ms":failed_p95(&mut failures).map(ms),"totalMs":ms(total),
                "p50Ms":percentile(&times,50).map(ms),"p95Ms":p95.map(ms),
                "p99Ms":percentile(&times,99).map(ms),"maxMs":times.last().copied().map(ms)}),
                )
            })
            .collect::<Vec<_>>();
        if sort.is_some() {
            stats.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
        }
        let operations = stats.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
        let mut result = json!({"samples":count});
        result["operations"] = Value::Array(operations);
        Ok(result)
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

// Failure latency has only one requested rank.
fn failed_p95(samples: &mut [i64]) -> Option<i64> {
    let rank = (samples.len() * 95).div_ceil(100).checked_sub(1)?;
    Some(*samples.select_nth_unstable(rank).1)
}

#[cfg(test)]
#[test]
fn failure_selection_matches_sorted_nearest_rank() {
    for n in 0..=125 {
        let mut samples: Vec<i64> = (0..n).map(|i| (i * 7) % 23).collect();
        let p = failed_p95(&mut samples);
        samples.sort_unstable();
        assert_eq!(p, percentile(&samples, 95));
    }
}
