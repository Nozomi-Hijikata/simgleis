//! Simulator lifecycle, input preparation and external command timeouts.

use anyhow::{Context, Result, ensure};
use driver::NORMAL;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
    time::timeout,
};

// Every invocation owns a new process group, including any subprocesses.
struct Group(Child);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0.id() {
            // SAFETY: the unreaped child is the leader of this private group.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}

fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

pub async fn run(tool: &str, args: &[&str], limit: Duration) -> Result<String> {
    let action = args.first().copied().unwrap_or("");
    // Include only the simctl verb in diagnostics. Later arguments can
    // contain launch parameters or text supplied by the caller.
    let action = if tool == "xcrun" && action == "simctl" {
        format!("simctl {}", args.get(1).copied().unwrap_or(""))
    } else {
        action.to_string()
    };
    let mut child = Group(
        command(tool)
            .args(args)
            .spawn()
            .with_context(|| format!("cannot start {tool}"))?,
    );
    let mut stdout = child.0.stdout.take().unwrap();
    let mut stderr = child.0.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (status, _, _) = timeout(limit, async {
        tokio::try_join!(
            child.0.wait(),
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err)
        )
    })
    .await
    .with_context(|| format!("{tool} {action} timed out"))??;
    ensure!(
        status.success(),
        "{tool} {action} {status}: {}",
        String::from_utf8_lossy(&err).trim()
    );
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

pub async fn simctl(args: &[&str]) -> Result<String> {
    let limit = if matches!(args.first(), Some(&"bootstatus" | &"clone" | &"install")) {
        Duration::from_secs(120)
    } else {
        NORMAL
    };
    run("xcrun", &[&["simctl"][..], args].concat(), limit).await
}

// Device Hub can disconnect legacy input. Check before launch, never replay a gesture.
pub async fn prepare_input(id: &str, allow_restart: bool) -> Result<bool> {
    const FLAG: &str = "com.apple.coredevice.dtuhidd.active";
    let args = ["simctl", "spawn", id, "notifyutil", "-g", FLAG];
    let probe = || run("xcrun", &args, Duration::from_secs(5));
    let blocked = format!("{FLAG} 1");
    if probe().await.as_deref().ok() != Some(blocked.as_str()) {
        return Ok(false);
    }
    ensure!(
        allow_restart,
        "input repair required. Relaunch with --repair-input only if restarting SpringBoard and closing running apps is acceptable"
    );
    simctl(&["spawn", id, "notifyutil", "-s", FLAG, "0"]).await?;
    simctl(&[
        "spawn",
        id,
        "launchctl",
        "kickstart",
        "-k",
        "system/com.apple.backboardd",
    ])
    .await?;
    simctl(&["bootstatus", id]).await?;
    ensure!(
        probe().await? == format!("{FLAG} 0"),
        "input repair could not be verified before launch"
    );
    Ok(true)
}
