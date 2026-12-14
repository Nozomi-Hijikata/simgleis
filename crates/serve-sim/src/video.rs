use driver::video::Frame;
// Latest frame per helper. Video is only a wake-up hint for AX readers.
use anyhow::{Context, Result, ensure};
use bytes::{Buf, Bytes, BytesMut};
use http_body_util::{BodyExt, Empty};
use hyper::{StatusCode, client::conn::http1, header};
use hyper_util::rt::TokioIo;
use std::sync::{Arc, Mutex, Weak};
use tokio::{
    net::TcpStream,
    sync::watch,
    time::{Duration, Instant, timeout},
};

#[derive(Clone, Default)]
pub struct Video(Arc<Mutex<Weak<watch::Sender<Frame>>>>);
impl Video {
    pub fn subscribe(&self, port: u16, id: &str) -> watch::Receiver<Frame> {
        let mut slot = self.0.lock().unwrap();
        if let Some(tx) = slot.upgrade() {
            // Subscribe before checking. A sender with no other readers may already be shutting down.
            let rx = tx.subscribe();
            if tx.receiver_count() > 1 {
                return rx;
            }
        }
        let (tx, rx) = watch::channel(Frame::default());
        let tx = Arc::new(tx);
        *slot = Arc::downgrade(&tx);
        let id = id.to_owned();
        tokio::spawn(async move {
            tokio::select! {
                _ = tx.closed() => {},
                _ = pump(&tx, port, &id) => {},
            }
        });
        rx
    }
}

async fn pump(tx: &watch::Sender<Frame>, port: u16, id: &str) -> Result<()> {
    let mut body = timeout(Duration::from_secs(5), stream(port, id)).await??;
    let mut buffer = Frames::default();
    let mut last = Instant::now();
    let mut sequence = 0;
    while let Some(chunk) = body.frame().await {
        if let Ok(data) = chunk?.into_data() {
            buffer.data.extend_from_slice(&data);
            while let Some(jpeg) = buffer.pop()? {
                if tx.borrow().jpeg != jpeg {
                    sequence += 1;
                } else if last.elapsed() < Duration::from_millis(500) {
                    continue;
                }
                // Keep idle dashboards alive without waking AX on heartbeats.
                tx.send_replace(Frame { jpeg, sequence });
                last = Instant::now();
            }
        }
    }
    Ok(())
}

async fn stream(port: u16, id: &str) -> Result<hyper::body::Incoming> {
    let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(tcp)).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let req = hyper::Request::get(format!("/helper/{}/stream.mjpeg", id))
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
