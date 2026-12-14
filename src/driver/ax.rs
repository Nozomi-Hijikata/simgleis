//! One HTTP connection per helper lifetime. Each read requests a fresh tree.
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    Request,
    body::Bytes,
    client::conn::http1::{self, SendRequest},
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::{net::TcpStream, sync::Mutex};

type Sender = SendRequest<Empty<Bytes>>;
#[derive(Clone, Default)]
pub(crate) struct Ax(Arc<Mutex<Option<Sender>>>);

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
        normalize(serde_json::from_slice(&bytes)?)
    }
}

fn rect(node: &Value) -> Result<[f64; 4]> {
    let frame = &node["frame"];
    let number = |key: &str| frame[key].as_f64().context("invalid AX frame");
    Ok([
        number("x")?,
        number("y")?,
        number("width")?,
        number("height")?,
    ])
}

// Match the public serve-sim ax output. Keep original child indices even
// when a full-screen container is absent from the flattened result.
pub(super) fn normalize(roots: Vec<Value>) -> Result<Value> {
    let first = roots.first().context("empty AX tree")?;
    let screen = rect(first)?;
    ensure!(screen[2] > 0. && screen[3] > 0., "invalid AX screen");
    let mut stack: Vec<_> = roots
        .iter()
        .enumerate()
        .rev()
        .map(|(i, n)| (i.to_string(), n))
        .collect();
    let mut elements = Vec::new();
    while let Some((path, node)) = stack.pop() {
        let frame = rect(node)?;
        let full = frame.iter().zip(screen).all(|(a, b)| (a - b).abs() < 0.5);
        let role = node["role_description"]
            .as_str()
            .context("invalid AX role")?;
        let wrapper = node["type"] == "Group"
            && role.trim().eq_ignore_ascii_case("group")
            && frame[3] >= 0.95 * screen[3]
            && ["AXUniqueId", "AXLabel", "AXValue"]
                .iter()
                .all(|key| node[*key].as_str().unwrap_or("").trim().is_empty());
        if !full && !wrapper {
            elements.push(json!({
                "id":node["AXUniqueId"].as_str().unwrap_or(&path),"path":path,
                "label":node["AXLabel"].as_str().unwrap_or(""),"value":node["AXValue"].as_str().unwrap_or(""),
                "role":role,"type":node["type"],"enabled":node["enabled"]!=false,"frame":node["frame"]
            }));
            if elements.len() == 500 {
                break;
            }
        }
        let children = node["children"].as_array().context("invalid AX children")?;
        stack.extend(
            children
                .iter()
                .enumerate()
                .rev()
                .map(|(i, n)| (format!("{path}.{i}"), n)),
        );
    }
    Ok(
        json!({"screen":{"width":first["frame"]["width"],"height":first["frame"]["height"]},"elements":elements}),
    )
}
