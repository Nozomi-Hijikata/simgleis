//! Transport boundary for a single leased device. The caller owns serialization.
use super::{NORMAL, element_center, video::Changes};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;

#[allow(async_fn_in_trait)] // Drivers use static dispatch and can run on a LocalSet.
pub trait DeviceDriver {
    async fn snapshot(&mut self, limit: Duration) -> Result<Value>;
    async fn tap_point(&mut self, point: [f64; 2], raw: bool) -> Result<()>;
    async fn type_text(&self, text: &str) -> Result<()>;
    async fn swipe(&mut self, from: [f64; 2], to: [f64; 2], raw: bool) -> Result<()>;
    fn changes(&self) -> Changes;
    async fn tap(&mut self, point: [f64; 2]) -> Result<()> {
        self.tap_point(point, false).await
    }

    async fn tap_id(&mut self, identifier: &str) -> Result<()> {
        let snap = self.snapshot(NORMAL).await?;
        self.tap(element_center(&snap, identifier)?).await
    }

    async fn wait_for(&mut self, id: &str) -> Result<Value> {
        wait(self, id, false).await
    }
    /// Only callers that discard the snapshot can skip discovery after a match.
    async fn wait_present(&mut self, id: &str) -> Result<()> {
        wait(self, id, true).await.map(drop)
    }
    async fn presence_sample(&mut self, _id: &str, limit: Duration) -> Result<Value> {
        self.snapshot(limit).await
    }
}

async fn wait(
    driver: &mut (impl DeviceDriver + ?Sized),
    id: &str,
    presence: bool,
) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut changes = None;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            bail!("wait_timeout: {id}");
        }
        let read = if presence {
            driver.presence_sample(id, remaining).await
        } else {
            driver.snapshot(remaining).await
        };
        let snap = match read {
            Err(_) if Instant::now() >= deadline => bail!("wait_timeout: {id}"),
            result => result?,
        };

        let elements = snap["elements"]
            .as_array()
            .context("expected AX elements")?;
        if elements.iter().any(|v| v["id"] == id) {
            anyhow::ensure!(
                snap["errors"].as_array().is_none_or(Vec::is_empty),
                "incomplete AX observation"
            );
            return Ok(snap);
        }
        changes
            .get_or_insert_with(|| driver.changes())
            .pause(
                Duration::from_millis(250).min(deadline.saturating_duration_since(Instant::now())),
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[derive(Default)]
    struct Fixture {
        taps: usize,
        probes: usize,
    }
    impl DeviceDriver for Fixture {
        async fn snapshot(&mut self, _: Duration) -> Result<Value> {
            Ok(json!({"screen":{"width":100,"height":100},"elements":[
                {"id":"next","enabled":true,"frame":{"x":20,"y":30,"width":10,"height":40}},
                {"id":format!("count.{}",self.taps)}]}))
        }
        async fn presence_sample(&mut self, id: &str, _: Duration) -> Result<Value> {
            self.probes += 1;
            let errors = if id == "incomplete" {
                vec!["missing response"]
            } else {
                vec![]
            };
            Ok(json!({"elements":[{"id":id}],"errors":errors}))
        }
        async fn tap_point(&mut self, p: [f64; 2], raw: bool) -> Result<()> {
            assert_eq!(p, [0.25, 0.5]);
            assert!(!raw);
            self.taps += 1;
            Ok(())
        }
        async fn type_text(&self, _: &str) -> Result<()> {
            unreachable!()
        }
        async fn swipe(&mut self, _: [f64; 2], _: [f64; 2], _: bool) -> Result<()> {
            unreachable!()
        }
        fn changes(&self) -> Changes {
            Changes::new(None)
        }
    }
    #[tokio::test]
    async fn only_discarded_assertions_may_use_partial_samples() {
        let mut d = Fixture::default();
        d.wait_present("count.0").await.unwrap();
        assert!(d.wait_present("incomplete").await.is_err());
        let full = d.wait_for("count.0").await.unwrap();
        assert_eq!(full["elements"].as_array().unwrap().len(), 2);
        d.tap_id("next").await.unwrap();
        assert_eq!(d.probes, 2);
    }
    #[tokio::test]
    async fn contract() {
        let mut d = Fixture::default();
        assert!(d.tap_id("missing").await.is_err());
        d.tap_id("next").await.unwrap();
        assert_eq!(
            d.wait_for("count.1").await.unwrap()["elements"][1]["id"],
            "count.1"
        );
        assert_eq!(d.taps, 1);
    }
    #[tokio::test]
    #[ignore = "manual driver benchmark"]
    async fn bench_driver() {
        let mut d = Fixture::default();
        let mut times = Vec::new();
        for i in 1..=1100 {
            let now = Instant::now();
            d.tap_id("next").await.unwrap();
            d.wait_for(&format!("count.{i}")).await.unwrap();
            if i > 100 {
                times.push(now.elapsed().as_nanos());
            }
        }
        times.sort_unstable();
        println!(
            "{}",
            json!({"backend":"fixture","samples":times.len(),"p50Ns":times[499],"p95Ns":times[949],"p99Ns":times[989]})
        );
    }
}
