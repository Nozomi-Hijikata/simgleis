//! One authenticated video subscription per visible lane. Neither the
//! dashboard token nor the helper endpoint is exposed in the stream URL.
use super::*;
use crate::lanes::{LiveSource, live_source};
use anyhow::{Context, ensure};
use axum::{
    body::Bytes,
    extract::{
        WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
};
use tokio::time::{Duration, timeout};
#[derive(Deserialize)]
struct Subscription {
    token: String,
    name: String,
    lease: String,
}

pub(super) async fn open(
    State(app): State<App>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    lane: Option<axum::extract::Path<String>>,
) -> Response {
    if app.view_only || !app.local(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |mut socket| async move {
            let mut abort = app.abort.clone();
            tokio::select! {
                _ = abort.changed() => {},
                _ = subscribe(&app, &mut socket,lane.map(|l|l.0)) => {},
            }
            let _ = socket.send(Message::Close(None)).await;
        })
}

async fn subscribe(app: &App, socket: &mut WebSocket, lane: Option<String>) -> Result<()> {
    let msg = timeout(Duration::from_secs(5), socket.recv())
        .await?
        .context("closed")??;
    let sub: Subscription = serde_json::from_str(msg.to_text()?)?;
    ensure!(
        lane.is_none_or(|name| name == sub.name) && sub.token == app.token,
        "invalid subscription"
    );
    let slot = app.feeds.slot(sub.name.clone(), sub.lease.clone()).await;
    let name = sub.name.clone();
    let feed = app
        .reg
        .measure(
            &name,
            "dashboard",
            Some("live-connect"),
            slot.get_or_try_init(|| Feed::start(app, sub)),
        )
        .await?;
    ensure!(
        feed.source.current(&app.reg, &app.owner).await,
        "inactive lease"
    );
    let mut frames = feed.frames.clone();
    let mut ready = true;
    let mut pending = !frames.borrow().is_empty();
    loop {
        if ready && pending {
            // Never hold a watch borrow across a slow WebSocket write.
            frames.has_changed()?;
            let frame = frames.borrow_and_update().clone();
            timeout(Duration::from_secs(2), socket.send(Message::Binary(frame))).await??;
            ready = false;
            pending = false;
        }
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Text(t))) if t == "next" => ready = true,
                _ => break,
            },
            changed = frames.changed() => {
                changed?;
                pending = true;
            }
        }
    }
    Ok(())
}

// Only connected subscribers retain a slot. Concurrent opens for one lease
// share startup without serializing unrelated devices behind the helper.
type Slot = tokio::sync::OnceCell<Feed>;
type Slots = std::collections::HashMap<(String, String), std::sync::Weak<Slot>>;

#[derive(Default)]
pub(super) struct Feeds(tokio::sync::Mutex<Slots>);

impl Feeds {
    async fn slot(&self, name: String, lease: String) -> Arc<Slot> {
        let mut slots = self.0.lock().await;
        slots.retain(|_, v| v.strong_count() > 0);
        let weak = slots.entry((name, lease)).or_default();
        if let Some(slot) = weak.upgrade() {
            return slot;
        }
        let slot = Arc::new(Slot::new());
        *weak = Arc::downgrade(&slot);
        slot
    }
}

struct Feed {
    source: Arc<LiveSource>,
    frames: watch::Receiver<Bytes>,
}

impl Feed {
    async fn start(app: &App, sub: Subscription) -> Result<Self> {
        let source =
            Arc::new(live_source(&app.reg, &app.owner, &sub.name, &sub.lease, &app.screens).await?);
        let mut body = source.frames.subscribe(source.port, &source.id);
        let (tx, frames) = watch::channel(body.borrow_and_update().jpeg.clone());
        tokio::spawn(publish(
            app.leases.subscribe(),
            app.owner.clone(),
            source.clone(),
            body,
            tx,
        ));
        Ok(Self { source, frames })
    }
}

async fn publish(
    mut leases: watch::Receiver<Vec<crate::lanes::Entry>>,
    owner: Owner,
    source: Arc<LiveSource>,
    mut body: watch::Receiver<crate::driver::video::Frame>,
    tx: watch::Sender<Bytes>,
) -> Result<()> {
    loop {
        tokio::select! {
            biased;
            _ = tx.closed() => break,
            changed = leases.changed() => {
                changed?;
                ensure!(source.matches(&leases.borrow_and_update(), &owner), "inactive lease");
            },
            changed = body.changed() => {
                changed?;
                tx.send_replace(body.borrow_and_update().jpeg.clone());
            }
        }
    }
    Ok(())
}
