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

/// Grows painted areas of `top` into the ink next to them, `radius` pixels
/// (8-neighbourhood, one pixel a pass): an unpainted pixel darker than
/// `paper` in `base` takes the highest index among its painted neighbours.
/// Paper never takes paint. Regions are traced on pixels, so their edges
/// along slanted or curved lines are steps that leave white notches between
/// the paint and a thinner vector line; under Multiply the paint is barely
/// visible on ink, so growing into the line hides those steps.
pub fn bleed_into_ink(top: &mut [u32], base: &Gray8, radius: u32, paper: u8) {
    let (w, h) = (base.width() as usize, base.height() as usize);
    if top.len() != w * h || w == 0 || h == 0 {
        return;
    }
    let ink = base.data();
    let mut grown = Vec::new();
    for _ in 0..radius {
        grown.clear();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if top[i] != 0 || ink[i] >= paper {
                    continue;
                }
                let mut best = 0;
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        best = best.max(top[yy * w + xx]);
                    }
                }
                if best != 0 {
                    grown.push((i, best));
                }
            }
        }
        if grown.is_empty() {
            break;
        }
        for &(i, v) in &grown {
            top[i] = v;
        }
    }
}

/// Fills paper pockets (task Q1): a 4-connected piece of unpainted paper
/// (`base >= paper`, not `protected`) that holds no `(2·half + 1)²` square,
/// has at most `max_area` pixels, does not touch the canvas border and
/// borders exactly one paint takes that paint.
///
/// These are the slivers between double lines (chair and table outlines,
/// door leaves, hatch) and the hairline gaps a lower-resolution mask leaves
/// along its edges when drawn at a higher dpi: too small to be regions, so
/// no paint names them, and paper, so [`bleed_into_ink`] does not reach
/// them. They showed as white specks and halos around painted furniture. A
/// roomy pocket (a chair seat too small to be a region) stays white, and so
/// does a pocket between two different paints.
pub fn fill_pockets(
    top: &mut [u32],
    base: &Gray8,
    protected: Option<&[u64]>,
    paper: u8,
    max_area: u64,
    half: usize,
) {
    let (w, h) = (base.width() as usize, base.height() as usize);
    if top.len() != w * h || w == 0 || h == 0 {
        return;
    }
    let is_protected =
        |i: usize| protected.is_some_and(|b| b.get(i / 64).is_some_and(|v| v >> (i % 64) & 1 == 1));
    let ink = base.data();
    let mut free: Vec<bool> = (0..w * h)
        .map(|i| top[i] == 0 && ink[i] >= paper && !is_protected(i))
        .collect();
    let roomy = crate::morph::open_square(&free, w, h, half);
    let mut stack = Vec::new();
    let mut pixels = Vec::new();
    for seed in 0..w * h {
        if !free[seed] {
            continue;
        }
        free[seed] = false;
        stack.push(seed);
        pixels.clear();
        // The one paint around the piece: 0 none yet, u32::MAX several.
        let mut around = 0u32;
        let mut ok = true;
        while let Some(i) = stack.pop() {
            pixels.push(i);
            ok &= !roomy[i];
            let (x, y) = (i % w, i / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                ok = false;
            }
            let nbrs = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in nbrs.into_iter().flatten() {
                if free[j] {
                    free[j] = false;
                    stack.push(j);
                } else if top[j] != 0 && top[j] != around {
                    around = if around == 0 { top[j] } else { u32::MAX };
                } else if top[j] == 0 && is_protected(j) {
                    ok = false;
                }
            }
        }
        if ok && around != 0 && around != u32::MAX && pixels.len() as u64 <= max_area {
            for &i in &pixels {
                top[i] = around;
            }
        }
    }
}

/// Sets (`on`) or clears the bits of `bits` (a `width × height` bitset,
/// pixel `i` at bit `i % 64` of word `i / 64`) for `mask` drawn at `scale`
/// mask pixels per output pixel, conservatively for protection (Codex 4A
/// review): a bit is set where the mask touches any part of the output
/// pixel, and cleared only where the mask covers all of it, so a thin
/// protected strip survives downsampling and a partial unprotect keeps it.
pub fn mark_bits(bits: &mut [u64], width: u32, height: u32, mask: &CropMask, scale: f64, on: bool) {
    let n = width as usize * height as usize;
    if !(scale.is_finite() && scale > 0.0) || bits.len() != n.div_ceil(64) {
        return;
    }
    let [x0, y0, x1, y1] = mask.bbox();
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // Output pixels overlapping the mask box, and each one's footprint in
    // mask pixels: [floor(v·scale), ceil((v+1)·scale)), at least one.
    let range = |a0: u32, a1: u32, limit: u32| {
        let lo = (f64::from(a0) / scale).floor().max(0.0) as u32;
        let hi = (f64::from(a1) / scale).ceil().max(0.0) as u32;
        lo.min(limit)..hi.min(limit)
    };
    let footprint = |v: u32| {
        let a = (f64::from(v) * scale).floor() as u32;
        let b = ((f64::from(v + 1) * scale).ceil() as u32).max(a + 1);
        a..b
    };
    for y in range(y0, y1, height) {
        let fy = footprint(y);
        for x in range(x0, x1, width) {
            let fx = footprint(x);
            let mut cells = fy.clone().flat_map(|sy| fx.clone().map(move |sx| (sx, sy)));
            let hit = if on {
                cells.any(|(sx, sy)| mask.contains(sx, sy))
            } else {
                cells.all(|(sx, sy)| mask.contains(sx, sy))
            };
            if hit {
                let i = y as usize * width as usize + x as usize;
                if on {
                    bits[i / 64] |= 1 << (i % 64);
                } else {
                    bits[i / 64] &= !(1 << (i % 64));
                }
            }
        }
    }
}

/// Composes over the grey page from a precomputed `top` grid (see
/// [`mark_fill`]); `colors[i - 1]` is the colour and opacity of index `i`.
pub fn compose_top(base: &Gray8, top: &[u32], colors: &[([u8; 3], f64)]) -> Result<Rgb8> {
    let paints: Vec<Paint<'_>> = colors
        .iter()
        .map(|&(color, opacity)| Paint::Solid { color, opacity })
        .collect();
    compose_paints(base, top, &paints)
}

/// How a pattern combines with the page (task 3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternBlend {
    /// `page × texture / 255`: lines and paper texture show through.
    Multiply,
    /// The texture replaces the page, then the page's darker pixels (ink)
    /// are kept on top: `min(texture mix, page)`, so lines stay visible.
    Normal,
}

/// A repeating texture placed on the output grid by an affine map from
/// output pixel `(x, y)` (the pixel's index; the map includes the centre
/// offset) to texture coordinates `(u, v)` in texture pixels. The texture
/// repeats in both directions and is sampled bilinearly.
#[derive(Clone, Copy, Debug)]
pub struct Pattern<'a> {
    pub texture: &'a Rgb8,
    /// `u = a·x + b·y + c`, `v = d·x + e·y + f`.
    pub affine: [f64; 6],
    /// Multiplied into the texture.
    pub tint: Option<[u8; 3]>,
    /// Applied after the tint (task Q3).
    pub tone: Option<Tone>,
    /// In `[0, 1]`.
    pub opacity: f64,
    pub blend: PatternBlend,
}

/// Moves a texture's mean colour to a target tone while keeping its local
/// variation (task Q3): `out = target + (in − mean) · s` per channel, one
/// `s ≤ 1` for all channels so hue variation is kept, lowered only so that
/// the 1st to 99th percentiles of every channel stay within `0..=255`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub mean: [f64; 3],
    pub target: [f64; 3],
    pub spread: f64,
}

impl Tone {
    /// The tone for `texture` (as tinted by `tint`) and the target colour.
    pub fn fit(texture: &Rgb8, tint: Option<[u8; 3]>, target: [u8; 3]) -> Self {
        let tinted = |v: u8, k: usize| match tint {
            Some(t) => (f64::from(v) * f64::from(t[k]) / 255.0).round() as usize,
            None => usize::from(v),
        };
        let mut hist = [[0u64; 256]; 3];
        let mut sum = [0f64; 3];
        for px in texture.data() {
            for k in 0..3 {
                let v = tinted(px[k], k);
                hist[k][v] += 1;
                sum[k] += v as f64;
            }
        }
        let n = texture.data().len().max(1) as f64;
        let mean = sum.map(|v| v / n);
        let target = target.map(f64::from);
        let percentile = |h: &[u64; 256], q: f64| {
            let want = (q * n).ceil().max(1.0) as u64;
            let mut seen = 0;
            for (v, &c) in h.iter().enumerate() {
                seen += c;
                if seen >= want {
                    return v as f64;
                }
            }
            255.0
        };
        let mut spread: f64 = 1.0;
        for k in 0..3 {
            let (lo, hi) = (percentile(&hist[k], 0.01), percentile(&hist[k], 0.99));
            if hi > mean[k] {
                spread = spread.min((255.0 - target[k]) / (hi - mean[k]));
            }
            if mean[k] > lo {
                spread = spread.min(target[k] / (mean[k] - lo));
            }
        }
        Self {
            mean,
            target,
            spread: spread.max(0.0),
        }
    }

    fn apply(&self, v: f64, k: usize) -> f64 {
        self.target[k] + (v - self.mean[k]) * self.spread
    }
}

impl Pattern<'_> {
    /// The texture colour at output pixel `(x, y)`, tinted.
    pub fn sample(&self, x: u32, y: u32) -> [u8; 3] {
        let [a, b, c, d, e, f] = self.affine;
        let (x, y) = (f64::from(x), f64::from(y));
        let u = a * x + b * y + c - 0.5;
        let v = d * x + e * y + f - 0.5;
        let (w, h) = (
            f64::from(self.texture.width()),
            f64::from(self.texture.height()),
        );
        let (u, v) = (u.rem_euclid(w), v.rem_euclid(h));
        if !(u.is_finite() && v.is_finite()) {
            return [255; 3];
        }
        let (u0, v0) = (u.floor(), v.floor());
        let (fu, fv) = (u - u0, v - v0);
        let wrap = |i: f64, n: f64| (if i >= n { i - n } else { i }) as u32;
        let (x0, y0) = (wrap(u0, w), wrap(v0, h));
        let (x1, y1) = (wrap(u0 + 1.0, w), wrap(v0 + 1.0, h));
        let px = |x: u32, y: u32| self.texture.get(x, y).unwrap_or([255; 3]);
        let (p00, p10, p01, p11) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        let mut out = [0u8; 3];
        for k in 0..3 {
            let top = f64::from(p00[k]) * (1.0 - fu) + f64::from(p10[k]) * fu;
            let bottom = f64::from(p01[k]) * (1.0 - fu) + f64::from(p11[k]) * fu;
            let mut val = top * (1.0 - fv) + bottom * fv;
            if let Some(t) = self.tint {
                val = val * f64::from(t[k]) / 255.0;
            }
            if let Some(tone) = &self.tone {
                val = tone.apply(val, k);
            }
            out[k] = val.round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    /// The composed colour over grey `g` at output pixel `(x, y)`.
    pub fn over(&self, g: u8, x: u32, y: u32) -> [u8; 3] {
        let t = self.sample(x, y);
        match self.blend {
            PatternBlend::Multiply => t.map(|k| multiply(g, k, self.opacity)),
            PatternBlend::Normal => {
                let a = self.opacity.clamp(0.0, 1.0);
                t.map(|k| {
                    let mix = (f64::from(k) * a + f64::from(g) * (1.0 - a)).round() as u8;
                    mix.min(g)
                })
            }
        }
    }
}

/// One paint for [`compose_paints`].
#[derive(Clone, Copy, Debug)]
pub enum Paint<'a> {
    Solid { color: [u8; 3], opacity: f64 },
    Pattern(Pattern<'a>),
}

/// Composes over the grey page from a `top` grid: pixel with index `i`
/// takes `paints[i - 1]`; index 0 keeps the page.
pub fn compose_paints(base: &Gray8, top: &[u32], paints: &[Paint<'_>]) -> Result<Rgb8> {
    let w = base.width();
    let data = base
        .data()
        .iter()
        .zip(top)
        .enumerate()
        .map(
            |(i, (&g, &t))| match paints.get((t as usize).wrapping_sub(1)) {
                None => [g; 3],
                Some(Paint::Solid { color, opacity }) => color.map(|k| multiply(g, k, *opacity)),
                Some(Paint::Pattern(p)) => p.over(g, i as u32 % w, i as u32 / w),
            },
        )
        .collect();
    Rgb8::new(w, base.height(), data)
}

/// Like [`compose_paints`] over a colour page, channel by channel: the
/// blends PDF viewers apply (`/Multiply`, and `/Darken` for the `normal`
/// pattern blend), used to check exported PDFs of colour drawings.
pub fn compose_paints_rgb(base: &Rgb8, top: &[u32], paints: &[Paint<'_>]) -> Result<Rgb8> {
    let w = base.width();
    let data = base
        .data()
        .iter()
        .zip(top)
        .enumerate()
        .map(
            |(i, (&g, &t))| match paints.get((t as usize).wrapping_sub(1)) {
                None => g,
                Some(Paint::Solid { color, opacity }) => {
                    std::array::from_fn(|k| multiply(g[k], color[k], *opacity))
                }
                Some(Paint::Pattern(p)) => {
                    let t = p.sample(i as u32 % w, i as u32 / w);
                    let a = p.opacity.clamp(0.0, 1.0);
                    std::array::from_fn(|k| match p.blend {
                        PatternBlend::Multiply => multiply(g[k], t[k], a),
                        PatternBlend::Normal => {
                            let mix = (f64::from(t[k]) * a + f64::from(g[k]) * (1.0 - a)).round();
                            (mix as u8).min(g[k])
                        }
                    })
                }
            },
        )
        .collect();
    Rgb8::new(w, base.height(), data)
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
mod bleed_tests {
    use super::*;

    #[test]
    fn bleed_fills_ink_but_never_paper() {
        // Row: paint 1 | ink ink ink | paint 2 | paper ; second row paper.
        let base = Gray8::new(
            6,
            2,
            vec![255, 0, 128, 0, 255, 255, 255, 0, 255, 255, 255, 255],
        )
        .unwrap();
        let mut top = vec![1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0];
        bleed_into_ink(&mut top, &base, 1, 250);
        // Ink at (1,0) and (3,0) grow; (2,0) is two away; (1,1) is ink next
        // to paint 1 diagonally; paper stays 0.
        assert_eq!(top, vec![1, 1, 0, 2, 2, 0, 0, 1, 0, 0, 0, 0]);
        bleed_into_ink(&mut top, &base, 2, 250);
        assert_eq!(top[2], 2, "the later paint wins a tie");
        assert_eq!(top[5], 0);
    }

    /// Builds a base and a paint grid from rows: `.` paper painted 1, `,`
    /// paper painted 2, `#` ink painted 1 (bled), `+` ink unpainted, ` `
    /// unpainted paper.
    fn grid(rows: &[&str]) -> (Gray8, Vec<u32>) {
        let (w, h) = (rows[0].len() as u32, rows.len() as u32);
        let (mut g, mut t) = (Vec::new(), Vec::new());
        for r in rows {
            for c in r.bytes() {
                g.push(if matches!(c, b'#' | b'+') { 0 } else { 255 });
                t.push(match c {
                    b'.' | b'#' => 1,
                    b',' => 2,
                    _ => 0,
                });
            }
        }
        (Gray8::new(w, h, g).unwrap(), t)
    }

    #[test]
    fn thin_pockets_take_the_paint_around_them() {
        let rows = [
            "..............",
            ".###.#####.##.",
            ".# #.#   #.#,.",
            ".###.#   #.##.",
            ".....#   #....",
            ".....#####....",
            "..............",
        ];
        let (base, mut top) = grid(&rows);
        let before = top.clone();
        fill_pockets(&mut top, &base, None, 250, 100, 1);
        let at = |x: usize, y: usize| top[y * 14 + x];
        assert_eq!(at(2, 2), 1, "a one-pixel pocket inside paint 1");
        assert_eq!(at(7, 3), 0, "a roomy 3 x 3 pocket stays white");
        assert_eq!(at(12, 2), 2, "already painted");
        // Same grid, but the sliver borders paints 1 and 2: left alone.
        let mut two = before.clone();
        two[2 * 14 + 3] = 2; // ink right of the sliver, bled by paint 2
        fill_pockets(&mut two, &base, None, 250, 100, 1);
        assert_eq!(two[2 * 14 + 2], 0, "two paints around");
        // Too large, protected, or no paint at all.
        let mut small = before.clone();
        fill_pockets(&mut small, &base, None, 250, 0, 1);
        assert_eq!(small, before);
        let mut prot = before.clone();
        let pocket = 2 * 14 + 2; // (2, 2), in the first 64-bit word
        let mut bits = vec![0u64; (14 * 7usize).div_ceil(64)];
        bits[0] |= 1 << pocket;
        fill_pockets(&mut prot, &base, Some(&bits), 250, 100, 1);
        assert_eq!(prot, before, "a protected pixel is never filled");
    }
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

#[cfg(test)]
mod pattern_tests {
    use super::*;

    /// 2 x 2 checker: black and white.
    fn checker() -> Rgb8 {
        Rgb8::new(2, 2, vec![[0; 3], [255; 3], [255; 3], [0; 3]]).unwrap()
    }

    fn pattern(t: &Rgb8, affine: [f64; 6], blend: PatternBlend) -> Pattern<'_> {
        Pattern {
            texture: t,
            affine,
            tint: None,
            tone: None,
            opacity: 1.0,
            blend,
        }
    }

    #[test]
    fn tone_moves_the_mean_and_keeps_the_variation() {
        // A dark wood-like texture: mean 100, variation ±20.
        let data = (0..100u8)
            .map(|i| [80 + i % 41, 70 + i % 41, 60 + i % 41])
            .collect();
        let t = Rgb8::new(10, 10, data).unwrap();
        let tone = Tone::fit(&t, None, [150, 133, 108]);
        assert_eq!(tone.spread, 1.0, "no clipping at this target");
        let mut p = pattern(&t, [1.0, 0.0, 0.5, 0.0, 1.0, 0.5], PatternBlend::Multiply);
        p.tone = Some(tone);
        let out: Vec<[u8; 3]> = (0..100).map(|i| p.sample(i % 10, i / 10)).collect();
        for k in 0..3 {
            let mean = out.iter().map(|c| f64::from(c[k])).sum::<f64>() / 100.0;
            assert!((mean - [150.0, 133.0, 108.0][k]).abs() < 1.0, "{k}: {mean}");
        }
        let range = |k: usize| {
            out.iter().map(|c| c[k]).max().unwrap() - out.iter().map(|c| c[k]).min().unwrap()
        };
        assert_eq!(range(0), 40, "variation kept");
        // Near white the variation shrinks instead of clipping.
        let light = Tone::fit(&t, None, [240, 240, 238]);
        assert!(light.spread < 1.0 && light.spread > 0.5, "{}", light.spread);
    }

    #[test]
    fn identity_map_reproduces_and_repeats_the_texture() {
        let t = checker();
        // Pixel centres land on texel centres: u = x + 0.5.
        let p = pattern(&t, [1.0, 0.0, 0.5, 0.0, 1.0, 0.5], PatternBlend::Multiply);
        assert_eq!(p.sample(0, 0), [0; 3]);
        assert_eq!(p.sample(1, 0), [255; 3]);
        assert_eq!(p.sample(2, 0), [0; 3], "repeats");
        assert_eq!(p.sample(3, 1), [0; 3]);
        // Halfway between texels: the average.
        let h = pattern(&t, [1.0, 0.0, 1.0, 0.0, 1.0, 0.5], PatternBlend::Multiply);
        assert_eq!(h.sample(0, 0), [128; 3]);
    }

    #[test]
    fn tint_opacity_and_blends() {
        let t = Rgb8::new(1, 1, vec![[200; 3]]).unwrap();
        let mut p = pattern(&t, [0.0, 0.0, 0.5, 0.0, 0.0, 0.5], PatternBlend::Multiply);
        assert_eq!(p.over(255, 0, 0), [200; 3]);
        assert_eq!(p.over(0, 0, 0), [0; 3], "ink stays black");
        p.tint = Some([255, 0, 128]);
        assert_eq!(p.sample(0, 0), [200, 0, 100]);
        p.tint = None;
        p.blend = PatternBlend::Normal;
        assert_eq!(p.over(255, 0, 0), [200; 3]);
        assert_eq!(p.over(100, 0, 0), [100; 3], "darker page pixels stay");
        assert_eq!(p.over(0, 0, 0), [0; 3]);
        p.opacity = 0.5;
        assert_eq!(p.over(255, 0, 0), [228; 3]);
    }

    #[test]
    fn paints_mix_in_one_pass() {
        let t = checker();
        let base = Gray8::new(3, 1, vec![255, 255, 255]).unwrap();
        let paints = [
            Paint::Solid {
                color: [10, 20, 30],
                opacity: 1.0,
            },
            Paint::Pattern(pattern(
                &t,
                [1.0, 0.0, 0.5, 0.0, 1.0, 0.5],
                PatternBlend::Multiply,
            )),
        ];
        let out = compose_paints(&base, &[1, 2, 2], &paints).unwrap();
        assert_eq!(out.data(), [[10, 20, 30], [255; 3], [0; 3]]);
        // Over a grey page the colour version agrees; over colour ink each
        // channel blends on its own.
        let grey = Rgb8::new(3, 1, vec![[255; 3]; 3]).unwrap();
        assert_eq!(compose_paints_rgb(&grey, &[1, 2, 2], &paints).unwrap(), out);
        let red = Rgb8::new(3, 1, vec![[255, 0, 0], [255; 3], [255; 3]]).unwrap();
        let out = compose_paints_rgb(&red, &[1, 0, 2], &paints).unwrap();
        assert_eq!(out.data(), [[10, 0, 0], [255; 3], [0; 3]]);
    }

    #[test]
    fn protection_bits_are_conservative() {
        use crate::Mask;
        // A one-pixel strip at x = 5 of a 12 x 4 mask, drawn at a third of
        // the resolution: no output centre falls on it, but it is kept.
        let strip = CropMask::new(5, 0, Mask::new(1, 4, vec![1; 4]).unwrap()).unwrap();
        let mut bits = vec![0u64; 1];
        mark_bits(&mut bits, 4, 2, &strip, 3.0, true);
        let set: Vec<u32> = (0..8).filter(|i| bits[0] >> i & 1 == 1).collect();
        assert_eq!(set, [1, 5], "column 1 (mask x 3..6) on both rows");
        // Lifting with the same strip keeps it: it covers only part of the
        // output pixel. A full cover clears it.
        mark_bits(&mut bits, 4, 2, &strip, 3.0, false);
        assert_eq!(bits[0], 0b10_0010);
        let full = CropMask::new(0, 0, Mask::new(12, 6, vec![1; 72]).unwrap()).unwrap();
        mark_bits(&mut bits, 4, 2, &full, 3.0, false);
        assert_eq!(bits[0], 0);
    }
}
