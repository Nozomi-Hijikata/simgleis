mod atomic;
mod batch;
mod capacity;
#[cfg(feature = "dashboard")]
mod dashboard;
mod driver;
mod lanes;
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
    #[command(flatten)]
    selector: lanes::Selector,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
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
    let cli = Cli::parse();
    // Only parallel batches and HTTP servers need a worker pool. Single
    // commands and per-device supervisors drive one lane at a time.
    let mut builder = match cli.command {
        Action::Run { .. } => tokio::runtime::Builder::new_multi_thread(),
        #[cfg(feature = "dashboard")]
        Action::Interactive(lanes::Action::Dashboard { .. }) => {
            tokio::runtime::Builder::new_multi_thread()
        }
        _ => tokio::runtime::Builder::new_current_thread(),
    };
    match builder.enable_all().build() {
        Ok(runtime) => runtime.block_on(run(cli)),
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
    let result = dispatch(cli.command, cli.selector, abort.clone()).await;
    let code = match result {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("error: {e:#}");
            2
        }
    };
    ExitCode::from(if *abort.borrow() { 130 } else { code })
}
