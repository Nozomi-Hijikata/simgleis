//! Stdio tool server. Typed tools share the lane dispatcher with the CLI.
//! Installation accepts Simulator apps under the working directory or Xcode DerivedData.
mod guidance;
pub mod guide;

use anyhow::{Context, Result, bail, ensure};
use runtime::{
    actors::Actors,
    lanes::{Action, Owner, OwnerExt, Registry, Selector, dispatch},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    rc::{Rc, Weak},
};
use tokio::sync::{OnceCell, mpsc, watch};
const VERSION: &str = "2025-11-25";
fn tools() -> &'static [Value] {
    static TOOLS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(build_tools)
}
fn build_tools() -> Vec<Value> {
    let text = json!({"type":"string","minLength":1,"maxLength":4096,"description":"Accessibility identifier, up to 4096 UTF-8 bytes"});
    let wait_for = json!({"type":"string","minLength":1,"maxLength":4096,"description":"Identifier to wait for after the tap, before observing"});
    let wait_changed = json!({"type":"boolean","description":"Wait for any AX change after one tap. Mutually exclusive with waitFor."});
    let point = json!({"type":"number","minimum":0,"maximum":1});
    let step = |key: &str, value: Value| json!({"type":"object","required":[key],"additionalProperties":false,"properties":{(key):value}});
    let steps = json!({"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":[
        step("tapId",text.clone()),step("waitFor",text.clone()),
        step("tap",json!({"type":"array","items":point,"minItems":2,"maxItems":2})),
        step("swipe",json!({"type":"array","items":point,"minItems":4,"maxItems":4})),
        step("type",json!({"type":"string","pattern":"^[ -~]+$","maxLength":1024})),
        step("observe",json!({"const":true}))
    ]}});
    let definitions = [
        (
            "sequence",
            "Run ordered steps under one lock. Optional observe:true must be last. Stops at first error without rollback or retry.",
            json!({"steps":steps}),
            vec!["steps"],
        ),
        (
            "status",
            "List simulator lanes and capacity.",
            json!({}),
            vec![],
        ),
        (
            "up",
            "Acquire or resume a simulator. May allocate and boot a new device. Check status first.",
            json!({"retention":{"type":"string","enum":["ephemeral","persistent"],"description":"Ephemeral lanes return to the pool on session close or expiry. Persistent lanes retain data after expiry."},"device":{"type":"string","minLength":1,"maxLength":4096,"description":"Exact simulator device type identifier"},"runtime":{"type":"string","minLength":1,"maxLength":4096,"description":"Exact iOS runtime identifier"},"ttlSeconds":{"type":"integer","minimum":1,"maximum":u32::MAX,"description":"Lease duration in seconds. New lanes default to 3600."}}),
            vec![],
        ),
        (
            "install",
            "Install a trusted prebuilt Simulator .app in the server directory or Xcode DerivedData.",
            json!({"app":{"type":"string","minLength":1,"maxLength":4096,"description":"Local .app directory path"}}),
            vec!["app"],
        ),
        (
            "launch",
            "Launch an installed bundle. Auto repairs blocked input if no app is tracked. Repair closes running apps. Ask before using allowRestart.",
            json!({"bundle":{"type":"string","pattern":"^[A-Za-z0-9][A-Za-z0-9.-]{0,254}$"},"args":{"type":"array","maxItems":64,"items":{"type":"string","maxLength":1024}},"inputRepair":{"type":"string","enum":["auto","skip","allowRestart"]}}),
            vec!["bundle"],
        ),
        (
            "resume",
            "Reattach to an active lease with a fresh observation and transitions.",
            json!({}),
            vec![],
        ),
        ("renew", "Extend the current lease.", json!({}), vec![]),
        (
            "observe",
            "Return a compact list of enabled, on-screen elements.",
            json!({"query":{"type":"string","minLength":1,"maxLength":4096,"description":"Case-insensitive substring of compact ID, label, role or type. Omit ifState when searching."},"ifState":{"type":"string","pattern":"^[0-9a-f]{16}$","description":"Pass a previous state to receive only state and unchanged=true on a match."}}),
            vec![],
        ),
        (
            "graph",
            "List observed state transitions.",
            json!({}),
            vec![],
        ),
        (
            "tap",
            "Tap a fresh element reference and observe. Prefer waitFor for a known result.",
            json!({"ref":{"type":"string","pattern":"^@e","maxLength":4096,"description":"Copy the exact ref from a fresh observation"},"waitFor":wait_for,"waitChanged":wait_changed,"changes":{"type":"boolean","description":"Include added and removed actionable IDs with counts."}}),
            vec!["ref"],
        ),
        (
            "tap_id",
            "Tap one unique accessibility identifier and observe.",
            json!({"id":text,"waitFor":wait_for,"waitChanged":wait_changed,"changes":{"type":"boolean","description":"Include added and removed actionable IDs with counts."}}),
            vec!["id"],
        ),
        (
            "swipe",
            "Swipe from (x,y) to (toX,toY) and observe. Top left is (0,0), bottom right is (1,1).",
            json!({"x":point,"y":point,"toX":point,"toY":point}),
            vec!["x", "y", "toX", "toY"],
        ),
        (
            "type",
            "Type printable ASCII in the focused field and observe.",
            json!({"text":{"type":"string","minLength":1,"maxLength":1024,"pattern":"^[ -~]+$","description":"Printable ASCII for the focused field. Avoid secrets."}}),
            vec!["text"],
        ),
        (
            "wait",
            "Wait up to timeoutMs (default 10000). Supply id for present, enabled, actionable or gone. Omit id for stable or changed.",
            json!({"timeoutMs":{"type":"integer","minimum":1,"maximum":60000},"condition":{"type":"string","enum":["present","enabled","actionable","gone","stable","changed"]},"id":text,"observe":{"type":"boolean","description":"Return the matching compact observation in the same call"}}),
            vec!["condition"],
        ),
    ];
    definitions.into_iter().map(|(name,description,mut properties,required)| {
        if name != "status" {
            properties["lane"] = json!({
                "type":"string","pattern":"^[a-z][a-z0-9_-]{0,47}$",
                "description":"Override the server lane for this call. Omit to use the configured lane."
            });
        }
        json!({
            "name":name, "description":description,
            "inputSchema":{
                "type":"object","properties":properties,
                "required":required,"additionalProperties":false
            }
        })
    }).collect()
}

fn parse(params: &Value) -> Result<Action> {
    let name = params["name"].as_str().context("missing tool")?;
    let spec = tools()
        .iter()
        .find(|t| t["name"] == name)
        .context("unknown tool")?;
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);
    let fields = args.as_object().context("arguments must be an object")?;
    for (k, v) in fields {
        let valid = match spec["inputSchema"]["properties"][k]["type"].as_str() {
            Some("integer") => {
                let schema = &spec["inputSchema"]["properties"][k];
                v.as_u64().is_some_and(|n| {
                    n >= schema["minimum"].as_u64().unwrap_or(0)
                        && n <= schema["maximum"].as_u64().unwrap_or(u64::MAX)
                })
            }
            Some("boolean") => v.is_boolean(),
            Some("array") if k == "steps" => v.is_array(),
            Some("array") => v.as_array().is_some_and(|a| {
                a.len() <= 64
                    && a.iter().all(|item| {
                        item.as_str()
                            .is_some_and(|s| s.len() <= 1024 && !s.contains('\0'))
                    })
            }),
            Some("number") => v.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
            Some("string") => v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 4096),
            _ => false,
        };
        ensure!(valid, "invalid argument {k}");
    }
    let value = |key: &str| args[key].as_str().with_context(|| format!("missing {key}"));
    if let Some(lane) = args["lane"].as_str() {
        ensure!(protocol::valid_name(lane), "invalid lane");
    }
    if let Some(policy) = args.get("retention") {
        ensure!(
            policy == "ephemeral" || policy == "persistent",
            "invalid retention"
        );
    }
    let expected = || args["waitFor"].as_str().map(str::to_owned);
    let wait_changed = args["waitChanged"].as_bool().unwrap_or(false);
    ensure!(
        !wait_changed || !fields.contains_key("waitFor"),
        "choose waitChanged or waitFor"
    );
    Ok(match name {
        "install" => {
            let app = std::path::Path::new(value("app")?)
                .canonicalize()
                .context("app directory not found")?;
            let derived = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .and_then(|home| {
                    home.join("Library/Developer/Xcode/DerivedData")
                        .canonicalize()
                        .ok()
                });
            ensure!(
                app.is_dir()
                    && app.extension().is_some_and(|ext| ext == "app")
                    && (app.starts_with(std::env::current_dir()?.canonicalize()?)
                        || derived.is_some_and(|dir| app.starts_with(dir))),
                "expected a .app under the server directory or Xcode DerivedData"
            );
            Action::Install { app }
        }
        "launch" => {
            let bundle = value("bundle")?;
            ensure!(
                bundle.len() <= 255
                    && bundle.as_bytes()[0].is_ascii_alphanumeric()
                    && bundle
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
                "invalid bundle identifier"
            );
            let repair = args["inputRepair"].as_str().unwrap_or("auto");
            ensure!(
                matches!(repair, "auto" | "skip" | "allowRestart"),
                "invalid inputRepair"
            );
            Action::Launch {
                bundle: bundle.to_string(),
                args: args["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                repair_input: repair == "allowRestart",
                no_repair_input: repair == "skip",
            }
        }
        "sequence" => Action::Sequence {
            steps: runtime::lanes::sequence::Sequence::parse(args["steps"].clone())?,
        },
        "status" => Action::Status,
        "graph" => Action::Graph,
        "renew" => Action::Renew { watch: false },
        "up" => Action::Up {
            spec: runtime::lanes::Spec {
                device: args["device"].as_str().map(str::to_owned),
                runtime: args["runtime"].as_str().map(str::to_owned),
            },
            ttl: args["ttlSeconds"]
                .as_u64()
                .and_then(std::num::NonZeroU64::new),
            ephemeral: args["retention"] == "ephemeral",
            persistent: args["retention"] == "persistent",
            share: false,
            private: false,
        },
        "resume" => Action::Resume,
        "observe" => {
            if let Some(q) = args["query"].as_str() {
                ensure!(
                    !q.trim().is_empty() && !fields.contains_key("ifState"),
                    "use a nonblank query without ifState"
                );
            }
            if let Some(state) = args["ifState"].as_str() {
                ensure!(
                    state.len() == 16
                        && state
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                    "invalid ifState"
                );
            }
            Action::Observe {
                since: None,
                compact: true,
            }
        }
        "tap_id" => Action::TapId {
            identifier: value("id")?.into(),
            wait_for: expected(),
            wait: wait_changed,
            changes: args["changes"].as_bool().unwrap_or(false),
            record: None,
            observe: true,
        },
        "tap" => {
            let target = value("ref")?;
            ensure!(target.starts_with("@e"), "expected a reference");
            Action::Tap {
                x: target.parse().map_err(anyhow::Error::msg)?,
                y: None,
                raw: false,
                wait_for: expected(),
                wait: wait_changed,
                changes: args["changes"].as_bool().unwrap_or(false),
                record: None,
                observe: true,
            }
        }
        "type" => {
            let s = value("text")?;
            ensure!(
                s.len() <= 1024 && s.bytes().all(|c| (32..=126).contains(&c)),
                "expected printable ASCII"
            );
            Action::Type {
                text: Some(s.into()),
                stdin: false,
                observe: true,
            }
        }
        "swipe" => Action::Swipe {
            points: ["x", "y", "toX", "toY"]
                .iter()
                .map(|k| args[k].as_f64().context("missing coordinate"))
                .collect::<Result<_>>()?,
            raw: false,
            observe: true,
        },
        "wait" => {
            let mode = value("condition")?;
            let identifier = match mode {
                "present" | "enabled" | "actionable" | "gone" => Some(value("id")?.into()),
                "stable" | "changed" => {
                    ensure!(!fields.contains_key("id"), "unexpected id");
                    None
                }
                _ => bail!("invalid condition"),
            };
            Action::Wait {
                identifier,
                gone: mode == "gone",
                enabled: mode == "enabled",
                actionable: mode == "actionable",
                stable: mode == "stable",
                changed: mode == "changed",
                timeout_ms: args["timeoutMs"].as_u64(),
                observe: args["observe"].as_bool().unwrap_or(false),
            }
        }
        _ => bail!("unknown tool"),
    })
}

fn request(msg: Value, version: &mut Option<&'static str>) -> Option<Value> {
    let id = msg["id"].clone();
    let error = |code: i64, message: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
    if msg["jsonrpc"] != "2.0" || !msg["method"].is_string() {
        return Some(error(-32600, "Invalid Request"));
    }
    msg.get("id")?;
    let p = &msg["params"];
    let result = match msg["method"].as_str()? {
        "initialize" => {
            let negotiated = match p["protocolVersion"].as_str() {
                Some("2024-11-05") => "2024-11-05",
                Some("2025-03-26") => "2025-03-26",
                Some("2025-06-18") => "2025-06-18",
                _ => VERSION,
            };
            *version = Some(negotiated);
            json!({"protocolVersion":negotiated,"instructions":guidance::INSTRUCTIONS,"capabilities":{"tools":{},"resources":{},"prompts":{}},"serverInfo":{"name":"simgleis","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if version.is_none() => return Some(error(-32002, "Initialize first")),
        "resources/list" => guidance::list(),
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read" => {
            let Some(uri) = p["uri"].as_str() else {
                return Some(error(-32602, "Missing resource URI"));
            };
            let Some(resource) = guidance::read(uri) else {
                return Some(error(-32002, "Resource not found"));
            };
            resource
        }
        "prompts/list" => guidance::prompts(),
        "prompts/get" => {
            let Some(prompt) = guidance::prompt(p) else {
                return Some(error(-32602, "Unknown prompt or invalid arguments"));
            };
            prompt
        }
        "tools/list" => json!({"tools":tools()}),
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

struct Session {
    owner: Owner,
    registry: OnceCell<Registry>,
    ephemeral: std::cell::RefCell<HashMap<String, String>>,
}
impl Session {
    async fn call(
        &self,
        lane: &str,
        action: Action,
        cancel: watch::Receiver<bool>,
    ) -> Result<String> {
        ensure!(!*cancel.borrow(), "request cancelled");
        let bundle = if let Action::Launch { bundle, .. } = &action {
            Some(bundle.clone())
        } else {
            None
        };
        let temporary = matches!(
            action,
            Action::Up {
                ephemeral: true,
                ..
            }
        );
        let can_cancel = matches!(
            action,
            Action::Wait { .. } | Action::Observe { .. } | Action::Status | Action::Graph
        );
        let run = async {
            if daemon::enabled(&action) {
                return daemon::call(self.owner.clone(), lane, action, cancel.clone(), true).await;
            }
            let reg = self.registry.get_or_try_init(Registry::open).await?;
            dispatch::run(
                reg,
                self.owner.clone(),
                lane,
                action,
                cancel.clone(),
                None,
                "mcp",
            )
            .await
        };
        let mut stop = cancel.clone();
        let text = tokio::select! {
            value=run=>value?,
            _=stop.changed(),if can_cancel=>bail!("request cancelled"),
        };
        if temporary {
            let result: Value = serde_json::from_str(&text)?;
            self.ephemeral.borrow_mut().insert(
                lane.into(),
                result["lease"].as_str().context("missing lease")?.into(),
            );
        }
        if let Some(bundle) = bundle {
            return Ok(json!({"ok":true,"bundle":bundle}).to_string());
        }
        Ok(if text.is_empty() {
            json!({"ok":true}).to_string()
        } else {
            text
        })
    }
}

fn tool_reply(
    id: Value,
    version: &str,
    input: bool,
    out: Result<String>,
    if_state: Option<&str>,
    query: Option<&str>,
) -> Value {
    let failed = out.is_err();
    let mut text = out.unwrap_or_else(|e| runtime::failure(&e, input).to_string());
    let structured = matches!(version, "2025-06-18" | VERSION);
    let mut object = None;
    if (structured || if_state.is_some() || query.is_some())
        && let Ok(mut value @ Value::Object(_)) = serde_json::from_str(&text)
    {
        // Shape each reply after coalescing. Other callers may need the full list.
        if !failed
            && let Some(state) = if_state
            && value["state"] == state
        {
            value = json!({"state":state,"unchanged":true});
            text = value.to_string();
        }
        if !failed
            && let Some(query) = query
            && let Some(items) = value["elements"].as_array_mut()
        {
            let total = items.len();
            let needle = query.trim().to_lowercase();
            let mut scratch = String::new();
            items.retain(|item| {
                ["id", "label", "role", "type"].iter().any(|key| {
                    item[*key].as_str().is_some_and(|s| {
                        if !s.is_ascii() {
                            return s.to_lowercase().contains(&needle);
                        }
                        if s.len() < needle.len() {
                            return false;
                        }
                        scratch.clear();
                        scratch.push_str(s);
                        scratch.make_ascii_lowercase();
                        scratch.contains(&needle)
                    })
                })
            });
            value["totalElements"] = json!(total);
            text = value.to_string();
        }
        object = Some(value);
    }
    let mut result = json!({"isError":failed,"content":[{"type":"text"}]});
    result["content"][0]["text"] = Value::String(text);
    if structured && let Some(value) = object {
        result["structuredContent"] = value;
    }
    let mut response = json!({"jsonrpc":"2.0","id":id});
    response["result"] = result;
    response
}

fn emit(msg: Value) -> Result<()> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    serde_json::to_writer(&mut stdout, &msg)?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

pub async fn serve(sel: Selector, mut abort: watch::Receiver<bool>) -> Result<()> {
    // Never block the executor on an idle client's stdin.
    let (tx, mut lines) = mpsc::channel(32);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let mut version = None;
    let mut session = None;
    // Share only overlapping compact reads in one session. Any other command is a barrier.
    let mut observations: HashMap<String, Weak<OnceCell<String>>> = HashMap::new();
    let actors = Actors::default();
    let mut pending = HashMap::<Value, watch::Sender<bool>>::new();
    let mut tasks = tokio::task::JoinSet::<(Value, Value)>::new();
    let mut eof = false;
    while !eof || !tasks.is_empty() {
        let line = tokio::select! {
            _ = abort.changed() => break,
            Some(out) = tasks.join_next(), if !tasks.is_empty() => {
                let (id, body) = out?;
                if let Some(cancel) = pending.remove(&id) && !*cancel.borrow() {
                    emit(body)?;
                }
                continue;
            }
            line = lines.recv(), if !eof => line,
        };
        let Some(line) = line else {
            eof = true;
            continue;
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line?) else {
            emit(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            )?;
            continue;
        };
        if msg["jsonrpc"] == "2.0"
            && msg["method"] == "notifications/cancelled"
            && msg.get("id").is_none()
        {
            if let Some(cancel) = pending.get(&msg["params"]["requestId"]) {
                cancel.send_replace(true);
            }
            continue;
        }
        if version.is_none()
            || msg["jsonrpc"] != "2.0"
            || msg["method"] != "tools/call"
            || msg.get("id").is_none()
        {
            if let Some(reply) = request(msg, &mut version) {
                emit(reply)?;
            }
            continue;
        }
        let id = msg["id"].clone();
        let error = |code: i64, message: String| {
            emit(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
        };
        if pending.contains_key(&id) || pending.len() >= 64 {
            error(
                -32000,
                "duplicate ID or too many outstanding requests".into(),
            )?;
            continue;
        }
        let p = &msg["params"];
        let action = match parse(p) {
            Ok(a) => a,
            Err(e) => {
                error(-32602, e.to_string())?;
                continue;
            }
        };
        if session.is_none() {
            session = Some(Rc::new(Session {
                owner: Owner::current(&sel)?,
                registry: OnceCell::new(),
                ephemeral: Default::default(),
            }));
        }
        let state = session.as_ref().unwrap().clone();
        let lane = match p["arguments"]["lane"].as_str() {
            Some(name) => name.to_owned(),
            None => state.owner.name(&sel)?,
        };
        let input = matches!(
            action,
            Action::Sequence { .. }
                | Action::Tap { .. }
                | Action::TapId { .. }
                | Action::Swipe { .. }
                | Action::Type { .. }
        );
        let (tx, rx) = watch::channel(false);
        let route = if matches!(action, Action::Status | Action::Wait { .. }) {
            format!("#{id}")
        } else {
            lane.clone()
        };
        observations.retain(|_, slot| slot.strong_count() > 0);
        let previous = observations.remove(&lane);
        let observation = matches!(action, Action::Observe { .. }).then(|| {
            let slot = previous
                .and_then(|v| v.upgrade())
                .filter(|v| v.get().is_none())
                .unwrap_or_default();
            observations.insert(lane.clone(), Rc::downgrade(&slot));
            slot
        });
        let work = actors.enqueue(&route, async move {
            let call = state.call(&lane, action, rx);
            match observation {
                Some(slot) => {
                    slot.get_or_try_init(|| call).await?;
                    // Only overlapping readers need a copy of the compact snapshot.
                    Ok(match Rc::try_unwrap(slot) {
                        Ok(cell) => cell.into_inner().expect("initialized observation"),
                        Err(shared) => shared.get().expect("initialized observation").clone(),
                    })
                }
                None => call.await,
            }
        });
        let query = p["arguments"]["query"].as_str().map(str::to_owned);
        let if_state = p["arguments"]["ifState"].as_str().map(str::to_owned);
        let protocol = version.unwrap();
        pending.insert(id.clone(), tx);
        tasks.spawn_local(async move {
            let out = match work {
                Ok(response) => response.await,
                Err(e) => Err(e),
            };
            let body = tool_reply(
                id.clone(),
                protocol,
                input,
                out,
                if_state.as_deref(),
                query.as_deref(),
            );
            (id, body)
        });
    }
    if let Some(session) = session {
        let leases = session.ephemeral.take();
        if !leases.is_empty() {
            let registry = session.registry.get_or_try_init(Registry::open).await?;
            for (name, lease) in leases {
                if let Err(error) = registry
                    .finish_ephemeral(&session.owner, &name, &lease)
                    .await
                {
                    eprintln!("ephemeral cleanup for {name}: {error:#}");
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn filtered_reply_preserves_unicode_matching_and_original_references() {
    let response = tool_reply(
        json!(1),
        VERSION,
        false,
        Ok(
            json!({"elements":[{"label":"One"},{"label":"ÉCOLE","ref":"@e2-x"},{"id":"ECOLE"}]})
                .to_string(),
        ),
        None,
        Some("école"),
    );
    let result = &response["result"];
    let parsed: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(parsed, result["structuredContent"]);
    assert_eq!(parsed["totalElements"], 3);
    assert_eq!(parsed["elements"], json!([{"label":"ÉCOLE","ref":"@e2-x"}]));
}
