//! Stdio tool server. Each bounded tool invokes the same lane-locked CLI path.
//! Installation accepts Simulator apps under the working directory or Xcode DerivedData.
mod guidance;

use crate::lanes::Selector;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    process::{Command, Stdio},
};

const VERSION: &str = "2025-11-25";
fn tools() -> Vec<Value> {
    let text = json!({"type":"string","minLength":1,"maxLength":4096,"description":"Accessibility identifier, up to 4096 UTF-8 bytes"});
    let wait_for = json!({"type":"string","minLength":1,"maxLength":4096,"description":"Identifier to wait for after the tap, before observing"});
    let point = json!({"type":"number","minimum":0,"maximum":1});
    let definitions = [
        (
            "status",
            "List simulator lanes and capacity.",
            json!({}),
            vec![],
        ),
        (
            "up",
            "Acquire or resume a simulator. May allocate and boot a new device. Check status first.",
            json!({}),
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
            json!({}),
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
            json!({"ref":{"type":"string","pattern":"^@e","maxLength":4096,"description":"Copy the exact ref from a fresh observation"},"waitFor":wait_for}),
            vec!["ref"],
        ),
        (
            "tap_id",
            "Tap one unique accessibility identifier and observe.",
            json!({"id":text,"waitFor":wait_for}),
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
            "Wait up to 10 seconds. Supply id for present, enabled or gone. Omit id for stable or changed.",
            json!({"condition":{"type":"string","enum":["present","enabled","gone","stable","changed"]},"id":text}),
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

fn call(sel: &Selector, params: &Value) -> Result<(bool, String)> {
    let name = params["name"].as_str().context("missing tool")?;
    let spec = tools()
        .into_iter()
        .find(|t| t["name"] == name)
        .context("unknown tool")?;
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);
    let fields = args.as_object().context("arguments must be an object")?;
    for (k, v) in fields {
        let valid = match spec["inputSchema"]["properties"][k]["type"].as_str() {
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
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--json-errors").stdin(Stdio::null());
    if let Some(lane) = args["lane"].as_str().or(sel.lane.as_deref()) {
        ensure!(crate::names::valid_name(lane), "invalid lane");
        cmd.arg(format!("--lane={lane}"));
    }
    if let Some(agent) = &sel.agent {
        cmd.arg(format!("--agent={agent}"));
    }
    let mut stdin = None;
    match name {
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
            cmd.arg("install").arg(app);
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
            cmd.arg("launch");
            match args["inputRepair"].as_str().unwrap_or("auto") {
                "auto" => {}
                "skip" => {
                    cmd.arg("--no-repair-input");
                }
                "allowRestart" => {
                    cmd.arg("--repair-input");
                }
                _ => bail!("invalid inputRepair"),
            }
            cmd.arg(bundle);
            if let Some(values) = args["args"].as_array() {
                cmd.arg("--").args(values.iter().filter_map(Value::as_str));
            }
        }
        "observe" => {
            cmd.args(["observe", "--compact"]);
        }
        "tap" | "tap_id" => {
            let reference = name == "tap";
            let target = value(if reference { "ref" } else { "id" })?;
            if reference {
                ensure!(target.starts_with("@e"), "expected a reference");
            }
            cmd.args([if reference { "tap" } else { "tap-id" }, "--observe"]);
            if let Some(id) = args["waitFor"].as_str() {
                cmd.arg(format!("--wait-for={id}"));
            }
            cmd.args(["--", target]);
        }
        "type" => {
            let s = value("text")?;
            ensure!(
                s.len() <= 1024 && s.bytes().all(|c| (32..=126).contains(&c)),
                "expected printable ASCII"
            );
            stdin = Some(s);
            cmd.args(["type", "--stdin", "--observe"])
                .stdin(Stdio::piped());
        }
        "swipe" => {
            cmd.args(["swipe", "--observe"]);
            for k in ["x", "y", "toX", "toY"] {
                cmd.arg(args[k].as_f64().context("missing coordinate")?.to_string());
            }
        }
        "wait" => {
            cmd.arg("wait");
            match value("condition")? {
                mode @ ("stable" | "changed") => {
                    ensure!(!fields.contains_key("id"), "unexpected id");
                    cmd.arg(format!("--{mode}"));
                }
                mode @ ("present" | "enabled" | "gone") => {
                    if mode != "present" {
                        cmd.arg(format!("--{mode}"));
                    }
                    cmd.args(["--", value("id")?]);
                }
                _ => bail!("invalid condition"),
            }
        }
        "resume" | "graph" | "up" | "status" | "renew" => {
            cmd.arg(name);
        }
        _ => bail!("unknown tool"),
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let Some(s) = stdin {
        let written = child
            .stdin
            .take()
            .context("missing input pipe")?
            .write_all(s.as_bytes());
        if let Err(err) = written {
            let _ = child.wait();
            return Err(err.into());
        }
    }
    let out = child.wait_with_output()?;
    let failed = !out.status.success();
    let data = if failed { out.stderr } else { out.stdout };
    let text = String::from_utf8_lossy(&data).trim().to_owned();
    if !failed && matches!(name, "install" | "launch") {
        let mut result = json!({"ok":true});
        if name == "launch" {
            result["bundle"] = args["bundle"].clone();
        }
        return Ok((false, result.to_string()));
    }
    Ok((
        failed,
        if text.is_empty() {
            json!({"ok":!failed}).to_string()
        } else {
            text
        },
    ))
}

fn request(sel: &Selector, msg: Value, version: &mut Option<&'static str>) -> Option<Value> {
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
        "tools/call" => {
            let (failed, text) = match call(sel, p) {
                Ok(v) => v,
                Err(e) => return Some(error(-32602, &e.to_string())),
            };
            let mut result = json!({"isError":failed,"content":[{"type":"text","text":text}]});
            if matches!(*version, Some("2025-06-18" | VERSION))
                && let Ok(object @ Value::Object(_)) = serde_json::from_str(&text)
            {
                result["structuredContent"] = object;
            }
            result
        }
        _ => return Some(error(-32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub fn serve(sel: Selector) -> Result<()> {
    let mut version = None;
    for line in io::stdin().lock().lines() {
        let response = match serde_json::from_str(&line?) {
            Ok(msg) => request(&sel, msg, &mut version),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(body) = response {
            writeln!(io::stdout().lock(), "{body}")?;
        }
    }
    Ok(())
}
