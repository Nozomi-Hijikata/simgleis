//! Single-device native transport. No TCP listener, executable shell or retry loop.
//! The peer reads JSON lines and writes length-prefixed JSON or JPEG packets.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdout, Command},
    sync::Mutex,
    time::timeout,
};

pub const PROGRAM: &str = "simgleis-native";
const START: Duration = Duration::from_secs(10);

async fn packet(reader: &mut (impl AsyncRead + Unpin), limit: usize) -> Result<Vec<u8>> {
    let length = reader.read_u32().await? as usize;
    ensure!(
        (1..=limit).contains(&length),
        "invalid native packet length"
    );
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    Ok(bytes)
}

struct Peer {
    child: Child,
    output: ChildStdout,
}
impl Peer {
    async fn start(mode: &str, device: &str) -> Result<Self> {
        let mut child = Command::new(PROGRAM)
            .args([mode, device])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("cannot start simgleis-native. Build the Swift helper and check PATH")?;
        let mut output = child.stdout.take().context("missing native stdout")?;
        let bytes = timeout(START, packet(&mut output, 1024))
            .await
            .context("native startup timed out")??;
        let ready: Value = serde_json::from_slice(&bytes)?;
        ensure!(
            ready["device"] == device && ready["mode"] == mode && ready["protocol"] == 1,
            "native driver handshake failed. Check the device, helper version and active Xcode"
        );
        Ok(Self { child, output })
    }
    async fn request(&mut self, command: Value) -> Result<Value> {
        let mut data = serde_json::to_vec(&command)?;
        ensure!(data.len() <= 65536, "native command too large");
        data.push(b'\n');
        self.child
            .stdin
            .as_mut()
            .context("missing native stdin")?
            .write_all(&data)
            .await?;
        let bytes = packet(&mut self.output, 8 * 1024 * 1024).await?;
        let response: Value = serde_json::from_slice(&bytes).context("invalid native response")?;
        ensure!(
            response.get("error").is_none(),
            "native driver rejected request. Inspect device before retrying"
        );
        Ok(response)
    }
}

pub struct Client {
    peer: Mutex<Option<Peer>>,
}
impl Client {
    pub async fn start(id: &str) -> Result<Self> {
        Ok(Self {
            peer: Mutex::new(Some(Peer::start("control", id).await?)),
        })
    }
    pub fn available(&self) -> bool {
        self.peer.try_lock().map_or(true, |peer| peer.is_some())
    }
    async fn exchange(&self, cmd: Value, limit: Duration) -> Result<Value> {
        timeout(limit, async {
            let mut slot = self.peer.lock().await;
            // Cancellation, malformed output and timeouts discard the whole pipe.
            // A late acknowledgement must never complete the next input.
            let mut peer = slot.take().context("native connection closed")?;
            let snapshot = cmd["op"] == "ax";
            let result = peer.request(cmd).await?;
            ensure!(
                if snapshot {
                    result.is_array()
                } else {
                    result["ok"] == true
                },
                "invalid native reply"
            );
            *slot = Some(peer);
            Ok(result)
        })
        .await
        .context("native command timed out. Inspect before retrying")?
    }
    pub async fn snapshot(&self, limit: Duration) -> Result<Value> {
        self.exchange(json!({"op":"ax"}), limit).await
    }
    async fn input(&self, cmd: Value, limit: Duration) -> Result<()> {
        self.exchange(cmd, limit)
            .await
            .context("native input unconfirmed. Inspect before retrying")?;
        Ok(())
    }
    pub async fn touch(&self, from: [f64; 2], to: Option<[f64; 2]>, hold_ms: u64) -> Result<()> {
        ensure!(
            from.iter()
                .chain(to.iter().flatten())
                .all(|v| (0.0..=1.0).contains(v)),
            "invalid touch"
        );
        ensure!((8..=100).contains(&hold_ms), "invalid tap duration");
        self.input(
            json!({"op":"touch","from":from,"to":to,"holdMs":hold_ms}),
            Duration::from_secs(5),
        )
        .await
    }
    pub async fn type_text(&self, text: &str) -> Result<()> {
        ensure!(
            (1..=1024).contains(&text.len()) && text.bytes().all(|b| (32..=126).contains(&b)),
            "expected printable ASCII"
        );
        self.input(json!({"op":"type","text":text}), Duration::from_secs(30))
            .await
    }
}

/// Video has a dedicated pipe so a slow viewer cannot stall input or AX.
pub struct Video(Peer);
impl Video {
    pub async fn start(id: &str) -> Result<Self> {
        Ok(Self(Peer::start("video", id).await?))
    }
    pub async fn next_frame(&mut self) -> Result<Vec<u8>> {
        let data = packet(&mut self.0.output, 12 * 1024 * 1024).await?;
        ensure!(
            data.starts_with(&[255, 216]) && data.ends_with(&[255, 217]),
            "invalid native JPEG"
        );
        Ok(data)
    }
}

pub struct Device {
    pub client: Client,
    frames: driver::video::Feed,
}
impl Device {
    pub async fn start(id: &str) -> Result<Self> {
        Ok(Self {
            client: Client::start(id).await?,
            frames: Default::default(),
        })
    }
    pub fn changes(&self) -> driver::video::Changes {
        driver::video::Changes::new(self.frames.active())
    }
    pub fn subscribe(&self, id: &str) -> tokio::sync::watch::Receiver<driver::video::Frame> {
        let id = id.to_owned();
        self.frames.subscribe(move |tx| async move {
            let mut stream = Video::start(&id).await?;
            let mut publisher = driver::video::Publisher::default();
            loop {
                publisher.push(&tx, bytes::Bytes::from(stream.next_frame().await?));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn frame_boundaries() {
        let mut input = &b"\x00\x00\x00\x02ok\x00\x00\x00\x01!"[..];
        assert_eq!(packet(&mut input, 2).await.unwrap(), b"ok");
        assert_eq!(packet(&mut input, 1).await.unwrap(), b"!");
        for mut bad in [
            &b"\0\0\0\0"[..],
            &b"\0\0\0\x02a"[..],
            &b"\xff\xff\xff\xff"[..],
        ] {
            assert!(packet(&mut bad, 2).await.is_err());
        }
    }

    #[cfg(unix)]
    fn mock(script: &str) -> Client {
        let mut child = Command::new("sh")
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        Client {
            peer: Mutex::new(Some(Peer { child, output })),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn poisoned_pipes_are_not_reused() {
        for script in [
            r#"read -r line; printf '\000\000\000\002{}'"#,
            "read -r line; read -r more",
        ] {
            let client = mock(script);
            assert!(
                client
                    .exchange(json!({"op":"touch"}), Duration::from_millis(100))
                    .await
                    .is_err()
            );
            assert!(!client.available());
            assert!(client.snapshot(START).await.is_err());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "manual warm stdio benchmark, excludes Simulator and Swift"]
    async fn bench_stdio() {
        let client =
            mock(r#"while IFS= read -r line; do printf '\000\000\000\013{"ok":true}'; done"#);
        let mut times = Vec::new();
        for i in 0..1100 {
            let start = std::time::Instant::now();
            client.touch([0.5, 0.5], None, 40).await.unwrap();
            if i >= 100 {
                times.push(start.elapsed().as_nanos());
            }
        }
        times.sort_unstable();
        println!(
            "{}",
            json!({"backend":"stdio-mock","samples":times.len(),"p50Ns":times[499],"p95Ns":times[949],"p99Ns":times[989]})
        );
    }
}
