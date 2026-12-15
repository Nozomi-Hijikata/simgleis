use super::*;

fn owner(path: &str, agent: &str) -> Owner {
    Owner {
        worktree: path.into(),
        agent: agent.into(),
    }
}

fn entry() -> Entry {
    Entry {
        retention: Retention::Standard,
        idle_since: None,
        suspended: false,
        cleanup_pending: false,
        checkpoint: false,
        app: None,
        key: "key".into(),
        name: "buyer".into(),
        udid: Some("id".into()),
        device: "phone".into(),
        runtime: "ios".into(),
        owner: owner("/a", "alice"),
        phase: Phase::Ready,
        lease: "generation".into(),
        ttl: 60,
        expires: u64::MAX,
        shared: false,
    }
}

#[test]
fn derived_name_is_stable_and_scoped_to_agent_and_worktree() {
    let sel = Selector {
        lane: None,
        agent: None,
        on_error: None,
    };
    let default = owner("/a", "alice").name(&sel).unwrap();
    assert!(valid_name(&default));
    assert_eq!(default, owner("/a", "alice").name(&sel).unwrap());
    assert_ne!(default, owner("/b", "alice").name(&sel).unwrap());
    assert_ne!(default, owner("/a", "bob").name(&sel).unwrap());
}

#[test]
fn explicit_lane_names_are_validated() {
    let user = owner("/a", "alice");
    let name = |s: &str| {
        user.name(&Selector {
            lane: Some(s.into()),
            agent: None,
            on_error: None,
        })
    };
    assert_eq!(name("buyer-1").unwrap(), "buyer-1");
    assert!(name("../buyer").is_err());
}

#[test]
fn private_access_requires_both_owner_fields() {
    let lane = entry();
    assert!(lane.allowed(&lane.owner));
    assert!(!lane.allowed(&owner("/a", "bob")));
    assert!(!lane.allowed(&owner("/b", "alice")));
}

#[test]
fn sharing_only_grants_access_to_ready_devices() {
    let mut lane = entry();
    lane.shared = true;
    let guest = owner("/a", "bob");
    assert!(lane.allowed(&guest));
    for phase in [
        Phase::Preparing,
        Phase::Recycling,
        Phase::Deleting,
        Phase::Idle,
    ] {
        lane.phase = phase;
        assert!(!lane.allowed(&guest));
        assert!(!lane.allowed(&lane.owner));
    }
}

#[test]
fn expired_lease_disables_control_even_for_owner() {
    let mut lane = entry();
    lane.expires = 0;
    lane.shared = true;
    let view = lane.view(&lane.owner);
    assert_eq!(view["state"], "expired");
    assert_eq!(view["prunable"], true);
    assert!(!lane.prunable(&owner("/b", "alice")));
    assert!(!lane.prunable(&owner("/a", "bob")));
    lane.checkpoint = true;
    assert!(!lane.prunable(&lane.owner));
    assert_eq!(view["controllable"], false);
}

#[test]
fn idle_pool_member_has_no_visible_owner_or_expiry() {
    let mut lane = entry();
    lane.phase = Phase::Idle;
    lane.expires = 0;
    let view = lane.view(&lane.owner);
    assert!(view["owner"].is_null());
    assert_eq!(view["state"], "idle");
}

fn device() -> Value {
    json!({"udid":"id","name":"simgleis-live-key","state":"Booted"})
}

#[test]
fn match_device_across_runtimes() {
    let all = json!({"devices":{"older":[],"current":[device()]}});
    assert_eq!(entry().verify_in(&all).unwrap().as_deref(), Some("Booted"));
}

#[test]
fn unrelated_device_is_ignored() {
    let all = json!({"devices":{"ios":[{"udid":"other","name":"Developer"}]}});
    assert_eq!(entry().verify_in(&all).unwrap(), None);
}

#[test]
fn partial_identity_match_is_an_error() {
    for field in ["name", "udid"] {
        let mut d = device();
        d[field] = json!("changed");
        assert!(entry().verify_in(&json!({"devices":{"ios":[d]}})).is_err());
    }
}

#[test]
fn reject_duplicate_device_across_runtimes() {
    assert!(
        entry()
            .verify_in(&json!({"devices":{"older":[device()],"current":[device()]}}))
            .is_err()
    );
}

#[test]
fn malformed_inventory_does_not_imply_missing_device() {
    for all in [
        json!({}),
        json!({"devices":{"ios":{}}}),
        json!({"devices":{"ios":[{}]}}),
    ] {
        assert!(entry().verify_in(&all).is_err());
    }
}
