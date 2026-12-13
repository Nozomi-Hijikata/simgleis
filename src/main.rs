mod plan;
mod process;
mod runner;
mod store;

use anyhow::Result;
use clap::{Parser, Subcommand};
use plan::Plan;
use std::{num::NonZeroUsize, path::PathBuf, process::ExitCode};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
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

async fn dispatch(action: Action, abort: watch::Receiver<bool>) -> Result<bool> {
    match action {
        Action::Check { plan } => {
            let plan = Plan::load(&plan)?;
            println!("Valid plan: {} lane(s)", plan.lanes.len());
            Ok(true)
        }
        Action::Run { plan, jobs, output } => {
            let p = Plan::load(&plan)?;
            runner::preflight(&p).await?;
            runner::schedule(p, jobs.get(), &output, abort).await
        }
        Action::Cleanup { run_dir } => store::recover(&run_dir).await,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let (tx, abort) = watch::channel(false);
    let mut interrupt = signal(SignalKind::interrupt()).expect("register SIGINT");
    let mut terminate = signal(SignalKind::terminate()).expect("register SIGTERM");
    tokio::spawn(async move {
        tokio::select! {_=interrupt.recv()=>{},_=terminate.recv()=>{}}
        eprintln!("Stopping workers and cleaning up...");
        tx.send_replace(true);
    });
    let result = dispatch(cli.command, abort.clone()).await;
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
