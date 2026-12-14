//! A single acknowledged serve-sim HID connection per lane. The supervisor
//! owns it across CLI processes. A batch worker owns its own connection.
use anyhow::{Context, Result, bail, ensure};
use futures_util::{FutureExt, SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};

const ACK: u8 = 0x84;
const CONFIG: u8 = 0x82;
const TOUCH: u8 = 3;
const LIMIT: Duration = Duration::from_secs(5);

pub(super) fn hold_ms() -> u64 {
    std::env::var("SIMGLEIS_TAP_MS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|ms| (8..=100).contains(ms))
        .unwrap_or(40)
}

pub struct Tap {
    pub point: [f64; 2],
    pub raw: bool,
    pub reply: oneshot::Sender<Result<()>>,
}
impl Tap {
    pub async fn send(tx: &mpsc::Sender<Self>, point: [f64; 2], raw: bool) -> Result<()> {
        ensure!(point.iter().all(|v| (0.0..=1.0).contains(v)), "invalid tap");
        let (reply, rx) = oneshot::channel();
        tx.try_send(Self { point, raw, reply })
            .map_err(|_| anyhow::anyhow!("lane busy or helper unavailable"))?;
        timeout(Duration::from_secs(9), rx)
            .await
            .context("input deadline exceeded, inspect before retrying")?
            .context("tap not confirmed, inspect before retrying")?
            .context("tap not confirmed, inspect before retrying")
    }
}
pub enum Input {
    Local(mpsc::Sender<Tap>),
    Cli,
    Direct(Box<Channel>),
    Supervisor((u16, [u8; 16])),
}

#[derive(Default)]
pub struct Channel {
    socket: Option<WebSocketStream<TcpStream>>,
    config: Value,
    sequence: u32,
}

fn raw_point(config: &Value, [x, y]: [f64; 2]) -> [f64; 2] {
    let (Some(w), Some(h)) = (config["width"].as_f64(), config["height"].as_f64()) else {
        return [x, y];
    };
    if config["hingeDegrees"].is_number() {
        return [x, y];
    }
    match config["orientation"].as_str() {
        Some("landscape_left") if w <= h => [y, 1. - x],
        Some("landscape_right") if w <= h => [1. - y, x],
        Some("portrait_upside_down") => [1. - x, 1. - y],
        _ => [x, y],
    }
}

impl Channel {
    async fn receive(&mut self) -> Result<Option<(u32, bool)>> {
        let socket = self.socket.as_mut().context("no input connection")?;
        match socket.next().await.context("input socket closed")?? {
            Message::Binary(data) if matches!(data.first(), Some(&ACK) | Some(&CONFIG)) => {
                let body: Value = serde_json::from_slice(&data[1..])?;
                if data[0] == CONFIG {
                    self.config = body;
                } else if let Some(n) = body["ack"].as_u64().and_then(|n| u32::try_from(n).ok()) {
                    return Ok(Some((n, body["ok"] == true)));
                }
            }
            Message::Close(_) => bail!("input socket closed"),
            Message::Ping(_) => socket.flush().await?,
            _ => {}
        }
        Ok(None)
    }

    async fn connect(&mut self, port: u16, device: &str) -> Result<()> {
        // Consume queued rotations and detect idle disconnects before dispatch.
        if self.socket.is_some() {
            for _ in 0..32 {
                match self.receive().now_or_never() {
                    None => return Ok(()),
                    Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        }
        self.socket = None;
        self.config = Value::Null;
        let tcp = TcpStream::connect(("127.0.0.1", port)).await?;
        tcp.set_nodelay(true)?;
        let url = format!("ws://127.0.0.1:{port}/helper/{device}/ws");
        self.socket = Some(client_async(url, tcp).await?.0);
        // The helper seeds geometry when the display is already available.
        if let Ok(msg) = timeout(Duration::from_millis(60), self.receive()).await {
            msg?;
        }
        Ok(())
    }

    async fn dispatch(&mut self, point: [f64; 2], raw: bool) -> Result<()> {
        let [x, y] = if raw {
            point
        } else {
            raw_point(&self.config, point)
        };
        let ids = [self.sequence.wrapping_add(1), self.sequence.wrapping_add(2)];
        self.sequence = ids[1];
        for (kind, ack) in [("begin", ids[0]), ("end", ids[1])] {
            if kind == "end" {
                let hold = hold_ms();
                sleep(Duration::from_millis(hold)).await;
            }
            let mut frame = vec![TOUCH];
            serde_json::to_writer(&mut frame, &json!({"type":kind,"x":x,"y":y,"ack":ack}))?;
            self.socket
                .as_mut()
                .context("input disconnected")?
                .send(Message::binary(frame))
                .await?;
        }
        let mut received = [false; 2];
        while !received.iter().all(|v| *v) {
            if let Some((ack, ok)) = self.receive().await?
                && let Some(index) = ids.iter().position(|n| *n == ack)
            {
                ensure!(ok, "helper rejected touch");
                received[index] = true;
            }
        }
        Ok(())
    }

    pub async fn tap(&mut self, port: u16, device: &str, point: [f64; 2], raw: bool) -> Result<()> {
        timeout(Duration::from_secs(2), self.connect(port, device))
            .await
            .context("input connection timed out")??;
        match timeout(LIMIT, self.dispatch(point, raw)).await {
            Ok(Ok(())) => Ok(()),
            result => {
                self.socket = None;
                result
                    .context("input acknowledgement timed out")?
                    .context("tap outcome uncertain, inspect before retrying")
            }
        }
    }

    pub async fn serve<F: Future<Output = bool>>(
        &mut self,
        mut client: TcpStream,
        port: u16,
        device: &str,
        token: [u8; 16],
        active: impl FnOnce() -> F,
    ) -> Result<()> {
        let mut packet = [0u8; 33];
        timeout(Duration::from_secs(1), client.read_exact(&mut packet)).await??;
        ensure!(packet[..16] == token, "invalid input token");
        let bytes = &packet[16..];
        let point = [
            f64::from_be_bytes(bytes[..8].try_into()?),
            f64::from_be_bytes(bytes[8..16].try_into()?),
        ];
        ensure!(
            point.iter().all(|v| (0.0..=1.0).contains(v)) && bytes[16] <= 1 && active().await,
            "invalid tap or inactive lease"
        );
        let reply = match self.tap(port, device, point, bytes[16] == 1).await {
            Ok(()) => "ok".to_owned(),
            Err(e) => format!("{e:#}"),
        };
        client.write_all(reply.as_bytes()).await?;
        Ok(())
    }
}

impl Input {
    pub async fn forward(
        (port, token): &(u16, [u8; 16]),
        [x, y]: [f64; 2],
        raw: bool,
    ) -> Result<()> {
        timeout(Duration::from_secs(9), async {
            let mut stream = TcpStream::connect(("127.0.0.1", *port)).await?;
            stream
                .write_all(
                    &[
                        &token[..],
                        &x.to_be_bytes()[..],
                        &y.to_be_bytes(),
                        &[raw as u8],
                    ]
                    .concat(),
                )
                .await?;
            let mut reply = String::new();
            stream.take(4096).read_to_string(&mut reply).await?;
            ensure!(
                reply == "ok",
                "tap not confirmed, inspect before retrying. {reply}"
            );
            Ok(())
        })
        .await
        .context("input deadline exceeded, inspect before retrying")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation() {
        let mut cfg = json!({"width":390,"height":844,"orientation":"landscape_left"});
        assert_eq!(raw_point(&cfg, [0.25, 0.5]), [0.5, 0.75]);
        cfg["orientation"] = json!("landscape_right");
        assert_eq!(raw_point(&cfg, [0.25, 0.5]), [0.5, 0.25]);
        cfg["width"] = json!(1000);
        assert_eq!(raw_point(&cfg, [0.25, 0.5]), [0.25, 0.5]);
    }
}
