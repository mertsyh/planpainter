//! Reference composition (task 3.3, ADR 0002 decision 6): 8-bit
//! sRGB-encoded Multiply of solid fills over the rendered page.
//!
//! Each output pixel takes the last fill that covers it (later paints
//! replace earlier ones, they do not stack). The fill is blended as
//! `out = base · (1 − a) + base · colour / 255 · a` per channel and rounded
//! to the nearest integer. Multiply keeps ink: black stays black under any
//! colour, so lines and text remain visible, and pixels no fill covers keep
//! their grey value.

use crate::{CropMask, Gray8, Result, Rgb8};

/// One solid fill: a mask on an analysis canvas drawn over a page rendered
/// at another (or the same) resolution.
#[derive(Clone, Copy, Debug)]
pub struct Fill<'a> {
    pub mask: &'a CropMask,
    /// Mask pixels per output pixel: analysis dpi / output dpi.
    pub scale: f64,
    pub color: [u8; 3],
    /// In `[0, 1]`.
    pub opacity: f64,
}

/// The mask pixel holding the centre of output coordinate `v`.
fn source(v: u32, scale: f64) -> u32 {
    ((f64::from(v) + 0.5) * scale).floor() as u32
}

/// Output coordinates whose centres map into the mask range `[a0, a1)`.
fn output_range(a0: u32, a1: u32, scale: f64, limit: u32) -> std::ops::Range<u32> {
    let lo = ((f64::from(a0) / scale - 0.5).floor().max(0.0) as u32).min(limit);
    let hi = ((f64::from(a1) / scale + 0.5).ceil().max(0.0) as u32).min(limit);
    lo..hi
}

/// Which fill (1-based, 0 for none) covers each output pixel.
pub fn top_fill(width: u32, height: u32, fills: &[Fill<'_>]) -> Vec<u32> {
    let mut top = vec![0u32; width as usize * height as usize];
    for (i, f) in fills.iter().enumerate() {
        mark_fill(&mut top, width, height, f.mask, f.scale, i as u32 + 1);
    }
    top
}

/// Writes `index` into `top` (a `width × height` grid) wherever `mask`,
/// drawn at `scale` mask pixels per output pixel, covers a pixel centre.
/// Lets a caller compose fills one at a time without keeping their masks.
pub fn mark_fill(
    top: &mut [u32],
    width: u32,
    height: u32,
    mask: &CropMask,
    scale: f64,
    index: u32,
) {
    if !(scale.is_finite() && scale > 0.0) || top.len() != width as usize * height as usize {
        return;
    }
    let [x0, y0, x1, y1] = mask.bbox();
    for y in output_range(y0, y1, scale, height) {
        let sy = source(y, scale);
        let row = &mut top[y as usize * width as usize..][..width as usize];
        for x in output_range(x0, x1, scale, width) {
            if mask.contains(source(x, scale), sy) {
                row[x as usize] = index;
            }
        }
    }
}

/// Composes over the grey page from a precomputed `top` grid (see
/// [`mark_fill`]); `colors[i - 1]` is the colour and opacity of index `i`.
pub fn compose_top(base: &Gray8, top: &[u32], colors: &[([u8; 3], f64)]) -> Result<Rgb8> {
    let data = base
        .data()
        .iter()
        .zip(top)
        .map(|(&g, &t)| match colors.get((t as usize).wrapping_sub(1)) {
            None => [g; 3],
            Some(&(c, a)) => c.map(|k| multiply(g, k, a)),
        })
        .collect();
    Rgb8::new(base.width(), base.height(), data)
}

/// Multiply blend of one channel.
pub fn multiply(base: u8, color: u8, opacity: f64) -> u8 {
    let b = f64::from(base);
    let blended = b * f64::from(color) / 255.0;
    let a = opacity.clamp(0.0, 1.0);
    (b * (1.0 - a) + blended * a).round() as u8
}

/// Composes `fills` (oldest first) over the grey page.
pub fn compose_multiply(base: &Gray8, fills: &[Fill<'_>]) -> Result<Rgb8> {
    let (w, h) = (base.width(), base.height());
    let top = top_fill(w, h, fills);
    let colors: Vec<_> = fills.iter().map(|f| (f.color, f.opacity)).collect();
    compose_top(base, &top, &colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mask;

    fn crop(x0: u32, y0: u32, w: u32, h: u32) -> CropMask {
        CropMask::new(x0, y0, Mask::new(w, h, vec![1; (w * h) as usize]).unwrap()).unwrap()
    }

    #[test]
    fn multiply_keeps_ink_and_white_takes_the_colour() {
        assert_eq!(multiply(0, 200, 1.0), 0, "ink stays black");
        assert_eq!(multiply(255, 200, 1.0), 200);
        assert_eq!(multiply(255, 200, 0.0), 255);
        assert_eq!(multiply(255, 100, 0.5), 178, "255 - 77.5, rounded");
        assert_eq!(multiply(128, 128, 1.0), 64);
    }

    #[test]
    fn later_fills_replace_earlier_ones() {
        let base = Gray8::new(4, 1, vec![255, 255, 0, 255]).unwrap();
        let a = crop(0, 0, 3, 1);
        let b = crop(1, 0, 3, 1);
        let fills = [
            Fill {
                mask: &a,
                scale: 1.0,
                color: [255, 0, 0],
                opacity: 1.0,
            },
            Fill {
                mask: &b,
                scale: 1.0,
                color: [0, 0, 255],
                opacity: 1.0,
            },
        ];
        let out = compose_multiply(&base, &fills).unwrap();
        assert_eq!(
            out.data(),
            [[255, 0, 0], [0, 0, 255], [0, 0, 0], [0, 0, 255]]
        );
    }

    #[test]
    fn masks_scale_to_the_output() {
        // A 2 x 2 mask at half the output resolution covers 4 x 4 pixels.
        let m = crop(1, 1, 2, 2);
        let fills = [Fill {
            mask: &m,
            scale: 0.5,
            color: [10, 20, 30],
            opacity: 1.0,
        }];
        let top = top_fill(8, 8, &fills);
        let covered: Vec<(u32, u32)> = (0..64)
            .filter(|i| top[*i as usize] == 1)
            .map(|i| (i % 8, i / 8))
            .collect();
        assert_eq!(covered.len(), 16);
        assert!(
            covered
                .iter()
                .all(|&(x, y)| (2..6).contains(&x) && (2..6).contains(&y))
        );
        // Twice the output resolution: 2 x 2 mask pixels per output pixel.
        let m = crop(2, 2, 4, 4);
        let fills = [Fill {
            mask: &m,
            scale: 2.0,
            color: [0; 3],
            opacity: 1.0,
        }];
        assert_eq!(
            top_fill(5, 5, &fills).iter().filter(|&&t| t == 1).count(),
            4
        );
    }
}
