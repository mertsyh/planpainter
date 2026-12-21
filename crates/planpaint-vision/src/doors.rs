//! Doorway closure from drawn door swings (task Q5.2).
//!
//! An open doorway joins the two spaces it connects, and a door swing drawn
//! inside the opening touches both. CAD door blocks draw the swing as a
//! quarter arc centred on the hinge, with the open leaf as a straight line
//! (or thin rectangle) from the hinge to one end of the arc. The closed leaf
//! lies along the wall: from the hinge to the arc's other end. That line is
//! returned as a barrier, so the doorway is closed at the wall face and the
//! swing belongs to the room it opens into (V.1 merges it there).
//!
//! Evidence is a hint (1.10): a barrier is only proposed where both the arc
//! and its leaf are drawn, so curved walls and rounded furniture, which have
//! no leaf from their centre, are left alone. Hidden optional content is
//! still extracted, so a door on a hidden layer may close its opening.

use planpaint_domain::{PageEvidence, VectorPath};

/// Smallest and largest door leaf in page points: about 0.25 m at 1:100
/// up to 1.4 m at 1:50, or 0.6 m at 1:20.
pub const DOOR_RADIUS_PT: (f64, f64) = (12.0, 120.0);

/// Fewest flattened points of an arc (a Bézier quarter is flattened into
/// many more; two or three points are a straight segment).
const MIN_ARC_POINTS: usize = 4;

/// How far the barrier reaches past each end, in points, so that it meets
/// the jambs even when a door frame leaves a hairline gap.
const REACH_PT: f64 = 2.5;

/// How close a leaf must come to the arc's open end, in points.
const LEAF_TOL: f64 = 2.5;

/// Most swing candidates examined on one page (bounds the work on dense
/// sheets; a door plan has tens to a few hundred).
const MAX_ARCS: usize = 5_000;

type P = [f64; 2];

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Leaf candidates: subpaths whose points all lie within 3 pt of the line
/// through their two ends, at least `DOOR_RADIUS_PT.0` long (leaf lines and
/// thin leaf rectangles). Judged by shape, not by the path's `curved` flag,
/// so a leaf drawn in the same path object as its arc is found too. Each
/// comes with its box grown by `LEAF_TOL`, for a quick rejection.
fn straight(paths: &[VectorPath]) -> Vec<(Vec<P>, [f64; 4])> {
    let mut out = Vec::new();
    for s in paths.iter().flat_map(|v| v.subpaths.iter()) {
        if s.len() > 8 {
            continue;
        }
        let pts: Vec<P> = s.iter().map(|q| [q.x, q.y]).collect();
        let (mut a, mut b, mut len) = (pts[0], pts[0], 0.0);
        for &x in &pts {
            for &y in &pts {
                if dist(x, y) > len {
                    (a, b, len) = (x, y, dist(x, y));
                }
            }
        }
        if len < DOOR_RADIUS_PT.0 {
            continue;
        }
        let thin = pts.iter().all(|&q| {
            ((b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])).abs() / len <= 3.0
        });
        if thin {
            let bbox = pts
                .iter()
                .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, q| {
                    [
                        r[0].min(q[0]),
                        r[1].min(q[1]),
                        r[2].max(q[0]),
                        r[3].max(q[1]),
                    ]
                });
            let g = LEAF_TOL;
            out.push((pts, [bbox[0] - g, bbox[1] - g, bbox[2] + g, bbox[3] + g]));
        }
    }
    out
}

/// The hinge of a swing whose open leaf ends at `open`: the far end of a
/// straight subpath that starts there, if the arc `pts` turns around it.
/// Door blocks are often scaled unevenly, so the two radii may differ by a
/// quarter and the swing need not be exactly 90°.
fn hinge(leaves: &[(Vec<P>, [f64; 4])], pts: &[P], open: P, closed: P) -> Option<P> {
    let tol = LEAF_TOL;
    leaves.iter().find_map(|(leaf, bbox)| {
        if open[0] < bbox[0] || open[0] > bbox[2] || open[1] < bbox[1] || open[1] > bbox[3] {
            return None;
        }
        if !leaf.iter().any(|&q| dist(q, open) <= tol) {
            return None;
        }
        // The far end of the leaf; of a leaf rectangle's two far corners,
        // the one the arc turns around most evenly.
        let far = leaf.iter().map(|&q| dist(q, open)).fold(0.0, f64::max);
        let spread = |q: P| {
            let d = pts.iter().map(|&p| dist(p, q));
            d.clone().fold(f64::MIN, f64::max) - d.fold(f64::MAX, f64::min)
        };
        let h = *leaf
            .iter()
            .filter(|&&q| dist(q, open) >= 0.9 * far)
            .min_by(|&&x, &&y| spread(x).total_cmp(&spread(y)))?;
        let (ro, rc) = (dist(h, open), dist(h, closed));
        if !(DOOR_RADIUS_PT.0..=DOOR_RADIUS_PT.1).contains(&ro)
            || !(0.75..=1.33).contains(&(rc / ro))
        {
            return None;
        }
        // The leaf and the closed position: 60° to 105° apart.
        let (u, v) = (
            [open[0] - h[0], open[1] - h[1]],
            [closed[0] - h[0], closed[1] - h[1]],
        );
        let cos = (u[0] * v[0] + u[1] * v[1]) / (ro * rc);
        if !(-0.26..=0.5).contains(&cos) {
            return None;
        }
        // Every arc point lies between the radii, bulging away from the hinge.
        let (lo, hi) = (0.85 * ro.min(rc), 1.15 * ro.max(rc));
        let around = pts.iter().all(|&p| (lo..=hi).contains(&dist(p, h)));
        let mid = [(open[0] + closed[0]) / 2.0, (open[1] + closed[1]) / 2.0];
        let bulge = dist(pts[pts.len() / 2], h) > dist(mid, h) + 0.1 * ro;
        (around && bulge).then_some(h)
    })
}

/// Barriers `[x0, y0, x1, y1]` (page points) closing every doorway whose
/// door is drawn as a swing arc with its leaf: from the hinge to the arc's
/// closed end, a little past both. In evidence order, without duplicates.
pub fn door_barriers(evidence: &PageEvidence) -> Vec<[f64; 4]> {
    let leaves = straight(&evidence.paths);
    let mut out: Vec<[f64; 4]> = Vec::new();
    let mut arcs = 0usize;
    for path in evidence.paths.iter().filter(|v| v.curved) {
        for sub in &path.subpaths {
            if sub.len() < MIN_ARC_POINTS {
                continue;
            }
            arcs += 1;
            if arcs > MAX_ARCS {
                return out;
            }
            let pts: Vec<P> = sub.iter().map(|q| [q.x, q.y]).collect();
            let (a, b) = (pts[0], pts[pts.len() - 1]);
            // The leaf marks the open end; the barrier runs to the other.
            let (h, closed) = match (hinge(&leaves, &pts, a, b), hinge(&leaves, &pts, b, a)) {
                (Some(h), None) => (h, b),
                (None, Some(h)) => (h, a),
                _ => continue,
            };
            let len = dist(h, closed);
            let d = [(closed[0] - h[0]) / len, (closed[1] - h[1]) / len];
            let bar = [
                h[0] - d[0] * REACH_PT,
                h[1] - d[1] * REACH_PT,
                closed[0] + d[0] * REACH_PT,
                closed[1] + d[1] * REACH_PT,
            ];
            if !out
                .iter()
                .any(|o| o.iter().zip(&bar).all(|(x, y)| (x - y).abs() < 0.5))
            {
                out.push(bar);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use planpaint_domain::{Page, Point};

    fn path(points: &[P], curved: bool) -> VectorPath {
        VectorPath {
            subpaths: vec![
                points
                    .iter()
                    .map(|p| Point::<Page>::new(p[0], p[1]))
                    .collect(),
            ],
            stroke: None,
            fill: None,
            clipped: false,
            curved,
        }
    }

    /// A quarter arc of radius `r` around `c` from angle `a0` to `a1` (deg).
    fn arc(c: P, r: f64, a0: f64, a1: f64) -> Vec<P> {
        (0..=16)
            .map(|i| {
                let t = (a0 + (a1 - a0) * f64::from(i) / 16.0).to_radians();
                [c[0] + r * t.cos(), c[1] + r * t.sin()]
            })
            .collect()
    }

    #[test]
    fn a_swing_with_its_leaf_closes_along_the_wall() {
        // Plan 09's door: hinge (911.4, 783.2), r 54.4, closed along +x,
        // open leaf a thin rectangle along +y.
        let c = [911.4, 783.2];
        let ev = PageEvidence {
            paths: vec![
                path(&arc(c, 54.4, 0.0, 90.0), true),
                path(
                    &[
                        [911.4, 783.2],
                        [913.7, 783.2],
                        [913.7, 837.6],
                        [911.4, 837.6],
                        [911.4, 783.2],
                    ],
                    false,
                ),
            ],
            chars: vec![],
        };
        let b = door_barriers(&ev);
        assert_eq!(b.len(), 1);
        let b = b[0];
        assert!(
            (b[1] - 783.2).abs() < 0.01 && (b[3] - 783.2).abs() < 0.01,
            "{b:?}"
        );
        assert!(
            (b[0] - 908.9).abs() < 0.01 && (b[2] - 968.3).abs() < 0.01,
            "{b:?}"
        );
    }

    #[test]
    fn a_leaf_in_the_same_path_as_its_arc_is_found() {
        // Codex Q5 review: one path object strokes the swing and the leaf.
        let c = [100.0, 100.0];
        let mut both = path(&arc(c, 40.0, 0.0, 90.0), true);
        both.subpaths
            .push(vec![Point::new(100.0, 100.0), Point::new(100.0, 140.0)]);
        let b = door_barriers(&PageEvidence {
            paths: vec![both],
            chars: vec![],
        });
        assert_eq!(b.len(), 1, "{b:?}");
        assert!(
            (b[0][1] - 100.0).abs() < 0.01 && (b[0][2] - 142.5).abs() < 0.01,
            "{b:?}"
        );
    }

    #[test]
    fn arcs_without_a_leaf_or_not_a_quarter_are_ignored() {
        let c = [100.0, 100.0];
        let lone = PageEvidence {
            paths: vec![path(&arc(c, 40.0, 0.0, 90.0), true)],
            chars: vec![],
        };
        assert!(door_barriers(&lone).is_empty(), "a curved wall has no leaf");
        let half = PageEvidence {
            paths: vec![
                path(&arc(c, 40.0, 0.0, 180.0), true),
                path(&[c, [140.0, 100.0]], false),
            ],
            chars: vec![],
        };
        assert!(door_barriers(&half).is_empty(), "not a quarter");
        let tiny = PageEvidence {
            paths: vec![
                path(&arc(c, 5.0, 0.0, 90.0), true),
                path(&[c, [100.0, 105.0]], false),
            ],
            chars: vec![],
        };
        assert!(door_barriers(&tiny).is_empty(), "a rounded corner");
        // A door block scaled unevenly: leaf 40, opening 45 (an ellipse).
        let ellipse: Vec<P> = (0..=16)
            .map(|i| {
                let t = (90.0 * f64::from(i) / 16.0f64).to_radians();
                [100.0 + 45.0 * t.cos(), 100.0 + 40.0 * t.sin()]
            })
            .collect();
        let scaled = PageEvidence {
            paths: vec![path(&ellipse, true), path(&[c, [100.0, 140.0]], false)],
            chars: vec![],
        };
        let b = door_barriers(&scaled);
        assert_eq!(b.len(), 1);
        assert!(
            (b[0][0] - 97.5).abs() < 0.01 && (b[0][2] - 147.5).abs() < 0.01,
            "{b:?}"
        );
    }
}
