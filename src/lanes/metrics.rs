//! Bounded operation history. Never persist arguments, screen content or error text.
use super::{Action, Registry};
use anyhow::Result;
use protocol::valid_name;
use serde_json::{Value, json};
use std::env;
use std::fs::File;
use std::{
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

use std::time::Instant;

impl Action {
    pub(crate) fn label(&self) -> Option<&'static str> {
        match self {
            Self::Checkpoint { .. } => Some("checkpoint"),
            Self::Fork { .. } => Some("fork"),
            Self::Up { .. } => Some("up"),
            Self::Resume => Some("resume"),
            Self::Graph => Some("graph"),
            Self::Diff { .. } => Some("diff"),
            Self::Observe { .. } => Some("observe"),
            Self::Sequence { .. } => Some("sequence"),
            Self::Replay { .. } => Some("replay"),
            Self::Renew { watch: false } => Some("renew"),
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

pub(super) fn event(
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
        .execute(self.store.pool());
        if !matches!(
            tokio::time::timeout(std::time::Duration::from_millis(100), log).await,
            Ok(Ok(_))
        ) {
            eprintln!("warning: could not save operation timing");
        }
        result
    }
}
