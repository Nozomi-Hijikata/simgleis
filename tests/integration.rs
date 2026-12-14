use std::process::Command;

fn run(suite: &str, case: &str) {
    let output = Command::new("bash")
        .args([
            "tests/integration/run.sh",
            env!("CARGO_BIN_EXE_simgleis"),
            suite,
            case,
        ])
        .output()
        .expect("launch Bash integration test");
    assert!(
        output.status.success(),
        "{suite}::{case} exited with {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// Each function runs in its own sandbox and can be selected with a Cargo filter.
macro_rules! suite {
    ($module:ident, $($case:ident),+ $(,)?) => {
        mod $module {
            $(
                #[test]
                fn $case() {
                    super::run(stringify!($module), stringify!($case));
                }
            )+
        }
    };
}

suite!(
    lanes,
    persistent,
    exclusive_device_lock,
    two_worktrees,
    pool,
    resource_admission,
    expiry_and_identity,
);

suite!(
    input,
    helper_lifetime,
    helper_port_retry,
    idle_helper_expires,
    verified_tap,
    agent_session,
    semantic_session,
    mcp_session,
    daemon_session,
    daemon_start_race,
    mcp_cancel,
    mcp_observe_barrier,
    mcp_app_lifecycle,
    mcp_discovery,
    recording_safety,
    observe_change,
    renew_watch,
    element_tap,
);

suite!(registry, migrate_registry, telemetry);

#[cfg(feature = "dashboard")]
suite!(dashboard, view_only_dashboard, dashboard, daemon_dashboard);

suite!(
    batch,
    parallel,
    bounded_screenshot_only,
    preflight,
    slim_profile,
    wrong_target,
    uncertain_tap,
    recovery,
    cancel,
);

#[cfg(feature = "dashboard")]
suite!(demo, demo_lifecycle, plan_generation);

#[cfg(not(feature = "dashboard"))]
suite!(demo, plan_generation);

#[cfg(not(feature = "dashboard"))]
#[test]
fn cli_only_help() {
    let output = Command::new(env!("CARGO_BIN_EXE_simgleis"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("tap") && !help.contains("dashboard"));
}
