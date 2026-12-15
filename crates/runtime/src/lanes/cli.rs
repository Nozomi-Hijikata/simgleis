use clap::{Args, Subcommand};
use std::{num::NonZeroU64, path::PathBuf};
#[derive(Args)]
pub struct Selector {
    /// Explicit lane name. Defaults to the current worktree and agent.
    #[arg(long, alias = "name", global = true)]
    pub lane: Option<String>,
    /// Distinguish agents sharing a worktree. Also settable via SIMGLEIS_AGENT.
    #[arg(long, global = true)]
    pub agent: Option<String>,
    /// Save diagnostics in a new private directory if a device command fails.
    #[arg(long, global = true)]
    pub on_error: Option<PathBuf>,
}
#[derive(Args, Default, serde::Serialize, serde::Deserialize)]
pub struct Spec {
    #[arg(long)]
    pub device: Option<String>,
    #[arg(long)]
    pub runtime: Option<String>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum TapTarget {
    Coordinate(f64),
    Reference(String),
}
impl From<f64> for TapTarget {
    fn from(x: f64) -> Self {
        Self::Coordinate(x)
    }
}
impl std::str::FromStr for TapTarget {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.starts_with("@e") {
            return Ok(Self::Reference(s.to_owned()));
        }
        s.parse()
            .map(Self::Coordinate)
            .map_err(|_| "expected normalized X or an element reference".to_owned())
    }
}
impl TapTarget {
    pub(super) fn point(&self, y: Option<f64>) -> anyhow::Result<Option<[f64; 2]>> {
        match (self, y) {
            (Self::Reference(_), None) => Ok(None),
            (Self::Coordinate(x), Some(y))
                if (0.0..=1.0).contains(x) && (0.0..=1.0).contains(&y) =>
            {
                Ok(Some([*x, y]))
            }
            _ => anyhow::bail!("expected normalized X Y or a single element reference"),
        }
    }
}
#[derive(Args, Default, serde::Serialize, serde::Deserialize)]
pub struct HistoryFilter {
    /// Only include this exact operation name.
    #[arg(long)]
    pub(super) operation: Option<String>,
    /// Only include failed operations.
    #[arg(long, conflicts_with = "succeeded")]
    pub(super) failed: bool,
    /// Only include successful operations.
    #[arg(long)]
    pub(super) succeeded: bool,
    /// Match an exact client origin (cli, dashboard, mcp).
    #[arg(long)]
    pub(super) origin: Option<String>,
    /// Match the process recording the operation.
    #[arg(long, value_parser=clap::value_parser!(u32).range(1..))]
    pub(super) pid: Option<u32>,
    /// Minimum duration in milliseconds, inclusive.
    #[arg(long)]
    pub(super) min_ms: Option<u32>,
    /// Include operations started in the last N seconds.
    #[arg(long, value_parser=clap::value_parser!(u32).range(1..))]
    pub(super) last_secs: Option<u32>,
}

#[derive(Clone, Copy, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
pub enum SortBy {
    P95,
    Failures,
    Count,
    Total,
}

#[derive(Subcommand, serde::Serialize, serde::Deserialize)]
pub enum Action {
    /// Acquire or resume a background simulator.
    #[command(alias = "acquire")]
    Up {
        #[command(flatten)]
        spec: Spec,
        /// Erase and return this lane to the bounded pool on release or expiry.
        #[arg(long, conflicts_with = "persistent")]
        #[serde(default)]
        ephemeral: bool,
        /// Retain simulator data indefinitely after the lease expires.
        #[arg(long)]
        #[serde(default)]
        persistent: bool,
        /// Lease duration in seconds. Defaults to one hour.
        #[arg(long)]
        ttl: Option<NonZeroU64>,
        /// Allow other local dashboard owners to view and operate this lane.
        #[arg(long, conflicts_with = "private")]
        share: bool,
        /// Revoke dashboard sharing.
        #[arg(long)]
        private: bool,
    },
    /// List all managed devices and available capacity as JSON.
    #[command(alias = "list")]
    Status,
    /// Summarize recent operations by lane, origin and command.
    Stats {
        #[arg(long, default_value_t=1000, value_parser=clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
        #[command(flatten)]
        filter: HistoryFilter,
        /// Combine lanes while keeping operations and origins separate.
        #[arg(long)]
        all_lanes: bool,
        /// Order groups from highest to lowest, with missing values last.
        #[arg(long)]
        sort: Option<SortBy>,
    },
    /// Export recent operations as Chrome Trace Event JSON.
    Trace {
        #[arg(long, default_value_t=1000, value_parser=clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
        #[command(flatten)]
        filter: HistoryFilter,
    },
    /// Extend the current lease.
    Renew {
        /// Keep this lease alive until interrupted, released or replaced.
        #[arg(long)]
        watch: bool,
    },
    /// Read the accessibility tree or return a delta against a saved tree.
    Observe {
        #[arg(long, conflicts_with = "compact")]
        since: Option<PathBuf>,
        /// Return actionable elements and short-lived references.
        #[arg(long)]
        compact: bool,
    },
    /// Reattach to this active lease and return a fresh compact observation.
    Resume,
    /// Read the observed transitions of the current lease.
    Graph,
    /// Compare a PNG to the current simulator or a second PNG.
    Diff {
        before: PathBuf,
        after: Option<PathBuf>,
        #[command(flatten)]
        options: visual::Options,
    },
    /// Execute a JSON array of up to 64 steps under one lane lock.
    Sequence {
        #[arg(value_name="FILE", value_parser=super::sequence::Sequence::file)]
        steps: super::sequence::Sequence,
    },
    /// Replay a trusted JSONL tap recording against this lane.
    Replay { file: PathBuf },
    /// Install a prebuilt Simulator app.
    Install { app: PathBuf },
    /// Launch a bundle, optionally followed by -- and app arguments.
    Launch {
        /// Allow Device Hub input repair even with a tracked app. Closes running apps.
        #[arg(long, conflicts_with = "no_repair_input")]
        repair_input: bool,
        /// Skip the automatic input check and repair before launch.
        #[arg(long)]
        no_repair_input: bool,
        bundle: String,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Terminate a running app.
    Terminate { bundle: String },
    /// Query the accessibility tree.
    Inspect {
        /// Return screen dimensions and all exact matches for one accessibility identifier.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        id: Option<String>,
    },
    /// Tap normalized X Y or a reference from observe --compact.
    Tap {
        x: TapTarget,
        y: Option<f64>,
        #[arg(skip)]
        raw: bool,
        /// Verify this identifier within ten seconds while holding the lane lock.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        wait_for: Option<String>,
        /// Verify a change in the accessibility tree after dispatch.
        #[arg(long, conflicts_with = "wait_for")]
        wait: bool,
        /// Append confirmed taps to this private JSONL file.
        #[arg(long)]
        record: Option<PathBuf>,
        /// Include changes in actionable identifier counts with the observation.
        #[arg(long, requires = "observe")]
        #[serde(default)]
        changes: bool,
        /// Return a fresh compact observation after input.
        #[arg(long)]
        observe: bool,
    },
    /// Swipe using normalized X1 Y1 X2 Y2.
    Swipe {
        #[arg(num_args = 4, required = true)]
        points: Vec<f64>,
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        observe: bool,
    },
    /// Type printable ASCII text into the focused field.
    Type {
        #[arg(required_unless_present = "stdin", conflicts_with = "stdin")]
        text: Option<String>,
        #[arg(long)]
        stdin: bool,
        #[arg(long)]
        observe: bool,
    },
    /// Tap the center of one enabled, on-screen accessibility element.
    TapId {
        identifier: String,
        /// Verify this identifier within ten seconds while holding the lane lock.
        #[arg(long, value_parser=clap::builder::NonEmptyStringValueParser::new())]
        wait_for: Option<String>,
        /// Verify a change in the accessibility tree after dispatch.
        #[arg(long, conflicts_with = "wait_for")]
        wait: bool,
        /// Append confirmed taps to this private JSONL file.
        #[arg(long)]
        record: Option<PathBuf>,
        /// Include changes in actionable identifier counts with the observation.
        #[arg(long, requires = "observe")]
        #[serde(default)]
        changes: bool,
        /// Return a fresh compact observation after input.
        #[arg(long)]
        observe: bool,
    },
    /// Wait for an accessibility identifier.
    #[command(group(clap::ArgGroup::new("condition").required(true).args(["identifier","stable","changed"])))]
    Wait {
        identifier: Option<String>,
        /// Wait for the identifier to disappear.
        #[arg(long, requires = "identifier", conflicts_with = "enabled")]
        gone: bool,
        /// Wait for a matching enabled element.
        #[arg(long, requires = "identifier")]
        enabled: bool,
        /// Wait for a unique enabled target with an on-screen center.
        #[arg(long,requires="identifier",conflicts_with_all=["enabled","gone"])]
        #[serde(default)]
        actionable: bool,
        /// Wait for an unchanged accessibility tree for 400 ms.
        #[arg(long)]
        stable: bool,
        /// Wait for a different accessibility tree.
        #[arg(long)]
        changed: bool,
        /// Bound the wait in milliseconds (default 10000, maximum 60000).
        #[arg(long,value_parser=clap::value_parser!(u64).range(1..=60000))]
        #[serde(default)]
        timeout_ms: Option<u64>,
        /// Return the matching sample as a compact observation.
        #[arg(long)]
        #[serde(default)]
        observe: bool,
    },
    /// Save a PNG without overwriting existing files.
    Screenshot {
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Delete the device or erase and reboot it for the pool.
    #[command(alias = "down")]
    Release {
        #[arg(long)]
        pool: bool,
    },
    /// Manage private cold simulator copies. Creation restarts the source.
    Checkpoint {
        #[command(subcommand)]
        action: super::checkpoint::Command,
    },
    /// Boot a new, private lane cloned from a checkpoint.
    Fork { checkpoint: String },
    /// Manage clean, prebooted devices.
    Pool {
        #[command(subcommand)]
        action: Pool,
    },
    /// Delete expired lanes and optionally idle pool devices.
    Prune {
        #[arg(long)]
        idle: bool,
    },
    /// Start or reuse the local dashboard and print its private URL.
    #[cfg(feature = "dashboard")]
    // A foreground-only daemon would return a URL that dies on CLI exit.
    #[serde(rename = "DashboardService")]
    Dashboard {
        /// Stop the daemon dashboard without releasing any lanes.
        #[arg(long, conflicts_with_all = ["view_only", "port"])]
        stop: bool,
        /// Allow only device listing and simctl screenshots.
        #[arg(long)]
        view_only: bool,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
}
#[derive(Subcommand, serde::Serialize, serde::Deserialize)]
pub enum Pool {
    /// Ensure at least COUNT clean matching simulators are ready.
    Warm {
        #[arg(default_value_t = 1)]
        count: usize,
        #[command(flatten)]
        spec: Spec,
    },
    /// Delete only idle devices.
    Drain,
}
