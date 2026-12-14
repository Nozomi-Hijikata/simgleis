//! One control channel per tab. Never queue a second gesture behind a slow one.
use super::*;
use crate::{
    lanes::{Action, web_action},
    protocol::Command,
};
use anyhow::{Context, ensure};
use axum::extract::{
    WebSocketUpgrade,
    ws::{Message, WebSocket},
};
use serde_json::{Value, json};
use std::collections::HashSet;
use tokio::{
    task::JoinSet,
    time::{Duration, interval, timeout},
};

pub(super) fn monitor(
    reg: Registry,
    owner: Owner,
    mut abort: watch::Receiver<bool>,
    leases: watch::Sender<Vec<crate::lanes::Entry>>,
) -> watch::Sender<Value> {
    let (tx, _) = watch::channel(Value::Null);
    let sender = tx.clone();
    tokio::spawn(async move {
        let mut ticker = interval(Duration::from_millis(250));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut ticks = 0;
        let mut events = reg.events.subscribe();
        loop {
            tokio::select! {
                _ = abort.changed() => break,
                _ = ticker.tick() => {},
                _ = events.changed() => ticks = 0,
            }
            // One read per tick for all active video feeds. An unavailable
            // registry invalidates every feed until the next subscription.
            if leases.receiver_count() > 0 {
                leases.send_replace(reg.entries().await.unwrap_or_default());
            }
            ticks = (ticks + 1) % 8;
            if ticks != 1 || sender.receiver_count() == 0 {
                continue;
            }
            if let Ok(lanes) = reg.lane_views(&owner).await {
                sender.send_if_modified(|old| {
                    if *old == lanes {
                        false
                    } else {
                        *old = lanes;
                        true
                    }
                });
            }
        }
    });
    tx
}

pub(super) async fn open(
    State(app): State<App>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !app.local(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(8192)
        .max_frame_size(8192)
        .on_upgrade(move |mut socket| async move {
            let mut abort = app.abort.clone();
            tokio::select! {
                _ = abort.changed() => {},
                _ = session(app, &mut socket) => {}
            }
        })
}

async fn send(ws: &mut WebSocket, data: Value) -> Result<()> {
    timeout(
        Duration::from_secs(3),
        ws.send(Message::Text(data.to_string().into())),
    )
    .await??;
    Ok(())
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn action(cmd: Command) -> (String, String, Action) {
    match cmd {
        Command::Tap(p) => (
            p.lane,
            p.lease,
            Action::Tap {
                x: p.x.into(),
                y: Some(p.y),
                observe: false,
                raw: p.raw,
                wait_for: None,
                wait: false,
                record: None,
            },
        ),
        Command::Swipe {
            lane,
            lease,
            from,
            to,
            raw,
        } => (
            lane,
            lease,
            Action::Swipe {
                points: [from, to].concat(),
                raw,
                observe: false,
            },
        ),
        Command::Type { lane, lease, text } => (
            lane,
            lease,
            Action::Type {
                text: Some(text),
                stdin: false,
                observe: false,
            },
        ),
    }
}

async fn session(app: App, ws: &mut WebSocket) -> Result<()> {
    let first = timeout(Duration::from_secs(5), ws.recv())
        .await?
        .context("closed")??;
    let auth: Value = serde_json::from_str(first.to_text()?)?;
    ensure!(
        auth["jsonrpc"] == "2.0"
            && auth["method"] == "session.open"
            && auth["params"]["token"] == app.token,
        "invalid session"
    );
    let mut updates = app.updates.subscribe();
    send(
        ws,
        json!({"jsonrpc":"2.0","id":auth["id"],"result":{"viewOnly":app.view_only}}),
    )
    .await?;
    let mut session = Session::default();
    loop {
        tokio::select! {
            changed = updates.changed() => {
                changed?;
                send(ws, json!({"jsonrpc":"2.0","method":"lane.updated","params":{}})).await?;
            }
            Some(result) = session.jobs.join_next(), if !session.jobs.is_empty() => {
                let (lane, reply) = result?;
                session.active.remove(&lane);
                send(ws,reply).await?;
            }
            message = ws.recv() => {
                let Some(message) = message else { break };
                let Message::Text(text) = message? else { break };
                if let Some(reply) = session.dispatch(&app,&text) {
                    send(ws,reply).await?;
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Session {
    jobs: JoinSet<(String, Value)>,
    active: HashSet<String>,
    last_id: u64,
}

impl Session {
    // Immediate replies cover heartbeats and rejected requests. Device work
    // runs independently so a cold helper never blocks another lane's ACK.
    fn dispatch(&mut self, app: &App, text: &str) -> Option<Value> {
        let Ok(Value::Object(mut fields)) = serde_json::from_str(text) else {
            return Some(error(&Value::Null, -32700, "Invalid JSON"));
        };
        let id = fields.remove("id").unwrap_or_default();
        let Some(seq) = id.as_u64().filter(|n| {
            *n > self.last_id && fields.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
        }) else {
            return Some(error(&id, -32600, "Expected increasing request ID"));
        };
        self.last_id = seq;
        fields.remove("jsonrpc");
        if fields.get("method").and_then(Value::as_str) == Some("session.ping") {
            return Some(json!({"jsonrpc":"2.0","id":id,"result":{}}));
        }
        if app.view_only {
            return Some(error(&id, -32001, "View only"));
        }
        let Ok(command) = serde_json::from_value::<Command>(Value::Object(fields)) else {
            return Some(error(&id, -32602, "Invalid input command"));
        };
        let (name, lease, op) = action(command);
        if self.active.len() >= 16 || !self.active.insert(name.clone()) {
            return Some(error(&id, -32002, "Lane busy"));
        }
        let app = app.clone();
        self.jobs.spawn(async move {
            let started = std::time::Instant::now();
            let result = app
                .reg
                .measure(
                    &name,
                    "dashboard",
                    op.label(),
                    web_action(&app.reg, &app.owner, &name, &lease, op, &app.screens),
                )
                .await;
            let reply = match result {
                Ok(_) => {
                    let dispatch_ms = started.elapsed().as_secs_f64() * 1000.;
                    json!({"jsonrpc":"2.0","id":id,"result":{"dispatchMs":dispatch_ms}})
                }
                Err(e) => error(&id, -32000, &format!("{e:#}")),
            };
            (name, reply)
        });
        None
    }
}
