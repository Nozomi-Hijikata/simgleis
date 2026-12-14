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
use bytes::{Buf, BytesMut};
use http_body_util::{BodyExt, Empty};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::{
    net::TcpStream,
    time::{Duration, timeout},
};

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
        let body = timeout(Duration::from_secs(5), stream(&source)).await??;
        let (tx, frames) = watch::channel(Bytes::new());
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
    mut body: hyper::body::Incoming,
    tx: watch::Sender<Bytes>,
) -> Result<()> {
    let mut buffer = Frames::default();
    let mut last = tokio::time::Instant::now();
    loop {
        tokio::select! {
            biased;
            _ = tx.closed() => break,
            changed=leases.changed()=>{changed?;ensure!(source.matches(&leases.borrow_and_update(),&owner),"inactive lease");},
            chunk = body.frame() => {
                let Some(chunk) = chunk else { break };
                if let Ok(data) = chunk?.into_data() {
                    buffer.data.extend_from_slice(&data);
                    while let Some(jpeg) = buffer.pop()? {
                        // A periodic identical frame distinguishes an idle screen from a dead feed.
                        if last.elapsed() >= Duration::from_millis(500) || *tx.borrow() != jpeg {
                            tx.send_replace(jpeg);
                            last = tokio::time::Instant::now();
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

async fn stream(source: &LiveSource) -> Result<hyper::body::Incoming> {
    let port = source.port;
    let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(tcp)).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let req = hyper::Request::get(format!("/helper/{}/stream.mjpeg", source.id))
        .header(header::HOST, format!("127.0.0.1:{port}"))
        .body(Empty::<Bytes>::new())?;
    let resp = sender.send_request(req).await?;
    ensure!(
        resp.status() == StatusCode::OK
            && resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("multipart/x-mixed-replace")),
        "unexpected stream response"
    );
    Ok(resp.into_body())
}

#[derive(Default)]
struct Frames {
    data: BytesMut,
    size: Option<usize>,
}
impl Frames {
    fn pop(&mut self) -> Result<Option<Bytes>> {
        if self.size.is_none() {
            let Some(end) = self.data.windows(4).position(|s| s == b"\r\n\r\n") else {
                ensure!(self.data.len() <= 1024, "oversized part header");
                return Ok(None);
            };
            ensure!(end <= 1024, "oversized part header");
            let header = std::str::from_utf8(&self.data[..end])?;
            let size = header
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length:"))
                .context("missing frame size")?
                .trim()
                .parse::<usize>()?;
            ensure!((4..=12 * 1024 * 1024).contains(&size), "invalid frame size");
            self.size = Some(size);
            self.data.advance(end + 4);
        }
        let size = self.size.unwrap();
        if self.data.len() < size {
            return Ok(None);
        }
        let part = &self.data[..size];
        ensure!(
            part.starts_with(&[255, 216]) && part.ends_with(&[255, 217]),
            "invalid JPEG"
        );
        self.size = None;
        Ok(Some(self.data.split_to(size).freeze()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_and_combined_frames() {
        let mut f = Frames::default();
        let part = b"\r\n--frame\r\nContent-Length: 4\r\n\r\n\xff\xd8\xff\xd9";
        for byte in &part[..part.len() - 1] {
            f.data.extend_from_slice(&[*byte]);
            assert!(f.pop().unwrap().is_none());
        }
        f.data.extend_from_slice(&[217]);
        f.data.extend_from_slice(part);
        for _ in 0..2 {
            assert_eq!(f.pop().unwrap().unwrap().len(), 4);
        }
        f.data
            .extend_from_slice(b"Content-Length: 999999999\r\n\r\n");
        assert!(f.pop().is_err());
    }
}
