use super::*;
use serde_json::{Value, json};

fn fixture() -> Value {
    json!({
        "version":1, "deviceType":"iPhone-17", "runtime":"iOS-26.0",
        "bundleId":"dev.example.App", "app":"Demo.app",
        "lanes":[{"name":"buyer","steps":[{"screenshot":"home"}]}]
    })
}

fn validate(value: Value) -> Result<Plan> {
    serde_json::from_value::<Plan>(value)?.validate(Path::new("/plans"))
}

fn rejects(value: Value, reason: &str) {
    let err = validate(value).err().expect("invalid plan accepted");
    assert!(err.to_string().contains(reason), "{err}");
}

#[test]
fn resolve_relative_paths_and_preserve_absolute_paths() {
    let mut p = fixture();
    p["slimProfile"] = json!("profiles/a.json");
    p["requires"] = json!(["location"]);
    let plan = validate(p.clone()).unwrap();
    assert_eq!(plan.app, Path::new("/plans/Demo.app"));
    assert_eq!(
        plan.slim_profile.unwrap(),
        Path::new("/plans/profiles/a.json")
    );
    p["app"] = json!("/build/Demo.app");
    assert_eq!(validate(p).unwrap().app, Path::new("/build/Demo.app"));
}

#[test]
fn reject_unsupported_version() {
    let mut p = fixture();
    p["version"] = json!(2);
    rejects(p, "expected version 1");
}

#[test]
fn reject_unknown_fields_instead_of_ignoring_typos() {
    let mut p = fixture();
    p["lanes"][0]["launchArg"] = json!([]);
    rejects(p, "unknown field");
}

#[test]
fn reject_empty_batch() {
    let mut p = fixture();
    p["lanes"] = json!([]);
    rejects(p, "empty plan");
}

#[test]
fn validate_all_external_identifiers() {
    for key in ["deviceType", "runtime", "bundleId"] {
        for value in ["", "--other", "a b", "a/b"] {
            let mut p = fixture();
            p[key] = json!(value);
            rejects(p, "invalid identifier");
        }
    }
}

#[test]
fn require_app_bundle() {
    let mut p = fixture();
    p["app"] = json!("Demo.ipa");
    rejects(p, "expected an .app");
}

#[test]
fn reject_duplicate_lanes() {
    let mut p = fixture();
    let lane = p["lanes"][0].clone();
    p["lanes"].as_array_mut().unwrap().push(lane);
    rejects(p, "duplicate lane");
}

#[test]
fn allow_same_filename_across_distinct_lanes() {
    let mut p = fixture();
    let lane = p["lanes"][0].clone();
    p["lanes"].as_array_mut().unwrap().push(lane);
    p["lanes"][1]["name"] = json!("seller");
    assert_eq!(validate(p).unwrap().lanes.len(), 2);
}

#[test]
fn prevent_screenshot_overwrites_and_path_traversal() {
    for name in ["home", "../outside"] {
        let mut p = fixture();
        p["lanes"][0]["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"screenshot":name}));
        rejects(p, "invalid or duplicate screenshot");
    }
}

#[test]
fn require_at_least_one_step() {
    let mut p = fixture();
    p["lanes"][0]["steps"] = json!([]);
    rejects(p, "no steps");
}

#[test]
fn reject_nul_in_process_arguments() {
    let mut p = fixture();
    p["lanes"][0]["launchArgs"] = json!(["bad\0arg"]);
    rejects(p, "invalid launch argument");
}

#[test]
fn reject_blank_accessibility_target() {
    let mut p = fixture();
    p["lanes"][0]["steps"][0] = json!({"waitFor":" \t"});
    rejects(p, "missing accessibility identifier");
}

#[test]
fn tap_bounds_include_edges() {
    for point in [[0., 1.], [1., 0.], [-0.01, 0.5], [0.5, 1.01]] {
        let mut p = fixture();
        p["lanes"][0]["steps"][0] = json!({"tap":point});
        if point[0] < 0. || point[1] > 1. {
            rejects(p, "tap coordinates")
        } else {
            assert!(validate(p).unwrap().lanes[0].input())
        }
    }
}

#[test]
fn screenshots_alone_do_not_require_input() {
    let mut plan = validate(fixture()).unwrap();
    assert!(!plan.lanes[0].input());
    plan.lanes[0].steps.push(Step::WaitFor("cart".into()));
    assert!(plan.lanes[0].input());
}

#[test]
fn services_need_a_profile() {
    let mut p = fixture();
    p["requires"] = json!(["location"]);
    rejects(p, "requires needs slimProfile");
}

#[test]
fn reject_empty_profile_path() {
    let mut p = fixture();
    p["slimProfile"] = json!("");
    rejects(p, "empty slimProfile");
}

#[test]
fn validate_service_names() {
    let mut p = fixture();
    p["slimProfile"] = json!("profile.json");
    p["requires"] = json!(["--help"]);
    rejects(p, "invalid service name");
}

#[test]
fn validate_dependencies_before_admission() {
    let pair = |a: Value, b: Value| {
        let mut p = fixture();
        p["lanes"] = json!([{"name":"a","steps":a},{"name":"b","steps":b}]);
        p
    };
    rejects(
        pair(json!([{"await":"missing"}]), json!([{"screenshot":"b"}])),
        "unknown signal",
    );
    rejects(
        pair(json!([{"signal":"x"}]), json!([{"signal":"x"}])),
        "duplicate signal",
    );
    rejects(
        pair(
            json!([{"await":"b"},{"signal":"a"}]),
            json!([{"await":"a"},{"signal":"b"}]),
        ),
        "cyclic",
    );
    rejects(
        pair(
            json!([{"barrier":"x"},{"barrier":"y"}]),
            json!([{"barrier":"y"},{"barrier":"x"}]),
        ),
        "cyclic",
    );
    rejects(
        pair(json!([{"barrier":"x"}]), json!([{"signal":"a"}])),
        "at least two",
    );
    rejects(
        pair(
            json!([{"barrier":"x"},{"barrier":"x"}]),
            json!([{"barrier":"x"}]),
        ),
        "repeated barrier",
    );
    let mut p = pair(
        json!([{"signal":"go"},{"barrier":"end"}]),
        json!([{"await":"go"},{"barrier":"end"}]),
    );
    assert!(
        validate(p.clone())
            .unwrap()
            .lanes
            .iter()
            .all(|l| l.synchronized() && !l.input())
    );
    p["syncTimeoutMs"] = json!(0);
    rejects(p, "syncTimeoutMs");
}
