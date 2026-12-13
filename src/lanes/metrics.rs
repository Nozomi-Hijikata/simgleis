//! Bounded operation history. Never persist arguments, screen content or error text.
use super::{Action, Registry};
use crate::names::valid_name;
use anyhow::Result;
use serde_json::{Value, json};
use std::env;
use std::fs::File;
use std::{
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

use std::{collections::BTreeMap, time::Instant};

impl Action {
    pub(crate) fn label(&self) -> Option<&'static str> {
        match self {
            Self::Up { .. } => Some("up"),
            Self::Renew => Some("renew"),
            Self::Install { .. } => Some("install"),
            Self::Launch { .. } => Some("launch"),
            Self::Terminate { .. } => Some("terminate"),
            Self::Inspect { .. } => Some("inspect"),
            Self::Tap { .. } => Some("tap"),
            Self::Swipe { .. } => Some("swipe"),
            Self::Type { .. } => Some("type"),
            Self::TapId { .. } => Some("tap-id"),
            Self::Wait { .. } => Some("wait"),
            Self::Screenshot { .. } => Some("screenshot"),
            Self::Release { .. } => Some("release"),
            _ => None,
        }
    }
}

fn event(
    lane: &str,
    category: &str,
    operation: &str,
    started: i64,
    duration: i64,
    success: bool,
    pid: i64,
) -> Value {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    lane.hash(&mut hash);
    json!({
        "name":operation, "cat":category, "ph":"X", "ts":started, "dur":duration,
        "pid":pid, "tid":hash.finish() as u32, "args":{"lane":lane,"success":success}
    })
}

impl Registry {
    pub(super) async fn stage<T>(
        &self,
        lane: &str,
        stage: &str,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        self.measure(lane, "stage", Some(stage), work).await
    }

    pub async fn measure<T>(
        &self,
        lane: &str,
        origin: &str,
        operation: Option<&str>,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let trace = env::var_os("SIMGLEIS_TRACE_FILE");
        let persist = self.recording && origin != "stage";
        let Some(operation) =
            operation.filter(|_| (persist || trace.is_some()) && valid_name(lane))
        else {
            return work.await;
        };
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as i64;
        let start = Instant::now();
        let result = work.await;
        let elapsed = start.elapsed().as_micros() as i64;
        // Do not turn an acknowledged input into a retryable error on a logging failure.
        if let Some(path) = trace {
            let event = event(
                lane,
                origin,
                operation,
                started,
                elapsed,
                result.is_ok(),
                std::process::id().into(),
            );
            if let Err(err) = File::options()
                .append(true)
                .create(true)
                .open(path)
                .and_then(|mut file| file.write_all(format!("{event}\n").as_bytes()))
            {
                eprintln!("warning: could not append trace event: {err}");
            }
        }
        if !persist {
            return result;
        }
        let log = sqlx::query(
            "INSERT INTO operations(started_us,duration_us,lane,origin,operation,success,pid)
 VALUES (?,?,?,?,?,?,?)",
        )
        .bind(started)
        .bind(elapsed)
        .bind(lane)
        .bind(origin)
        .bind(operation)
        .bind(result.is_ok())
        .bind(std::process::id())
        .execute(&self.db);
        if !matches!(
            tokio::time::timeout(std::time::Duration::from_millis(100), log).await,
            Ok(Ok(_))
        ) {
            eprintln!("warning: could not save operation timing");
        }
        result
    }

    pub async fn history(&self, lane: Option<&str>, limit: u32, trace: bool) -> Result<Value> {
        let rows = sqlx::query_as::<_, (String, String, String, i64, i64, bool, i64)>(
            "SELECT lane,origin,operation,started_us,duration_us,success,pid FROM operations
             WHERE (? IS NULL OR lane=?) ORDER BY id DESC LIMIT ?",
        )
        .bind(lane)
        .bind(lane)
        .bind(limit)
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
                "failures":failures,"p50Ms":quantile(50),"p95Ms":quantile(95),"maxMs":quantile(100)})
        }).collect::<Vec<_>>();
        Ok(json!({"samples":count,"operations":stats}))
    }
}
