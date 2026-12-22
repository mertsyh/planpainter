//! Polygon rasterisation for manual shapes (ADR 0008): the even-odd rule at
//! pixel centres, so a shape covers the same pixels on every grid up to the
//! grid's own resolution.

use crate::{CropMask, Mask, Result};

/// The pixels of a `width` × `height` canvas whose centres lie inside the
/// closed `ring` (canvas pixels; the last point joins the first). `None`
/// when no pixel centre is inside.
pub fn polygon_mask(ring: &[[f64; 2]], width: u32, height: u32) -> Result<Option<CropMask>> {
    rings_mask(&[ring], width, height)
}

/// The union of several closed rings, each filled by the even-odd rule at
/// pixel centres, on a `width` × `height` canvas. One buffer the size of
/// the rings' bounding box clipped to the canvas is allocated, and spans are
/// written row by row, so memory stays at most one canvas whatever the
/// number of rings or points.
pub fn rings_mask(rings: &[&[[f64; 2]]], width: u32, height: u32) -> Result<Option<CropMask>> {
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let (mut b0, mut b1) = ([f64::MAX; 2], [f64::MIN; 2]);
    for ring in rings.iter().filter(|r| r.len() >= 3) {
        for p in *ring {
            for k in 0..2 {
                b0[k] = b0[k].min(p[k]);
                b1[k] = b1[k].max(p[k]);
            }
        }
    }
    // Pixels whose centre c + 0.5 lies in [min, max), clipped to the canvas.
    let span = |lo: f64, hi: f64, n: u32| {
        let a = (lo - 0.5).ceil().max(0.0);
        let b = (hi - 0.5).ceil().min(f64::from(n));
        (a < b).then_some((a as u32, b as u32))
    };
    let (Some((x0, x1)), Some((y0, y1))) = (span(b0[0], b1[0], width), span(b0[1], b1[1], height))
    else {
        return Ok(None);
    };
    let w = x1 - x0;
    let mut data = vec![0u8; w as usize * (y1 - y0) as usize];
    let mut xs: Vec<f64> = Vec::new();
    let mut any = false;
    for ring in rings.iter().filter(|r| r.len() >= 3) {
        let n = ring.len();
        // Only the rows this ring spans.
        let (lo, hi) = ring
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
        let Some((ry0, ry1)) = span(lo, hi, height) else {
            continue;
        };
        for y in ry0.max(y0)..ry1.min(y1) {
            let yc = f64::from(y) + 0.5;
            xs.clear();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if (a[1] <= yc && yc < b[1]) || (b[1] <= yc && yc < a[1]) {
                    xs.push(a[0] + (yc - a[1]) * (b[0] - a[0]) / (b[1] - a[1]));
                }
            }
            if xs.is_empty() {
                continue;
            }
            xs.sort_by(f64::total_cmp);
            let row = (y - y0) as usize * w as usize;
            for pair in xs.as_chunks::<2>().0 {
                if let Some((a, b)) = span(pair[0], pair[1], width) {
                    let (a, b) = (a.max(x0), b.min(x1));
                    if a < b {
                        data[row + (a - x0) as usize..row + (b - x0) as usize].fill(1);
                        any = true;
                    }
                }
            }
        }
    }
    if !any {
        return Ok(None);
    }
    // Trim to the covered pixels so the mask's box is tight.
    let rows: Vec<usize> = (0..(y1 - y0) as usize)
        .filter(|&r| data[r * w as usize..(r + 1) * w as usize].contains(&1))
        .collect();
    let (r0, r1) = (rows[0], rows[rows.len() - 1] + 1);
    let (mut c0, mut c1) = (w as usize, 0usize);
    for r in r0..r1 {
        let line = &data[r * w as usize..(r + 1) * w as usize];
        if let Some(f) = line.iter().position(|&v| v == 1) {
            c0 = c0.min(f);
            c1 = c1.max(line.iter().rposition(|&v| v == 1).unwrap_or(f) + 1);
        }
    }
    let tw = c1 - c0;
    let mut tight = Vec::with_capacity(tw * (r1 - r0));
    for r in r0..r1 {
        tight.extend_from_slice(&data[r * w as usize + c0..r * w as usize + c1]);
    }
    let mask = Mask::new(tw as u32, (r1 - r0) as u32, tight)?;
    Ok(Some(CropMask::new(x0 + c0 as u32, y0 + r0 as u32, mask)?))
}

/// The pixels in any of `masks`; `None` when there are none.
pub fn union(masks: Vec<CropMask>) -> Result<Option<CropMask>> {
    let mut it = masks.into_iter();
    let Some(first) = it.next() else {
        return Ok(None);
    };
    let rest: Vec<CropMask> = it.collect();
    if rest.is_empty() {
        return Ok(Some(first));
    }
    let mut b = first.bbox();
    for m in &rest {
        let c = m.bbox();
        b = [
            b[0].min(c[0]),
            b[1].min(c[1]),
            b[2].max(c[2]),
            b[3].max(c[3]),
        ];
    }
    let (w, h) = (b[2] - b[0], b[3] - b[1]);
    let mut data = vec![0u8; w as usize * h as usize];
    for m in std::iter::once(&first).chain(&rest) {
        let [x0, y0, x1, y1] = m.bbox();
        for y in y0..y1 {
            for x in x0..x1 {
                if m.contains(x, y) {
                    data[(y - b[1]) as usize * w as usize + (x - b[0]) as usize] = 1;
                }
            }
        }
    }
    Ok(Some(CropMask::new(b[0], b[1], Mask::new(w, h, data)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_cover_whole_pixels_by_centre() {
        let m = polygon_mask(&[[1.0, 1.0], [4.0, 1.0], [4.0, 3.0], [1.0, 3.0]], 10, 10)
            .unwrap()
            .unwrap();
        assert_eq!(m.bbox(), [1, 1, 4, 3]);
        assert_eq!(m.area(), 6);
        // Fractional edges: centres 1.5, 2.5 and 3.5 are in [1.4, 3.6).
        let m = polygon_mask(&[[1.4, 0.0], [3.6, 0.0], [3.6, 1.0], [1.4, 1.0]], 10, 10)
            .unwrap()
            .unwrap();
        assert_eq!((m.bbox(), m.area()), ([1, 0, 4, 1], 3));
    }

    #[test]
    fn concave_shapes_clip_to_the_canvas() {
        // An L, partly off the canvas on the left.
        let l = [
            [-2.0, 0.0],
            [6.0, 0.0],
            [6.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [-2.0, 6.0],
        ];
        let m = polygon_mask(&l, 5, 5).unwrap().unwrap();
        assert_eq!(m.bbox(), [0, 0, 5, 5]);
        assert!(m.contains(4, 1) && m.contains(1, 4) && !m.contains(3, 3));
        assert_eq!(m.area(), 2 * 5 + 3 * 2);
        assert!(polygon_mask(&l, 0, 5).unwrap().is_none());
        // Thinner than a pixel between centres.
        let sliver = [[0.6, 0.0], [1.4, 0.0], [1.4, 9.0], [0.6, 9.0]];
        assert!(polygon_mask(&sliver, 10, 10).unwrap().is_none());
    }

    #[test]
    fn rings_union_in_one_buffer() {
        let a: &[[f64; 2]] = &[[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]];
        let b: &[[f64; 2]] = &[[2.0, 2.0], [6.0, 2.0], [6.0, 4.0], [2.0, 4.0]];
        let far: &[[f64; 2]] = &[[1e6, 1e6], [1e6 + 5.0, 1e6], [1e6, 1e6 + 5.0]];
        let u = rings_mask(&[a, b, far], 20, 20).unwrap().unwrap();
        assert_eq!((u.bbox(), u.area()), ([0, 0, 6, 4], 9 + 8 - 1));
        assert!(rings_mask(&[far], 20, 20).unwrap().is_none());
    }

    #[test]
    fn unions_cover_every_mask_once() {
        let a = polygon_mask(&[[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]], 20, 20)
            .unwrap()
            .unwrap();
        let b = polygon_mask(&[[2.0, 2.0], [6.0, 2.0], [6.0, 4.0], [2.0, 4.0]], 20, 20)
            .unwrap()
            .unwrap();
        let u = union(vec![a, b]).unwrap().unwrap();
        assert_eq!(u.bbox(), [0, 0, 6, 4]);
        assert_eq!(u.area(), 9 + 8 - 1);
        assert!(union(vec![]).unwrap().is_none());
    }
}
