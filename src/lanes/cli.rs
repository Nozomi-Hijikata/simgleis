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
#[derive(Args, Default)]
pub struct Spec {
    #[arg(long)]
    pub(super) device: Option<String>,
    #[arg(long)]
    pub(super) runtime: Option<String>,
}
#[derive(Subcommand)]
pub enum Action {
    /// Acquire or resume a background simulator.
    #[command(alias = "acquire")]
    Up {
        #[command(flatten)]
        spec: Spec,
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
    },
    /// Export recent operations as Chrome Trace Event JSON.
    Trace {
        #[arg(long, default_value_t=1000, value_parser=clap::value_parser!(u32).range(1..=10000))]
        limit: u32,
    },
    /// Extend the current lease.
    Renew {
        /// Keep this lease alive until interrupted, released or replaced.
        #[arg(long)]
        watch: bool,
    },
    /// Read the accessibility tree or return a delta against a saved tree.
    Observe {
        #[arg(long)]
        since: Option<PathBuf>,
    },
    /// Replay a trusted JSONL tap recording against this lane.
    Replay { file: PathBuf },
    /// Install a prebuilt Simulator app.
    Install { app: PathBuf },
    /// Launch a bundle, optionally followed by -- and app arguments.
    Launch {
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
    /// Tap normalized coordinates on the current device.
    Tap {
        x: f64,
        y: f64,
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
    },
    #[cfg(feature = "dashboard")]
    #[command(skip)]
    Swipe {
        from: [f64; 2],
        to: [f64; 2],
        raw: bool,
    },
    #[cfg(feature = "dashboard")]
    #[command(skip)]
    Type { text: String },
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
    },
    /// Wait for an accessibility identifier.
    #[command(group(clap::ArgGroup::new("condition").required(true).args(["identifier","stable","changed"])))]
    Wait {
        identifier: Option<String>,
        /// Wait for an unchanged accessibility tree for 400 ms.
        #[arg(long)]
        stable: bool,
        /// Wait for a different accessibility tree.
        #[arg(long)]
        changed: bool,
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
    /// Serve the local dashboard without opening a window.
    #[cfg(feature = "dashboard")]
    Dashboard {
        /// Allow only device listing and simctl screenshots.
        #[arg(long)]
        view_only: bool,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
}
#[derive(Subcommand)]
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
