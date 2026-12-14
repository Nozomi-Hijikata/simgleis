//! Lane lifetime, concurrency, resource admission and operation execution.
pub mod actors;
pub mod backend;
pub mod capacity;
pub mod lanes;

pub fn failure(error: &anyhow::Error, input: bool) -> serde_json::Value {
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
