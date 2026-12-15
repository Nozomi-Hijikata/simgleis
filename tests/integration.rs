use std::process::Command;

fn run(suite: &str, case: &str) {
    let output = Command::new("bash")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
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
    checkpoints,
    exclusive_device_lock,
    two_worktrees,
    pool,
    resource_admission,
    expiry_and_identity,
    tracked_app_lifetime,
    automatic_cleanup,
    cleanup_guards,
    ephemeral_reuse,
    periodic_expiry,
    host_admission,
    ephemeral_mcp,
);

suite!(
    input,
    session_lifetime,
    session_start_retry,
    idle_session_expires,
    verified_tap,
    agent_session,
    sequence,
    semantic_session,
    mcp_session,
    daemon_session,
    driver_lock,
    daemon_interrupt_wait,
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
suite!(
    dashboard,
    view_only_dashboard,
    dashboard,
    daemon_dashboard,
    expired_dashboard
);

suite!(
    batch,
    parallel,
    synchronized,
    peer_failure,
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

#[test]
fn visual_diff() {
    use std::fs::{self, File};
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    for (name, data) in [("a.png", [0; 8]), ("b.png", [0, 0, 10, 0, 0, 20, 0, 0])] {
        let mut encoder = png::Encoder::new(File::create(dir.join(name)).unwrap(), 2, 2);
        encoder.set_color(png::ColorType::GrayscaleAlpha);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&data)
            .unwrap();
    }
    let diff = |args: &[&str], code: i32| {
        let out = Command::new(env!("CARGO_BIN_EXE_simgleis"))
            .current_dir(&dir)
            .args(["diff", "a.png", "b.png"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        if code == 2 {
            assert!(out.stdout.is_empty());
            return serde_json::Value::Null;
        }
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["passed"], code == 0);
        report
    };
    let report = diff(&["--max-pixels", "2", "--max-ratio", "0.5"], 0);
    assert_eq!(report["maxDelta"], 20);
    assert_eq!(report["meanDelta"], 7.5);
    diff(&["--max-pixels", "1"], 1);
    diff(&["--max-ratio", "0.49"], 1);
    let cropped = diff(
        &[
            "--region", "0,1,2,1", "--ignore", "1,1,1,1", "--ignore", "1,1,1,1",
        ],
        0,
    );
    assert_eq!(cropped["comparedPixels"], 1);
    assert_eq!(cropped["ratio"], 1.0);
    assert_eq!(cropped["bounds"]["y"], 1);
    let rgb = diff(&["--ignore-alpha", "--tolerance", "10"], 0);
    assert_eq!(rgb["maxDelta"], 10);
    assert!(rgb["bounds"].is_null());
    for args in [
        ["--ignore", "0,0,2,2"],
        ["--region", "4294967295,0,2,1"],
        ["--region", "0,0,0,1"],
        ["--max-ratio", "NaN"],
        ["--max-ratio", "1.1"],
    ] {
        diff(&args, 2);
    }
    fs::remove_dir_all(dir).unwrap();
}
