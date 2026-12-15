//! Invoked by scripts/bench-native.sh only on its disposable buyer fixture.
//! No identifiers, labels, screenshots or input content are written to reports.
use anyhow::{Context, Result, ensure};
use native::{Device, Query};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
const LIMIT: Duration = Duration::from_secs(10);

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}
fn fixture(tree: &Value, count: usize) -> Result<[f64; 2]> {
    driver::element_center(tree, &format!("buyer.count.{count}"))?;
    driver::element_center(tree, "buyer.open")
}

fn stable(mut tree: Value) -> Value {
    // The status bar clock can roll over in the middle of a pair.
    for e in tree["elements"].as_array_mut().unwrap() {
        if e["frame"]["y"].as_f64().is_some_and(|y| y < 60.)
            && e["label"].as_str().is_some_and(|s| {
                s.contains(':') && s.bytes().all(|b| b.is_ascii_digit() || b == b':')
            })
        {
            e["label"] = Value::Null;
        }
    }
    tree
}

async fn read(dev: &Device, mode: &str) -> Result<(Value, Value)> {
    let query = match mode {
        "adaptive" => Query::Adaptive,
        "exhaustive" => Query::Exhaustive,
        "presence" => Query::Presence("buyer.open".into()),
        _ => unreachable!(),
    };
    let start = Instant::now();
    let sample = dev.read(query, LIMIT).await?;
    let total = ms(start.elapsed());
    fixture(&sample.snapshot, 0)?;
    let count = sample.snapshot["elements"].as_array().unwrap().len();
    Ok((
        stable(sample.snapshot),
        json!({"mode":mode,"ms":total,"walkMs":ms(sample.walk),
        "walkRequests":sample.walk_requests,"requests":sample.requests,
        "gridMs":ms(sample.grid),"probes":sample.probes,"elements":count}),
    ))
}

async fn live(dev: &Device, point: [f64; 2], samples: usize) -> Result<Value> {
    let start = Instant::now();
    let mut rx = dev.subscribe();
    let other = dev.subscribe();
    ensure!(rx.same_channel(&other), "duplicate encoder");
    tokio::time::timeout(LIMIT, rx.changed()).await??;
    let first = ms(start.elapsed());
    let mut rounds = vec![];
    for count in 1..=samples {
        let seq = rx.borrow_and_update().sequence;
        let start = Instant::now();
        dev.touch(point, None, 40).await?;
        let dispatch = ms(start.elapsed());
        let bytes = {
            let frame = tokio::time::timeout(LIMIT, rx.wait_for(|f| f.sequence > seq)).await??;
            ensure!(
                frame.jpeg.starts_with(&[255, 216]) && frame.jpeg.ends_with(&[255, 217]),
                "invalid JPEG"
            );
            frame.jpeg.len()
        };
        let frame = ms(start.elapsed());
        let id = format!("buyer.count.{count}");
        let mut attempts = 0;
        loop {
            let remaining = LIMIT
                .checked_sub(start.elapsed())
                .context("counter timeout")?;
            let sample = dev.read(Query::Presence(id.clone()), remaining).await?;
            attempts += 1;
            if fixture(&sample.snapshot, count).is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        rounds.push(json!({"dispatchMs":dispatch,"frameMs":frame,"verifiedMs":ms(start.elapsed()),"attempts":attempts,"jpegBytes":bytes}));
    }
    Ok(json!({"firstMs":first,"verifiedTaps":rounds.len(),"rounds":rounds}))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let id = std::env::var("SIMGLEIS_BENCH_UDID")?;
    let samples = std::env::var("BENCH_SAMPLES")?.parse::<usize>()?;
    ensure!((5..=100).contains(&samples), "expected 5 to 100 pairs");
    let dev = Device::start(&id, None).await?;
    let (warm, _) = read(&dev, "adaptive").await?;
    let point = fixture(&warm, 0)?;
    read(&dev, "exhaustive").await?;
    read(&dev, "presence").await?;
    let miss = dev
        .read(Query::Presence("missing.identifier".into()), LIMIT)
        .await?;
    ensure!(miss.probes > 0, "missing identifier skipped discovery");
    let mut pairs = Vec::new();
    for i in 0..samples {
        let mut order = ["adaptive", "exhaustive", "presence"];
        if i % 2 == 1 {
            order.swap(0, 1)
        }
        let mut pair = json!({});
        let mut reference = None;
        for mode in order {
            let (tree, stats) = read(&dev, mode).await?;
            if mode != "presence" {
                if let Some(other) = reference {
                    ensure!(tree == other, "AX parity failed in pair {i}")
                }
                reference = Some(tree);
            }
            pair[mode] = stats;
        }
        pairs.push(pair);
    }
    let video = live(&dev, point, samples).await?;
    println!(
        "{}",
        json!({"version":1,"samples":samples,"errors":0,"matchedPairs":pairs.len(),"pairs":pairs,"live":video})
    );
    Ok(())
}
