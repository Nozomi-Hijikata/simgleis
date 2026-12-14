//! One HTTP connection per helper lifetime. Each read requests a fresh tree.
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    Request,
    body::Bytes,
    client::conn::http1::{self, SendRequest},
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use std::sync::Arc;
use tokio::{net::TcpStream, sync::Mutex};

type Sender = SendRequest<Empty<Bytes>>;
#[derive(Clone, Default)]
pub struct Ax(Arc<Mutex<Option<Sender>>>);

impl Ax {
    pub async fn read(&self, port: u16, device: &str) -> Result<Value> {
        let mut slot = self.0.lock().await;
        // Take the sender out so cancellation never leaves a half-read response.
        let make_request = || {
            Request::get(format!("/helper/{device}/ax"))
                .header("Host", format!("127.0.0.1:{port}"))
                .body(Empty::new())
        };
        // An idle keep-alive connection can close between readiness and a GET.
        // Reconnect once for a read. This path never dispatches input.
        let mut cached = slot.take();
        let (sender, response) = loop {
            let reuse = cached.is_some();
            let mut sender = if let Some(mut s) = cached.take() {
                if s.ready().await.is_err() {
                    continue;
                }
                s
            } else {
                let stream = TcpStream::connect(("127.0.0.1", port)).await?;
                stream.set_nodelay(true)?;
                let (sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
                tokio::spawn(async move {
                    let _ = connection.await;
                });
                sender
            };
            match sender.send_request(make_request()?).await {
                Err(_) if reuse => continue,
                response => break (sender, response.context("AX request failed")?),
            }
        };
        ensure!(
            response.status().is_success(),
            "AX endpoint returned {}",
            response.status()
        );
        let bytes = Limited::new(response.into_body(), 8 * 1024 * 1024)
            .collect()
            .await
            .map_err(|e| anyhow::anyhow!("AX body: {e}"))?
            .to_bytes();
        *slot = Some(sender);
        driver::normalize(serde_json::from_slice(&bytes)?)
    }
}
