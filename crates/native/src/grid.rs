//! Point sampling for controls missing from the accessibility tree.
const PITCH: f64 = 32.;

// A wide text field can be a useful exclusion even when it spans the screen.
// Leave large surfaces open to hit testing for controls drawn over them.
pub fn compact_leaf(width: f64, height: f64) -> bool {
    width * height <= 25. * PITCH * PITCH
}

// Keep the second sample within a 44 pt edge target on phones. On
// larger displays keep at least a full step between it and the edge.
fn coordinate(i: usize, count: usize, length: f64) -> f64 {
    let position = (3 * i + 1) as f64 / (3 * count - 1) as f64 * length;
    if count > 3 && (i == 1 || i == count - 2) {
        let step = 3. / (3 * count - 1) as f64 * length;
        if step * (4. / 3.) >= 44. {
            let inset = step.max(43.5);
            return if i == 1 { inset } else { length - inset };
        }
    }
    position
}

pub struct Hit<T> {
    pub center: [f64; 2],
    pub value: T,
}

pub fn discover<T>(
    width: f64,
    height: f64,
    full: bool,
    mut probe: impl FnMut(f64, f64) -> Option<Hit<T>>,
) -> Vec<T> {
    if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
        return Vec::new();
    }

    // Round to odd counts so the centre and both margins are represented.
    // Scale both axes together to fit at most 15 × 39 cells in either orientation.
    let pitch = PITCH
        .max(width.min(height) / 15.)
        .max(width.max(height) / 39.);
    let count = |length: f64| (length / pitch) as usize | 1;
    let cols = count(width);
    let rows = count(height);
    let mut visited = vec![false; cols * rows];
    let mut hits = Vec::new();
    let mut inspect = |i: usize, hits: &mut Vec<(usize, Hit<T>)>| {
        if std::mem::replace(&mut visited[i], true) {
            return;
        }
        let x = coordinate(i % cols, cols, width);
        let y = coordinate(i / cols, rows, height);
        if let Some(hit) = probe(x, y) {
            hits.push((i, hit));
        }
    };

    // An interior point can hit a 44 pt square at more positions than
    // one near the edge. Use a checkerboard inside and sparse anchors
    // along the top and bottom for thin bars.
    for row in 0..rows {
        let edge = rows > 3 && (row == 0 || row == rows - 1);
        for col in (row % 2..cols).step_by(2) {
            if cols > 5 && (col == 0 || col == cols - 1 || (edge && col % 4 != 2)) {
                continue;
            }
            inspect(row * cols + col, &mut hits);
        }
    }

    // Use the hits themselves as a flood-fill queue. Isolated discoveries
    // cost at most eight neighbours, while a connected keyboard fills in.
    let mut next = 0;
    while next < hits.len() {
        let i = hits[next].0;
        next += 1;
        let (row, col) = (i / cols, i % cols);
        for r in row.saturating_sub(1)..=(row + 1).min(rows - 1) {
            for c in col.saturating_sub(1)..=(col + 1).min(cols - 1) {
                inspect(r * cols + c, &mut hits);
            }
        }
    }
    // Keep the same first hit for elements that span several cells.
    if full {
        for i in 0..rows * cols {
            inspect(i, &mut hits);
        }
    }
    // A change of sampling order should not renumber the generated AX
    // paths of adjacent controls. Group their actual centers into rows.
    hits.sort_by_key(|(_, hit)| {
        let [x, y] = hit.center;
        (
            (y / PITCH).round() as i64,
            x.round() as i64,
            y.round() as i64,
        )
    });
    hits.into_iter().map(|(_, hit)| hit.value).collect()
}

#[cfg(test)]
mod tests {
    use super::{Hit, compact_leaf};
    use std::collections::HashSet;

    fn sample<T>(
        w: f64,
        h: f64,
        full: bool,
        mut probe: impl FnMut(f64, f64) -> Option<T>,
    ) -> Vec<T> {
        super::discover(w, h, full, |x, y| {
            probe(x, y).map(|value| Hit {
                center: [x, y],
                value,
            })
        })
    }

    #[test]
    fn use_control_centers_even_when_probes_arrive_in_reverse_order() {
        let mut centers = [[310., 32.5], [155., 32.], [82., 33.]].into_iter();
        let hits = super::discover(402., 874., false, |_, _| {
            let center = centers.next()?;
            Some(Hit {
                center,
                value: center[0],
            })
        });
        assert_eq!(hits, [82., 155., 310.]);
    }

    #[test]
    fn cover_corner_buttons_on_different_phone_sizes() {
        for (w, h) in [
            (320., 568.),
            (375., 667.),
            (390., 844.),
            (402., 874.),
            (430., 932.),
            (440., 956.),
        ] {
            let mut corners = HashSet::new();
            sample(w, h, false, |x, y| {
                if (x < 44. || x >= w - 44.) && (y < 44. || y >= h - 44.) {
                    corners.insert((x < 44., y < 44.));
                }
                None::<()>
            });
            assert_eq!(corners.len(), 4, "{w} × {h}");
        }
    }

    #[test]
    fn scale_the_grid_without_truncating_the_far_edge() {
        for (w, h) in [
            (390., 844.),
            (2048., 1024.),
            (1024., 2048.),
            (f64::MAX, f64::MAX),
        ] {
            let mut points = HashSet::new();
            let hits = sample(w, h, true, |x, y| {
                assert!((0.0..w).contains(&x) && (0.0..h).contains(&y));
                assert!(points.insert((x.to_bits(), y.to_bits())));
                Some((x / w, y / h))
            });
            assert!(hits.len() <= 585);
            assert!(hits.contains(&(0.5, 0.5)));
            assert!(hits.iter().any(|&(x, y)| x > 0.95 && y > 0.95));
        }
        for invalid in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(sample(invalid, 844., true, |_, _| Some(())).is_empty());
            assert!(sample(390., invalid, false, |_, _| Some(())).is_empty());
        }
        assert_eq!(sample(1., 1., false, |x, y| Some((x, y))), [(0.5, 0.5)]);
    }

    #[test]
    fn follow_hits_backwards_once_and_preserve_screen_order() {
        let run = |full| {
            let mut visits = Vec::new();
            let hits = sample(160., 160., full, |x, y| {
                let cell = (x as usize / 32, y as usize / 32);
                assert!(!visits.contains(&cell));
                visits.push(cell);
                matches!(cell, (3, 0) | (4, 0..=2)).then_some(cell)
            });
            (visits, hits)
        };
        let (visits, hits) = run(false);
        let (all, expected) = run(true);
        assert!(all.starts_with(&visits));
        assert!(visits.len() < all.len());
        assert_eq!(hits, [(3, 0), (4, 0), (4, 1), (4, 2)]);
        assert_eq!(hits, expected);
    }

    #[test]
    fn isolated_controls_have_broad_initial_coverage() {
        // An isolated control has no neighbouring hits to help find it.
        // Count integer top-left positions containing at least one seed.
        for (size, minimum_percent) in [(24, 25), (32, 45), (44, 78), (56, 95)] {
            let cols = 402 - size + 1;
            let rows = 874 - size + 1;
            let mut covered = vec![false; cols * rows];
            sample(402., 874., false, |x, y| {
                let (x, y) = (x as usize, y as usize);
                for row in y.saturating_sub(size - 1)..=y.min(rows - 1) {
                    for col in x.saturating_sub(size - 1)..=x.min(cols - 1) {
                        covered[row * cols + col] = true;
                    }
                }
                None::<()>
            });
            let hits = covered.iter().filter(|&&hit| hit).count();
            assert!(hits * 100 >= covered.len() * minimum_percent, "{size} pt");
            println!(
                "{}",
                serde_json::json!({"side":size,"detected":hits,"placements":covered.len()})
            );
        }
    }

    #[test]
    fn skip_wide_fields_but_search_inside_large_surfaces() {
        assert!(compact_leaf(370., 48.));
        assert!(!compact_leaf(402., 168.));
        assert!(!compact_leaf(220., 220.));
    }

    // Deterministic work budgets. An empty background, a floating strip and
    // a keyboard all expose different amounts of content outside the tree.
    #[test]
    fn probe_budgets_and_hit_parity() {
        for (scenario, first, last, max) in [
            ("empty", 27, 27, 145),
            ("toolbar", 11, 13, 180),
            ("keyboard", 18, 27, 225),
            ("dense", 0, 27, 351),
        ] {
            let run = |full| {
                let mut calls = 0;
                let hits = sample(402., 874., full, |x, y| {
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
            assert_eq!(expected.len(), (last - first) * 13);
            assert_eq!(expected, hits, "{scenario}");
            assert!(calls <= max, "{scenario} used {calls} probes, budget {max}");
            println!(
                "{}",
                serde_json::json!({"scenario":scenario,"exhaustive":reference,"adaptive":calls,"hits":hits.len(),"budget":max})
            );
        }
    }
}
