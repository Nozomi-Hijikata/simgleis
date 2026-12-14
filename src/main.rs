mod actors;
mod atomic;
mod batch;
mod capacity;
mod daemon;
#[cfg(feature = "dashboard")]
mod dashboard;
mod driver;
mod guide;
mod lanes;
mod mcp;
mod names;
mod protocol;

use anyhow::Result;
use batch::Plan;
use clap::{Parser, Subcommand};
use std::{num::NonZeroUsize, path::PathBuf, process::ExitCode};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Emit machine-readable command errors on stderr.
    #[arg(long, global = true)]
    json_errors: bool,
    #[command(flatten)]
    selector: lanes::Selector,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Serve agent tools over newline-delimited JSON-RPC on stdin/stdout.
    Mcp,
    /// Manage the shared local lane runtime.
    Daemon {
        #[command(subcommand)]
        command: daemon::Command,
    },
    /// Read embedded setup, verification and recovery guides offline.
    Guide { topic: Option<guide::Guide> },
    #[command(hide = true, name = "__helper")]
    Supervisor { key: String, lease: String },
    #[command(flatten)]
    Interactive(lanes::Action),
    /// Validate a plan without requiring Xcode or an app build.
    Check { plan: PathBuf },
    /// Run a plan on disposable iOS simulators.
    Run {
        plan: PathBuf,
        #[arg(short, long, default_value = "2")]
        jobs: NonZeroUsize,
        #[arg(short, long, default_value = "runs")]
        output: PathBuf,
    },
    /// Retry cleanup using an existing run's device journal.
    Cleanup { run_dir: PathBuf },
}

async fn dispatch(
    action: Action,
    selector: lanes::Selector,
    abort: watch::Receiver<bool>,
) -> Result<bool> {
    match action {
        Action::Daemon { command } => daemon::manage(command, abort).await,
        Action::Guide { topic } => {
            guide::show(topic);
            Ok(true)
        }
        Action::Mcp => {
            mcp::serve(selector, abort).await?;
            Ok(true)
        }
        Action::Supervisor { key, lease } => lanes::warm::supervise(key, lease, abort).await,
        Action::Interactive(action) => lanes::dispatch(action, selector, abort).await,
        Action::Check { plan } => {
            let plan = Plan::load(&plan)?;
            println!("Valid plan: {} lane(s)", plan.lanes.len());
            Ok(true)
        }
        Action::Run { plan, jobs, output } => {
            let p = Plan::load(&plan)?;
            batch::preflight(&p).await?;
            batch::schedule(p, jobs.get(), &output, abort).await
        }
        Action::Cleanup { run_dir } => batch::recover(&run_dir).await,
    }
}

fn main() -> ExitCode {
    let cli=Cli::try_parse().unwrap_or_else(|error|{
        if error.use_stderr() && std::env::args_os().take_while(|a|a!="--").any(|a|a=="--json-errors"){
            eprintln!("{}",serde_json::json!({"code":"invalid_arguments","message":error.to_string(),"next":"help","mayHaveApplied":false}));
            std::process::exit(2)
        }
        error.exit()
    });
    // Parallel batches, the daemon and HTTP servers use a worker pool. Single
    // commands and per-device supervisors drive one lane at a time.
    let mut builder = match cli.command {
        Action::Run { .. }
        | Action::Daemon {
            command: daemon::Command::Serve,
        } => tokio::runtime::Builder::new_multi_thread(),
        #[cfg(feature = "dashboard")]
        Action::Interactive(lanes::Action::Dashboard { .. }) => {
            tokio::runtime::Builder::new_multi_thread()
        }
        _ => tokio::runtime::Builder::new_current_thread(),
    };
    match builder.enable_all().build() {
        Ok(runtime) => tokio::task::LocalSet::new().block_on(&runtime, run(cli)),
        Err(error) => {
            eprintln!("error: could not start runtime: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> ExitCode {
    let (tx, abort) = watch::channel(false);
    let mut interrupt = signal(SignalKind::interrupt()).expect("register SIGINT");
    let mut terminate = signal(SignalKind::terminate()).expect("register SIGTERM");
    tokio::spawn(async move {
        tokio::select! {_=interrupt.recv()=>{},_=terminate.recv()=>{}}
        eprintln!("Stopping. Disposable workers will clean up.");
        tx.send_replace(true);
    });
    let input = matches!(
        &cli.command,
        Action::Interactive(
            lanes::Action::Tap { .. }
                | lanes::Action::TapId { .. }
                | lanes::Action::Swipe { .. }
                | lanes::Action::Type { .. }
                | lanes::Action::Sequence { .. }
                | lanes::Action::Replay { .. }
        )
    );
    let result = dispatch(cli.command, cli.selector, abort.clone()).await;
    let code = match result {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            if cli.json_errors {
                eprintln!("{}", failure(&e, input));
            } else {
                eprintln!("error: {e:#}");
            }
            2
        }
    };
    ExitCode::from(if *abort.borrow() { 130 } else { code })
}

fn failure(error: &anyhow::Error, input: bool) -> serde_json::Value {
    let message = format!("{error:#}");
    let (code, next, uncertain) = if message.starts_with("input repair required") {
        ("input_repair_required", "confirm_restart", false)
    } else if message.starts_with("stale reference") {
        ("stale_reference", "observe", false)
    } else if message.starts_with("lane busy") {
        ("lane_busy", "wait", false)
    } else if message.starts_with("lease expired")
        || message.starts_with("lane not found")
        || message.starts_with("inactive or replaced")
    {
        ("inactive_lease", "up", false)
    } else if message.contains("timed out") || message.contains("wait_timeout") {
        ("timeout", "observe", input)
    } else if message.starts_with("no matching")
        || message.starts_with("ambiguous accessibility")
        || message.starts_with("element is disabled")
    {
        ("target_unavailable", "observe", false)
    } else if input {
        ("input_unconfirmed", "observe", true)
    } else {
        ("operation_failed", "inspect", false)
    };
    serde_json::json!({"code":code,"message":message,"next":next,"mayHaveApplied":uncertain})
}
