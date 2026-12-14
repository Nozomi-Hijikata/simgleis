//! Validate a plan as an event DAG. Every arrival at the same barrier is one node.
use super::plan::{Lane, Step};
use crate::names::valid_name;
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::sync::{Barrier, watch};

#[derive(Default)]
struct Graph {
    edges: Vec<Vec<usize>>,
    incoming: Vec<usize>,
}
impl Graph {
    fn node(&mut self) -> usize {
        let n = self.edges.len();
        self.edges.push(Vec::new());
        self.incoming.push(0);
        n
    }
    fn edge(&mut self, a: usize, b: usize) {
        self.edges[a].push(b);
        self.incoming[b] += 1;
    }
    fn validate(mut self) -> Result<()> {
        let mut ready: Vec<_> = self
            .incoming
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| (n == 0).then_some(i))
            .collect();
        let mut visited = 0;
        while let Some(i) = ready.pop() {
            visited += 1;
            for &j in &self.edges[i] {
                self.incoming[j] -= 1;
                if self.incoming[j] == 0 {
                    ready.push(j);
                }
            }
        }
        ensure!(visited == self.incoming.len(), "cyclic lane dependencies");
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Sync {
    signals: HashMap<String, watch::Sender<bool>>,
    barriers: HashMap<String, Barrier>,
    timeout: Duration,
    pub failed: watch::Sender<bool>,
}

impl Sync {
    pub fn build(lanes: &[Lane], ms: u64) -> Result<Self> {
        ensure!(
            (1..=600000).contains(&ms),
            "syncTimeoutMs must be 1..600000"
        );
        let mut g = Graph::default();
        let mut signals = HashMap::new();
        let mut barriers = HashMap::new();
        let mut waits = Vec::new();
        for lane in lanes {
            let mut previous = None;
            let mut seen = HashSet::new();
            for step in &lane.steps {
                let node = match step {
                    Step::Signal(name) => {
                        let n = g.node();
                        ensure!(
                            valid_name(name) && signals.insert(name, n).is_none(),
                            "invalid or duplicate signal {name}"
                        );
                        n
                    }
                    Step::Await(name) => {
                        let n = g.node();
                        waits.push((name, n));
                        n
                    }
                    Step::Barrier(name) => {
                        ensure!(
                            valid_name(name) && seen.insert(name),
                            "invalid or repeated barrier {name}"
                        );
                        let (node, count) =
                            barriers.entry(name).or_insert_with(|| (g.node(), 0usize));
                        *count += 1;
                        *node
                    }
                    _ => continue,
                };
                if let Some(prev) = previous {
                    g.edge(prev, node);
                }
                previous = Some(node);
            }
        }
        for (name, node) in waits {
            g.edge(
                *signals
                    .get(name)
                    .with_context(|| format!("unknown signal {name}"))?,
                node,
            );
        }
        g.validate()?;
        let mut gates = HashMap::new();
        for (name, (_, count)) in barriers {
            ensure!(count >= 2, "barrier {name} needs at least two lanes");
            gates.insert(name.clone(), Barrier::new(count));
        }
        Ok(Self {
            signals: signals
                .into_keys()
                .map(|name| (name.clone(), watch::channel(false).0))
                .collect(),
            barriers: gates,
            timeout: Duration::from_millis(ms),
            failed: watch::channel(false).0,
        })
    }
    pub fn signal(&self, name: &str) {
        self.signals[name].send_replace(true);
    }
    pub async fn wait(&self, name: &str) -> Result<()> {
        let mut signal = self.signals[name].subscribe();
        tokio::time::timeout(self.timeout, signal.wait_for(|set| *set))
            .await
            .with_context(|| format!("signal {name} timed out"))??;
        Ok(())
    }
    pub async fn arrive(&self, name: &str) -> Result<()> {
        tokio::time::timeout(self.timeout, self.barriers[name].wait())
            .await
            .with_context(|| format!("barrier {name} timed out"))?;
        Ok(())
    }
}

#[cfg(test)]
#[tokio::test]
async fn signals_latch_and_missing_peers_time_out() {
    let lanes: Vec<Lane> = serde_json::from_str(
        r#"[
        {"name":"a","steps":[{"signal":"go"},{"barrier":"end"}]},
        {"name":"b","steps":[{"await":"go"},{"barrier":"end"}]}
    ]"#,
    )
    .unwrap();
    let sync = Sync::build(&lanes, 10).unwrap();
    assert!(sync.wait("go").await.is_err());
    sync.signal("go");
    sync.wait("go").await.unwrap();
    sync.wait("go").await.unwrap();
    assert!(sync.arrive("end").await.is_err());
}
