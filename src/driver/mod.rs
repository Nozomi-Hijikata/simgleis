mod helper;
mod input;
use anyhow::{Context, Result, ensure};
pub(crate) use helper::{Helper, center, element_center};
pub use input::Input;
use std::{process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
    time::timeout,
};

pub const NORMAL: Duration = Duration::from_secs(30);

// Every invocation owns a new process group, including the Node helper's children.
pub struct Group(Child);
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
    if tool == "serve-sim" {
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("SERVE_SIM_") {
                cmd.env_remove(name);
            }
        }
        cmd.env("SERVE_SIM_CONTROL", "0");
    }
    cmd
}

pub async fn run(tool: &str, args: &[&str], limit: Duration) -> Result<String> {
    let action = args.first().copied().unwrap_or("");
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

pub async fn sim(args: &[&str]) -> Result<String> {
    let limit = if args.first() == Some(&"bootstatus") {
        Duration::from_secs(120)
    } else {
        NORMAL
    };
    run("xcrun", &[&["simctl"][..], args].concat(), limit).await
}
