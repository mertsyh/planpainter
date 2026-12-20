//! Ink regions (task 4.12): cut walls drawn with hatch poché, columns and
//! other thick ink masses become paintable regions.
//!
//! At usual resolutions a hatched wall is solid ink, and where its hatch
//! leaves paper cells they are smaller than the minimum region area, so the
//! wall had no region at all. Here ink counts, and so does every cell
//! dropped for being small that is too thin to hold the square below (a
//! hatch sliver). A dropped cell that does hold it (the seat of a chair
//! symbol, the bowl of a basin) stays paper, so small closed symbols do not
//! turn solid. A morphological opening with a `(2·half + 1)²` square keeps
//! the parts of that ink at least as thick as the square; thin lines, text
//! and symbols disappear. Each
//! 4-connected piece of the opening at least `min_area` pixels large becomes
//! a new region with `ink = true`, numbered after the free-space regions in
//! raster order, so free-space ids do not change.
//!
//! A square keeps the corners of axis-aligned walls exact; a wall at 45°
//! must be √2 times thicker to pass. Ink regions stay outside containment:
//! a column inside a room is not the room's child, so painting the room
//! never paints the column, and a wall ring never becomes a room's parent.

use crate::{MAX_REGIONS, VisionError};
use planpaint_domain::Region;

/// Marks `out[i]` when the window of `half` pixels on both sides of `i`
/// along one line (`len` pixels, `stride` apart, from `start`) holds only
/// `true` pixels of `inp`.
fn erode_line(
    inp: &[bool],
    out: &mut [bool],
    start: usize,
    stride: usize,
    len: usize,
    half: usize,
) {
    let span = 2 * half + 1;
    let mut run = 0usize;
    for k in 0..len {
        out[start + k * stride] = false;
    }
    for k in 0..len {
        run = if inp[start + k * stride] { run + 1 } else { 0 };
        if run >= span {
            out[start + (k - half) * stride] = true;
        }
    }
}

/// Marks `out[i]` when some `true` pixel of `inp` lies within `half` pixels
/// of `i` along one line.
fn dilate_line(
    inp: &[bool],
    out: &mut [bool],
    start: usize,
    stride: usize,
    len: usize,
    half: usize,
) {
    // Distance to the nearest earlier and later `true` pixel.
    let mut last: Option<usize> = None;
    for k in 0..len {
        if inp[start + k * stride] {
            last = Some(k);
        }
        out[start + k * stride] = last.is_some_and(|l| k - l <= half);
    }
    let mut next: Option<usize> = None;
    for k in (0..len).rev() {
        if inp[start + k * stride] {
            next = Some(k);
        }
        if next.is_some_and(|n| n - k <= half) {
            out[start + k * stride] = true;
        }
    }
}

/// Opening of `mask` with a `(2·half + 1)²` square: the union of all such
/// squares that fit inside `mask`.
pub(crate) fn open_square(mask: &[bool], w: usize, h: usize, half: usize) -> Vec<bool> {
    let mut a = vec![false; w * h];
    let mut b = vec![false; w * h];
    for y in 0..h {
        erode_line(mask, &mut a, y * w, 1, w, half);
    }
    for x in 0..w {
        erode_line(&a, &mut b, x, w, h, half);
    }
    for y in 0..h {
        dilate_line(&b, &mut a, y * w, 1, w, half);
    }
    for x in 0..w {
        dilate_line(&a, &mut b, x, w, h, half);
    }
    // The opening lies inside the mask; the AND only guards the reasoning.
    for (o, &m) in b.iter_mut().zip(mask) {
        *o &= m;
    }
    b
}

/// Clears from `mask` every 4-connected piece of `mask` that holds a pixel
/// of `keep_out`.
fn clear_pieces(mask: &mut [bool], keep_out: &[bool], w: usize, h: usize) {
    let mut stack = Vec::new();
    for seed in 0..w * h {
        if !(mask[seed] && keep_out[seed]) {
            continue;
        }
        mask[seed] = false;
        stack.push(seed);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let nbrs = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in nbrs.into_iter().flatten() {
                if mask[j] {
                    mask[j] = false;
                    stack.push(j);
                }
            }
        }
    }
}

/// Adds the ink regions of `labels` (0 = no region) to `regions` and labels
/// their pixels. `ink` marks the pixels at or above the ink threshold; the
/// other pixels without a region are dropped cells. `half` 0 turns the step
/// off.
pub(crate) fn add_ink_regions(
    labels: &mut [u32],
    ink: &[bool],
    w: usize,
    h: usize,
    regions: &mut Vec<Region>,
    half: u32,
    min_area: u32,
) -> Result<(), VisionError> {
    if half == 0 || w == 0 || h == 0 {
        return Ok(());
    }
    let half = half as usize;
    // Dropped cells; distinct cells never touch (ink lies between them), so
    // each 4-connected piece is one cell.
    let mut slivers: Vec<bool> = labels
        .iter()
        .zip(ink)
        .map(|(&l, &k)| l == 0 && !k)
        .collect();
    let roomy = open_square(&slivers, w, h, half);
    clear_pieces(&mut slivers, &roomy, w, h);
    drop(roomy);
    let solid: Vec<bool> = labels
        .iter()
        .zip(ink.iter().zip(&slivers))
        .map(|(&l, (&k, &s))| l == 0 && (k || s))
        .collect();
    drop(slivers);
    let mut thick = open_square(&solid, w, h, half);
    drop(solid);
    let mut stack = Vec::new();
    let mut pixels = Vec::new();
    for seed in 0..w * h {
        if !thick[seed] {
            continue;
        }
        // Flood one 4-connected piece, clearing it from `thick`.
        thick[seed] = false;
        stack.push(seed);
        pixels.clear();
        while let Some(i) = stack.pop() {
            pixels.push(i);
            let (x, y) = (i % w, i / w);
            let nbrs = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in nbrs.into_iter().flatten() {
                if thick[j] {
                    thick[j] = false;
                    stack.push(j);
                }
            }
        }
        if (pixels.len() as u64) < u64::from(min_area) {
            continue;
        }
        let id = u32::try_from(regions.len() + 1)
            .ok()
            .filter(|&id| id <= MAX_REGIONS)
            .ok_or(VisionError::WorkBudget)?;
        let mut bbox = [u32::MAX, u32::MAX, 0, 0];
        for &i in &pixels {
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            labels[i] = id;
            bbox[0] = bbox[0].min(x);
            bbox[1] = bbox[1].min(y);
            bbox[2] = bbox[2].max(x + 1);
            bbox[3] = bbox[3].max(y + 1);
        }
        regions.push(Region {
            id,
            area: pixels.len() as u64,
            bbox,
            touches_border: bbox[0] == 0
                || bbox[1] == 0
                || bbox[2] as usize == w
                || bbox[3] as usize == h,
            kept: true,
            parent: None,
            ink: true,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brute_open(mask: &[bool], w: usize, h: usize, half: usize) -> Vec<bool> {
        let fits = |cx: usize, cy: usize| {
            cx >= half
                && cy >= half
                && cx + half < w
                && cy + half < h
                && (cy - half..=cy + half).all(|y| (cx - half..=cx + half).all(|x| mask[y * w + x]))
        };
        let mut out = vec![false; w * h];
        for cy in 0..h {
            for cx in 0..w {
                if fits(cx, cy) {
                    for y in cy - half..=cy + half {
                        for x in cx - half..=cx + half {
                            out[y * w + x] = true;
                        }
                    }
                }
            }
        }
        out
    }

    #[test]
    fn opening_matches_brute_force() {
        let (w, h) = (23, 17);
        let mut seed = 12345u64;
        for half in 0..4 {
            for density in [50u64, 75, 90] {
                let mask: Vec<bool> = (0..w * h)
                    .map(|_| {
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        (seed >> 33) % 100 < density
                    })
                    .collect();
                assert_eq!(
                    open_square(&mask, w, h, half),
                    brute_open(&mask, w, h, half),
                    "half {half} density {density}"
                );
            }
        }
    }

    /// 60 x 30 canvas from rows of characters: `.` free space (region 1),
    /// `#` ink, `o` a dropped cell (no region, not ink).
    fn canvas(rows: &[&str]) -> (Vec<u32>, Vec<bool>, usize, usize) {
        let (w, h) = (rows[0].len(), rows.len());
        let mut labels = Vec::with_capacity(w * h);
        let mut ink = Vec::with_capacity(w * h);
        for row in rows {
            assert_eq!(row.len(), w);
            for c in row.bytes() {
                labels.push(u32::from(c == b'.'));
                ink.push(c == b'#');
            }
        }
        (labels, ink, w, h)
    }

    fn free_space() -> Vec<Region> {
        vec![Region {
            id: 1,
            area: 0,
            bbox: [0, 0, 1, 1],
            touches_border: true,
            kept: true,
            parent: None,
            ink: false,
        }]
    }

    /// Fills `[x0, x1) x [y0, y1)` of `rows` with `c`.
    fn fill(rows: &mut [Vec<u8>], x0: usize, y0: usize, x1: usize, y1: usize, c: u8) {
        for row in &mut rows[y0..y1] {
            row[x0..x1].fill(c);
        }
    }

    #[test]
    fn thick_ink_becomes_regions_and_lines_do_not() {
        let mut rows = vec![vec![b'.'; 60]; 30];
        fill(&mut rows, 5, 5, 17, 13, b'#'); // column
        fill(&mut rows, 20, 2, 21, 28, b'#'); // hairline
        fill(&mut rows, 25, 2, 28, 28, b'#'); // 3 px line
        // Hatched wall: ink with 1 px dropped slivers every other column.
        fill(&mut rows, 32, 4, 44, 12, b'#');
        for x in (33..43).step_by(2) {
            fill(&mut rows, x, 5, x + 1, 11, b'o');
        }
        // Chair: a 2 px ink frame around a dropped 8 x 8 seat.
        fill(&mut rows, 32, 16, 44, 28, b'#');
        fill(&mut rows, 34, 18, 42, 26, b'o');
        let rows: Vec<String> = rows
            .into_iter()
            .map(|r| String::from_utf8(r).unwrap())
            .collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let (mut labels, ink, w, h) = canvas(&rows);
        let mut regions = free_space();
        add_ink_regions(&mut labels, &ink, w, h, &mut regions, 2, 20).unwrap();
        assert_eq!(regions.len(), 3, "{regions:?}");
        // Raster order of the first pixel: the wall (row 4) comes first.
        let r = &regions[2];
        assert_eq!((r.id, r.area, r.bbox, r.ink), (3, 96, [5, 5, 17, 13], true));
        assert!(!r.touches_border && r.parent.is_none());
        assert_eq!(labels[5 * w + 5], 3, "corners stay exact");
        assert_eq!(labels[10 * w + 20], 0, "the hairline stays ink");
        assert_eq!(labels[10 * w + 26], 0, "a line thinner than 5 px stays ink");
        let wall = &regions[1];
        assert_eq!(
            (wall.area, wall.bbox),
            (96, [32, 4, 44, 12]),
            "slivers included"
        );
        assert_eq!(labels[7 * w + 33], 2);
        assert!(
            labels[16 * w..].iter().all(|&l| l <= 1),
            "a chair frame around a roomy seat stays ink"
        );
        // Below the minimum area: nothing.
        let (mut l2, ink2, ..) = canvas(&rows);
        let mut regions2 = free_space();
        add_ink_regions(&mut l2, &ink2, w, h, &mut regions2, 2, 97).unwrap();
        assert_eq!(regions2.len(), 1);
        // Off.
        add_ink_regions(&mut l2, &ink2, w, h, &mut regions2, 0, 1).unwrap();
        assert_eq!(regions2.len(), 1);
    }
}
