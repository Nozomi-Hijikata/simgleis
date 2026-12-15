//! Test-only substitute for the Apple framework boundary. The real worker,
//! lease guard, queue, observation normalizer and video feed stay in use.
use super::*;
use anyhow::bail;
use serde_json::json;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub fn active() -> bool {
    env::var_os("SIMGLEIS_TEST_DEVICE").is_some()
}
fn flag(key: &str) -> bool {
    env::var_os(key).is_some()
}
fn mode(s: &str) -> bool {
    env::var("MODE").as_deref() == Ok(s)
}
fn event(name: &str, id: &str) -> Result<()> {
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("events")?;
    f.write_all(format!("{name} {id}\n").as_bytes())?;
    Ok(())
}
fn device(id: &str) -> PathBuf {
    Path::new("devices").join(id)
}
fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}
fn count(id: &str) -> usize {
    let Ok(data) = fs::read_to_string(device(id).join("tap")) else {
        return 0;
    };
    let mut fields = data.split_whitespace();
    let n = fields.next().and_then(|s| s.parse().ok()).unwrap_or(1usize);
    let visible = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0u128);
    n.saturating_sub(usize::from(now() < visible))
}

fn snapshot(id: &str, deadline: Instant) -> Result<Value> {
    event("ax", id)?;
    if Path::new("ax-hold").exists() {
        fs::write("ax-held", "")?;
        while Path::new("ax-hold").exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        bail!("interrupted AX read")
    }
    ensure!(
        !mode("broken-ax") && !Path::new("ax-fail").exists(),
        "AX failed"
    );
    if Path::new("ax-invalid").exists() {
        return driver::normalize(vec![json!({})]);
    }
    if Path::new("ax-tree.json").exists() {
        return driver::normalize(serde_json::from_slice(&fs::read("ax-tree.json")?)?);
    }
    let role = fs::read_to_string(device(id).join("role"))?;
    let role = role.trim();
    let n = count(id);
    let mut keys = if flag("TEST_LOOP") {
        vec![format!("{role}.open"), format!("{role}.count.{n}")]
    } else if flag("TEST_BENCH") {
        vec![format!("{role}.count.{n}")]
    } else if mode("agent_list") {
        (0..100).map(|i| format!("row.{i}")).collect()
    } else {
        let page = if n == 0 {
            "open"
        } else if role == "buyer" {
            "cart"
        } else {
            "inventory"
        };
        vec![format!("{role}.{page}")]
    };
    if mode("ambiguous") {
        keys.push(keys[0].clone());
    }
    let (width, height) = if flag("TEST_SCREEN") {
        (390, 844)
    } else {
        (400, 800)
    };
    let children = keys
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let (label, x, y, w, h) = if mode("agent_list") {
                (format!("Item {i}"), 0, i * 40, 400, 40)
            } else {
                (String::new(), 100, 350, 200, 100)
            };
            json!({"type":"Button","role_description":"button","AXUniqueId":key,"AXLabel":label,
            "enabled":!mode("disabled"),"frame":{"x":x,"y":y,"width":w,"height":h},"children":[]})
        })
        .collect::<Vec<_>>();
    driver::normalize(vec![
        json!({"type":"Application","role_description":"application",
        "frame":{"x":0,"y":0,"width":width,"height":height},"children":children}),
    ])
}
fn dispatch(id: &str, op: Op) -> Result<Option<Sample>> {
    match op {
        Op::Ax(deadline, _) => {
            let t = Instant::now();
            return Ok(Some(Sample {
                snapshot: snapshot(id, deadline)?,
                walk: t.elapsed(),
                grid: Duration::ZERO,
                probes: 0,
                requests: 0,
                walk_requests: 0,
            }));
        }
        Op::Touch(from, None, ms) => {
            ensure!(
                from.iter().all(|x| (x - 0.5).abs() < 0.01),
                "unexpected tap {from:?}"
            );
            ensure!(!Path::new("reject").exists(), "rejected touch");
            thread::sleep(Duration::from_millis(ms));
            let delay = env::var("TEST_AX_DELAY_MS")
                .ok()
                .and_then(|s| s.parse::<u128>().ok())
                .unwrap_or_default();
            fs::write(
                device(id).join("tap"),
                format!("{} {}", count(id) + 1, now() + delay),
            )?;
            event("tap", id)?;
            ensure!(
                !mode("uncertain") && !Path::new("drop").exists(),
                "tap not confirmed"
            );
        }
        Op::Touch(_, Some(_), _) => event("swipe", id)?,
        Op::Type(text) => ensure!(text == "hello test", "unexpected text"),
    }
    Ok(None)
}
pub fn run(id: &str, rx: mpsc::Receiver<Work>, ready: oneshot::Sender<Result<()>>) {
    if mode("wrong") || mode("no_driver") || !device(id).join("booted").exists() {
        let _ = ready.send(Err(anyhow::anyhow!("test device unavailable")));
        return;
    }
    let _ = ready.send(event("open", id));
    for Work { op, reply, _turn } in rx {
        if reply.is_closed() {
            continue;
        }
        let result = dispatch(id, op);
        drop(_turn);
        let _ = reply.send(result);
    }
    let _ = event("close", id);
}

pub fn stream(id: &str, tx: &watch::Sender<Frame>) -> Result<()> {
    let before = fs::read(env::var("TEST_JPEG")?)?;
    let after = env::var_os("TEST_AFTER").map(fs::read).transpose()?;
    let mut publisher = driver::video::Publisher::default();
    event("stream", id)?;
    let mut seq = 0u32;
    while tx.receiver_count() > 0 && !Path::new("disconnect").exists() {
        thread::sleep(Duration::from_millis(60));
        let n = count(id);
        let mut jpeg = before.clone();
        if let Some(other) = &after {
            if n % 2 == 1 {
                jpeg.clone_from(other);
            }
            seq += 1;
            let mut comment = vec![0xff, 0xfe, 0, 14];
            comment.extend(seq.to_be_bytes());
            comment.extend((now() as u64).to_be_bytes());
            jpeg.splice(2..2, comment);
        } else if flag("TEST_LOOP") {
            jpeg.splice(2..2, (n as u32).to_be_bytes());
        }
        publisher.push(tx, jpeg.into());
    }
    event("stopped", id)
}
