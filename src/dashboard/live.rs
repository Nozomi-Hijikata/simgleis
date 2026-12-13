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
use http_body_util::{BodyExt, Empty};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::{
    net::TcpStream,
    time::{Duration, interval, timeout},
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
) -> Response {
    if app.view_only
        || headers
            .get(header::HOST)
            .is_none_or(|h| h != app.host.as_str())
        || headers
            .get(header::ORIGIN)
            .is_none_or(|h| h != format!("http://{}", app.host).as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |mut socket| async move {
            let mut abort = app.abort.clone();
            tokio::select! {
                _ = abort.changed() => {},
                _ = subscribe(&app, &mut socket) => {},
            }
            let _ = socket.send(Message::Close(None)).await;
        })
}

async fn subscribe(app: &App, socket: &mut WebSocket) -> Result<()> {
    let msg = timeout(Duration::from_secs(5), socket.recv())
        .await?
        .context("closed")??;
    let sub: Subscription = serde_json::from_str(msg.to_text()?)?;
    ensure!(sub.token == app.token, "invalid subscription");
    let source = live_source(&app.reg, &app.owner, &sub.name, &sub.lease).await?;
    let mut body = timeout(Duration::from_secs(5), stream(&source)).await??;
    let mut poll = interval(Duration::from_millis(250));
    let mut buffer = Frames::default();
    let mut ready = true;
    let mut latest = None;
    loop {
        tokio::select! {
            _ = poll.tick() => ensure!(source.current(&app.reg, &app.owner), "inactive lease"),
            message = socket.recv() => match message {
                Some(Ok(Message::Text(t))) if t == "next" => ready = true,
                _ => break,
            },
            chunk = body.frame() => {
                let Some(chunk) = chunk else { break };
                if let Ok(data) = chunk?.into_data() {
                    buffer.data.extend_from_slice(&data);
                    // Continue draining the helper while the browser decodes.
                    while let Some(jpeg) = buffer.pop()? {
                        latest = Some(jpeg);
                    }
                }
            }
        }
        if ready && let Some(jpeg) = latest.take() {
            timeout(Duration::from_secs(2), socket.send(Message::Binary(jpeg))).await??;
            ready = false;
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
    data: Vec<u8>,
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
            self.data.drain(..end + 4);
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
        let jpeg = Bytes::copy_from_slice(part);
        self.data.drain(..size);
        self.size = None;
        Ok(Some(jpeg))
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
            f.data.push(*byte);
            assert!(f.pop().unwrap().is_none());
        }
        f.data.push(217);
        f.data.extend_from_slice(part);
        for _ in 0..2 {
            assert_eq!(f.pop().unwrap().unwrap().len(), 4);
        }
        f.data
            .extend_from_slice(b"Content-Length: 999999999\r\n\r\n");
        assert!(f.pop().is_err());
    }
}
