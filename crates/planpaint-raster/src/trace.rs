//! Exact outlines of pixel sets (task 3.9).
//!
//! The outline follows pixel edges, so the polygons cover exactly the
//! pixels of the set: filled with the even-odd rule they reproduce the mask
//! at its own resolution and stay sharp at any zoom. Every boundary edge is
//! used once, oriented with the set on its right in y-down coordinates
//! (outer rings clockwise on screen, holes counter-clockwise); straight runs
//! are merged into one segment.

use std::collections::HashMap;

/// Up to two edges leave one corner (two pixels touching diagonally).
type Outgoing = [u32; 2];
const NONE: u32 = u32::MAX;

/// Number of boundary edges [`outline`] would trace: lets a caller hold
/// the tracing to a memory budget before allocating anything.
pub fn edge_count(bbox: [u32; 4], inside: impl Fn(u32, u32) -> bool) -> u64 {
    let [x0, y0, x1, y1] = bbox;
    let is_in = |x: i64, y: i64| {
        x >= i64::from(x0)
            && y >= i64::from(y0)
            && x < i64::from(x1)
            && y < i64::from(y1)
            && inside(x as u32, y as u32)
    };
    let mut n = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            if inside(x, y) {
                let (xi, yi) = (i64::from(x), i64::from(y));
                n += [(0, -1), (1, 0), (0, 1), (-1, 0)]
                    .iter()
                    .filter(|&&(dx, dy)| !is_in(xi + dx, yi + dy))
                    .count() as u64;
            }
        }
    }
    n
}

/// Closed rings on pixel corners `[x, y]` around the pixels of
/// `[x0, y0, x1, y1)` for which `inside` holds; pixels outside the box
/// count as outside. Deterministic for a given input.
pub fn outline(bbox: [u32; 4], inside: impl Fn(u32, u32) -> bool) -> Vec<Vec<[u32; 2]>> {
    let [x0, y0, x1, y1] = bbox;
    let is_in = |x: i64, y: i64| {
        x >= i64::from(x0)
            && y >= i64::from(y0)
            && x < i64::from(x1)
            && y < i64::from(y1)
            && inside(x as u32, y as u32)
    };
    let mut edges: Vec<([u32; 2], [u32; 2])> = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            if !inside(x, y) {
                continue;
            }
            let (xi, yi) = (i64::from(x), i64::from(y));
            if !is_in(xi, yi - 1) {
                edges.push(([x, y], [x + 1, y]));
            }
            if !is_in(xi + 1, yi) {
                edges.push(([x + 1, y], [x + 1, y + 1]));
            }
            if !is_in(xi, yi + 1) {
                edges.push(([x + 1, y + 1], [x, y + 1]));
            }
            if !is_in(xi - 1, yi) {
                edges.push(([x, y + 1], [x, y]));
            }
        }
    }
    let mut from: HashMap<[u32; 2], Outgoing> = HashMap::with_capacity(edges.len());
    for (i, (a, _)) in edges.iter().enumerate() {
        let slot = from.entry(*a).or_insert([NONE; 2]);
        if slot[0] == NONE {
            slot[0] = i as u32;
        } else {
            slot[1] = i as u32;
        }
    }
    let mut used = vec![false; edges.len()];
    let mut rings = Vec::new();
    for start in 0..edges.len() {
        if used[start] {
            continue;
        }
        let mut ring = Vec::new();
        let mut e = start;
        loop {
            used[e] = true;
            ring.push(edges[e].0);
            let next = from[&edges[e].1]
                .into_iter()
                .find(|&n| n != NONE && !used[n as usize]);
            match next {
                Some(n) => e = n as usize,
                None => break, // back at the ring's first corner
            }
        }
        rings.push(simplify(ring));
    }
    rings
}

/// Drops corners where the ring goes straight on.
fn simplify(ring: Vec<[u32; 2]>) -> Vec<[u32; 2]> {
    let n = ring.len();
    let dir = |a: [u32; 2], b: [u32; 2]| {
        (
            i64::from(b[0]) - i64::from(a[0]),
            i64::from(b[1]) - i64::from(a[1]),
        )
    };
    let sign = |d: (i64, i64)| (d.0.signum(), d.1.signum());
    (0..n)
        .filter(|&i| {
            let (p, c, q) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
            sign(dir(p, c)) != sign(dir(c, q))
        })
        .map(|i| ring[i])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twice the signed area (shoelace), positive for clockwise on screen.
    fn area2(ring: &[[u32; 2]]) -> i64 {
        let n = ring.len();
        (0..n)
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                i64::from(a[0]) * i64::from(b[1]) - i64::from(b[0]) * i64::from(a[1])
            })
            .sum()
    }

    /// Even-odd point-in-rings test at a pixel centre.
    fn even_odd(rings: &[Vec<[u32; 2]>], x: u32, y: u32) -> bool {
        let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let mut inside = false;
        for r in rings {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let (ax, ay, bx, by) = (
                    f64::from(a[0]),
                    f64::from(a[1]),
                    f64::from(b[0]),
                    f64::from(b[1]),
                );
                if (ay > py) != (by > py) && px < ax + (py - ay) * (bx - ax) / (by - ay) {
                    inside = !inside;
                }
            }
        }
        inside
    }

    #[test]
    fn a_square_is_four_corners() {
        let rings = outline([2, 3, 5, 7], |_, _| true);
        assert_eq!(rings, [vec![[2, 3], [5, 3], [5, 7], [2, 7]]]);
        assert_eq!(area2(&rings[0]), 2 * 12);
        assert!(outline([0, 0, 4, 4], |_, _| false).is_empty());
    }

    #[test]
    fn holes_pinches_and_noise_reproduce_the_set_exactly() {
        // Pseudo-random masks, a ring with a hole, and two pixels touching
        // only at a corner.
        let mut cases: Vec<(u32, u32, Vec<bool>)> = Vec::new();
        let mut s = 12345u64;
        for _ in 0..20 {
            let mut m = vec![false; 13 * 11];
            for v in &mut m {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                *v = !(s >> 33).is_multiple_of(3);
            }
            cases.push((13, 11, m));
        }
        let mut ring = vec![true; 25];
        ring[12] = false;
        cases.push((5, 5, ring));
        cases.push((2, 2, vec![true, false, false, true]));
        for (w, h, m) in cases {
            let inside = |x: u32, y: u32| m[(y * w + x) as usize];
            let rings = outline([0, 0, w, h], inside);
            let corners: u64 = rings.iter().map(|r| r.len() as u64).sum();
            assert!(corners <= edge_count([0, 0, w, h], inside));
            let count = m.iter().filter(|&&v| v).count() as i64;
            let total: i64 = rings.iter().map(|r| area2(r)).sum();
            assert_eq!(total, 2 * count, "signed area equals the pixel count");
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(even_odd(&rings, x, y), inside(x, y), "({x}, {y})");
                }
            }
            assert_eq!(rings, outline([0, 0, w, h], inside), "deterministic");
        }
    }
}
