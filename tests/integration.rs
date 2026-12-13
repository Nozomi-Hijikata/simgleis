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
    idle_helper_expires,
    verified_tap,
    element_tap,
);

suite!(registry, migrate_registry, telemetry);

suite!(dashboard, view_only_dashboard, dashboard);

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

suite!(demo, demo_lifecycle, plan_generation);
