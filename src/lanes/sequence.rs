//! A bounded operation list. Validate every step before the first dispatch.
use super::{Entry, agent, semantic};
use crate::driver::DeviceDriver;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    TapId(String),
    Tap([f64; 2]),
    Swipe([f64; 4]),
    Type(String),
    WaitFor(String),
    Observe(bool),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Sequence(Vec<Step>);

impl Sequence {
    pub(crate) fn parse(value: Value) -> Result<Self> {
        let steps: Self = serde_json::from_value(value).context("invalid sequence")?;
        steps.validate()?;
        Ok(steps)
    }
    pub fn file(path: &str) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(524289)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 524288, "sequence exceeds 512 KiB");
        Self::parse(serde_json::from_slice(&bytes)?)
    }
    fn validate(&self) -> Result<()> {
        ensure!((1..=64).contains(&self.0.len()), "expected 1 to 64 steps");
        let point = |v: &f64| (0.0..=1.0).contains(v);
        for (i, step) in self.0.iter().enumerate() {
            let valid = match step {
                Step::TapId(id) | Step::WaitFor(id) => {
                    !id.trim().is_empty() && id.len() <= 4096 && !id.contains('\0')
                }
                Step::Tap(p) => p.iter().all(point),
                Step::Swipe(p) => p.iter().all(point),
                Step::Type(text) => {
                    (1..=1024).contains(&text.len())
                        && text.bytes().all(|b| (32..=126).contains(&b))
                }
                Step::Observe(v) => *v && i + 1 == self.0.len(),
            };
            ensure!(valid, "invalid sequence step {}", i + 1);
        }
        Ok(())
    }
    pub(super) async fn execute(
        &self,
        h: &mut impl DeviceDriver,
        e: &Entry,
        abort: &watch::Receiver<bool>,
    ) -> Result<String> {
        self.validate()?;
        let mut last = None;
        for (i, step) in self.0.iter().enumerate() {
            let run = async {
                ensure!(!*abort.borrow(), "sequence cancelled");
                ensure!(!e.expired(), "lease expired");
                match step {
                    Step::TapId(id) => h.tap_id(id).await?,
                    Step::Tap(p) => h.tap(*p).await?,
                    Step::Swipe([x, y, u, v]) => h.swipe([*x, *y], [*u, *v], false).await?,
                    Step::Type(text) => h.type_text(text).await?,
                    Step::WaitFor(id) => return Ok(Some(h.wait_for(id).await?)),
                    Step::Observe(_) => {
                        return Ok(Some(match last.take() {
                            Some(snapshot) => snapshot,
                            None => agent::tree(h).await?,
                        }));
                    }
                }
                Ok::<_, anyhow::Error>(None)
            };
            last = run.await.with_context(|| {
                format!(
                    "sequence stopped at step {} after {i} completed. Inspect before retrying",
                    i + 1
                )
            })?;
        }
        let mut result = json!({"completed":self.0.len()});
        if matches!(self.0.last(), Some(Step::Observe(true))) {
            result["observation"] =
                semantic::compact(&e.lease, &last.context("missing observation")?);
        }
        Ok(result.to_string())
    }
}
