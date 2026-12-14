use native::{Device, Mode};
use std::{
    fs::File,
    sync::Arc,
    time::{Duration, Instant},
};
const LIMIT: Duration = Duration::from_secs(2);

#[tokio::test]
#[ignore = "scripts/test-ffi.sh c"]
async fn faults() -> anyhow::Result<()> {
    for id in ["null", "oversize", "malformed"] {
        let d = Device::start(id, Mode::Ffi, None).await?;
        assert!(d.snapshot(LIMIT).await.is_err());
        d.touch([0.5; 2], None, 40).await?;
    }
    let lease = Arc::new(File::open("/dev/null")?);
    let d = Device::start("slow", Mode::Ffi, Some(lease.clone())).await?;
    assert!(d.snapshot(Duration::from_millis(1)).await.is_err());
    assert!(d.touch([0.5; 2], None, 40).await.is_err());
    drop(d);
    assert_eq!(Arc::strong_count(&lease), 2);
    tokio::time::timeout(LIMIT, async {
        while Arc::strong_count(&lease) > 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    let d = Device::start("normal", Mode::Ffi, None).await?;
    for _ in 0..20 {
        let mut rx = d.subscribe("normal");
        tokio::time::timeout(LIMIT, rx.changed()).await??;
        assert_eq!(rx.borrow().sequence, 1);
        drop(rx);
        tokio::task::yield_now().await;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "scripts/test-ffi.sh swift"]
async fn swift() -> anyhow::Result<()> {
    for mode in [Mode::Ffi, Mode::Ipc] {
        let d = Device::start("one", mode, None).await?;
        let other = Device::start("two", mode, None).await?;
        let mut video = d.subscribe("one");
        let (a, b) = tokio::join!(d.snapshot(LIMIT), other.snapshot(LIMIT));
        let roots = a?;
        assert_eq!(b?[0]["AXUniqueId"], "two.open");
        assert_eq!(roots[0]["AXUniqueId"], "one.open");
        tokio::time::timeout(LIMIT, video.changed()).await??;
        let frame = video.borrow_and_update().jpeg.clone();
        assert_eq!(frame.as_ref(), [255, 216, 42, 255, 217]);
        d.touch([0.5; 2], None, 40).await?;
        d.touch([0.5, 0.8], Some([0.5, 0.2]), 16).await?;
        d.type_text("Hello! 123").await?;
        assert!(d.type_text("日本語").await.is_err());
        tokio::time::timeout(LIMIT, video.changed()).await??;
        assert_eq!(video.borrow().sequence, 1);
        if mode == Mode::Ffi {
            assert_eq!(frame.as_ptr(), video.borrow().jpeg.as_ptr());
        }
        // The fixture rejects an extra touch. Ensure Swift reports the failure.
        assert!(d.touch([0.5; 2], None, 40).await.is_err());
        drop(video);
        tokio::task::yield_now().await;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "scripts/test-ffi.sh bench"]
async fn transport() -> anyhow::Result<()> {
    measure(&["tap", "ax"]).await
}

#[tokio::test]
#[ignore = "scripts/test-ffi.sh swift-bench"]
async fn async_ax() -> anyhow::Result<()> {
    measure(&["ax"]).await
}

async fn measure(ops: &[&str]) -> anyhow::Result<()> {
    for mode in [Mode::Ffi, Mode::Ipc] {
        let d = Device::start("bench", mode, None).await?;
        for &op in ops {
            let mut samples = Vec::with_capacity(10000);
            for i in 0..10500 {
                let start = Instant::now();
                if op == "tap" {
                    d.touch([0.5; 2], None, 40).await?;
                } else {
                    std::hint::black_box(d.snapshot(LIMIT).await?);
                }
                if i >= 500 {
                    samples.push(start.elapsed().as_nanos());
                }
            }
            samples.sort_unstable();
            println!(
                "{mode:?} {op} ns p50={} p95={} p99={}",
                samples[4999], samples[9499], samples[9899]
            );
        }
    }
    Ok(())
}
