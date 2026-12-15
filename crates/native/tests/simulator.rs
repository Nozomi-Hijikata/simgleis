#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::time::{Duration, Instant};
#[tokio::test]
#[ignore = "requires SIMGLEIS_TEST_UDID pointing at a booted test iPhone"]
async fn observe_and_stream() -> anyhow::Result<()> {
    let id = std::env::var("SIMGLEIS_TEST_UDID")?;
    let dev = native::Device::start(&id, None).await?;
    let limit = Duration::from_secs(10);
    let mut samples = Vec::new();
    for i in 0..11 {
        let start = Instant::now();
        let sample = dev.read(native::Query::configured(), limit).await?;
        assert!(sample.walk_requests > 0);
        assert!(sample.requests >= sample.walk_requests + sample.probes);
        let tree = sample.snapshot;
        assert!(tree["elements"].is_array());
        if i > 0 {
            samples.push(start.elapsed().as_micros())
        } else {
            println!(
                "AX elements: {}",
                tree["elements"].as_array().unwrap().len()
            );
        }
    }
    samples.sort_unstable();
    println!("AX warm us: {samples:?}");
    let mut rx = dev.subscribe();
    let other = dev.subscribe();
    assert!(rx.same_channel(&other));
    tokio::time::timeout(limit, rx.changed()).await??;
    {
        let first = rx.borrow_and_update();
        assert!(first.jpeg.starts_with(&[255, 216]));
    }
    tokio::time::timeout(limit, rx.changed()).await??;
    Ok(())
}
