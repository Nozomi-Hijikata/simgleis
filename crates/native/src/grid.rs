//! Sample staggered columns in the interior. Expand a discovery to the
//! entire row and both neighbours, including rows already visited. Each
//! point is tested at most once. Return hits in stable screen order.
use std::collections::VecDeque;

pub fn discover<T>(
    width: f64,
    height: f64,
    full: bool,
    mut probe: impl FnMut(f64, f64) -> Option<T>,
) -> Vec<T> {
    const LIMIT: usize = 600;
    let count = |length: f64| (((length - 16.) / 32.).ceil() as usize).min(LIMIT);
    let pos = |i: usize| 16. + 32. * i as f64;
    let cols = count(width);
    if cols == 0 {
        return vec![];
    }
    let rows = count(height).min(LIMIT.div_ceil(cols));
    let mut dense = vec![false; rows];
    let mut queue: VecDeque<_> = (0..rows).collect();
    let mut probed = [false; LIMIT];
    let mut hits = Vec::new();
    while let Some(row) = queue.pop_front() {
        let y = pos(row);
        dense[row] |= full || y < 60. || y >= height - 110.;
        let mut found = false;
        for col in 0..cols {
            let index = row * cols + col;
            if index >= LIMIT {
                break;
            }
            if probed[index] || (!dense[row] && col % 3 != row % 3) {
                continue;
            }
            probed[index] = true;
            if let Some(hit) = probe(pos(col), y) {
                hits.push((index, hit));
                found = true;
            }
        }
        if found {
            for (i, flag) in dense
                .iter_mut()
                .enumerate()
                .take(row + 2)
                .skip(row.saturating_sub(1))
            {
                if !std::mem::replace(flag, true) {
                    queue.push_back(i)
                }
            }
        }
    }
    hits.sort_unstable_by_key(|(i, _)| *i);
    hits.into_iter().map(|(_, hit)| hit).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    #[test]
    fn sparse_interior_full_edges_and_bounded_work() {
        let mut points = HashSet::new();
        discover(390., 844., false, |x, y| {
            assert!(points.insert((x as i32, y as i32)));
            None::<()>
        });
        assert!(points.len() < 160);
        assert!(
            (0..12).all(
                |c| points.contains(&(16 + 32 * c, 16)) && points.contains(&(16 + 32 * c, 816))
            )
        );
        assert_eq!(
            discover(f64::MAX, f64::MAX, true, |_, _| Some(())).len(),
            600
        );
        assert!(discover(0., 844., true, |_, _| Some(())).is_empty());
    }
    #[test]
    fn expand_backwards_without_duplicates_or_reordering() {
        let mut visited = HashSet::new();
        let hits = discover(390., 844., false, |x, y| {
            let p = (x as i32, y as i32);
            assert!(visited.insert(p));
            matches!(p, (16, 304) | (16, 272) | (48, 304) | (16, 240)).then_some(p)
        });
        assert_eq!(hits, [(16, 240), (16, 272), (16, 304), (48, 304)]);
    }

    // Deterministic work budgets. An empty background, a floating strip and
    // a keyboard all expose different amounts of content outside the tree.
    #[test]
    fn probe_budgets_and_hit_parity() {
        for (scenario, first, last, max) in [
            ("empty", 27, 27, 175),
            ("toolbar", 11, 13, 210),
            ("keyboard", 18, 27, 240),
            ("dense", 0, 27, 351),
        ] {
            let run = |full| {
                let mut calls = 0;
                let hits = discover(402., 874., full, |x, y| {
                    calls += 1;
                    let row = y as usize / 32;
                    (first..last)
                        .contains(&row)
                        .then_some((row, x as usize / 32))
                });
                (calls, hits)
            };
            let (reference, expected) = run(true);
            let (calls, hits) = run(false);
            assert_eq!(reference, 351);
            assert_eq!(expected, hits, "{scenario}");
            assert!(calls <= max, "{scenario} used {calls} probes, budget {max}");
            println!(
                "{}",
                serde_json::json!({"scenario":scenario,"exhaustive":reference,"adaptive":calls,"hits":hits.len(),"budget":max})
            );
        }
    }
}
