//! Comparison of renders against testkit ground truth.

use crate::render::Gray;
use planpaint_testkit::LabelMap;
use planpaint_testkit::raster::{LABEL_IGNORE, LABEL_WALL};
use planpaint_testkit::scene::Scene;
use serde::Serialize;

/// Signed edge displacement in pixels (measured − expected), from the 50% coverage
/// crossing interpolated between pixel centres. None if no crossing was found.
#[derive(Clone, Debug, Serialize)]
pub struct Edges {
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub top: Option<f64>,
    pub bottom: Option<f64>,
    /// Scale error estimate from left/right (and top/bottom) spread: (right − left) / span.
    pub scale_error_x: Option<f64>,
    pub scale_error_y: Option<f64>,
}

impl Edges {
    pub fn max_abs(&self) -> Option<f64> {
        [self.left, self.right, self.top, self.bottom]
            .into_iter()
            .collect::<Option<Vec<f64>>>()
            .map(|v| v.into_iter().fold(0.0, |a: f64, b| a.max(b.abs())))
    }
}

fn crossing(profile: &[(usize, f64)], rising: bool) -> Option<f64> {
    profile.windows(2).find_map(|w| {
        let ((i0, a), (_, b)) = (w[0], w[1]);
        let hit = if rising {
            a < 0.5 && b >= 0.5
        } else {
            a >= 0.5 && b < 0.5
        };
        hit.then(|| i0 as f64 + 0.5 + (0.5 - a) / (b - a))
    })
}

/// Measure the outer building edges (union of wall bounds) on a walls-only render.
pub fn edges(g: &Gray, scene: &Scene, dpi: u32) -> Edges {
    let s = f64::from(dpi) / 72.0;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for w in &scene.walls {
        let b = w.bounds();
        min_x = min_x.min(b.min_x);
        min_y = min_y.min(b.min_y);
        max_x = max_x.max(b.max_x);
        max_y = max_y.max(b.max_y);
    }
    let row = (((min_y + 50.0) * s) as usize).min(g.height - 1);
    let col = (((min_x + 50.0) * s) as usize).min(g.width - 1);
    let hprof = |c: f64| -> Vec<(usize, f64)> {
        let a = ((c - 4.0) * s).floor().max(0.0) as usize;
        let b = (((c + 4.0) * s).ceil() as usize).min(g.width - 1);
        (a..=b).map(|x| (x, g.cov(x, row))).collect()
    };
    let vprof = |c: f64| -> Vec<(usize, f64)> {
        let a = ((c - 4.0) * s).floor().max(0.0) as usize;
        let b = (((c + 4.0) * s).ceil() as usize).min(g.height - 1);
        (a..=b).map(|y| (y, g.cov(col, y))).collect()
    };
    let left = crossing(&hprof(min_x), true).map(|v| v - min_x * s);
    let right = crossing(&hprof(max_x), false).map(|v| v - max_x * s);
    let top = crossing(&vprof(min_y), true).map(|v| v - min_y * s);
    let bottom = crossing(&vprof(max_y), false).map(|v| v - max_y * s);
    let spread = |a: Option<f64>, b: Option<f64>, span: f64| Some((b? - a?) / (span * s));
    Edges {
        scale_error_x: spread(left, right, max_x - min_x),
        scale_error_y: spread(top, bottom, max_y - min_y),
        left,
        right,
        top,
        bottom,
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ControlMetrics {
    /// Wall pixels whose 3×3 neighbourhood is all wall.
    pub interior_px: usize,
    pub interior_dark_ratio: f64,
    /// Non-wall, non-ignore pixels with no wall/ignore in their 3×3 neighbourhood.
    pub clear_px: usize,
    pub clear_white_ratio: f64,
    /// Clear pixels with coverage above 10%.
    pub clear_ink_px: usize,
    /// IoU of (coverage ≥ 50%) vs wall label, over pixels not labelled ignore.
    pub wall_iou: f64,
}

pub fn control_metrics(g: &Gray, truth: &LabelMap) -> Result<ControlMetrics, String> {
    let (w, h) = (truth.width as usize, truth.height as usize);
    if (g.width, g.height) != (w, h) {
        return Err(format!(
            "size mismatch: render {}x{} vs truth {w}x{h}",
            g.width, g.height
        ));
    }
    let label = |x: usize, y: usize| truth.data[y * w + x];
    let mut m = ControlMetrics {
        interior_px: 0,
        interior_dark_ratio: 0.0,
        clear_px: 0,
        clear_white_ratio: 0.0,
        clear_ink_px: 0,
        wall_iou: 0.0,
    };
    let (mut dark, mut white, mut inter, mut uni) = (0usize, 0usize, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let l = label(x, y);
            let c = g.data[y * w + x];
            if l != LABEL_IGNORE {
                let pred = c >= 128;
                let is_wall = l == LABEL_WALL;
                inter += usize::from(pred && is_wall);
                uni += usize::from(pred || is_wall);
            }
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                continue;
            }
            let mut all_wall = true;
            let mut near_wall_or_ignore = false;
            for dy in 0..3 {
                for dx in 0..3 {
                    let n = label(x + dx - 1, y + dy - 1);
                    all_wall &= n == LABEL_WALL;
                    near_wall_or_ignore |= n == LABEL_WALL || n == LABEL_IGNORE;
                }
            }
            if all_wall {
                m.interior_px += 1;
                dark += usize::from(c >= 128);
            } else if !near_wall_or_ignore {
                m.clear_px += 1;
                white += usize::from(c < 128);
                m.clear_ink_px += usize::from(c > 25);
            }
        }
    }
    let ratio = |a: usize, b: usize| if b == 0 { 0.0 } else { a as f64 / b as f64 };
    m.interior_dark_ratio = ratio(dark, m.interior_px);
    m.clear_white_ratio = ratio(white, m.clear_px);
    m.wall_iou = ratio(inter, uni);
    Ok(m)
}

#[derive(Clone, Debug, Serialize)]
pub struct Diff {
    pub mean_abs: f64,
    pub max_abs: u8,
    /// Pixels differing by more than 25% coverage.
    pub px_over_quarter: usize,
    pub px_different: usize,
}

pub fn diff(a: &Gray, b: &Gray) -> Result<Diff, String> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(format!(
            "size mismatch {}x{} vs {}x{}",
            a.width, a.height, b.width, b.height
        ));
    }
    let (mut sum, mut max, mut over, mut differ) = (0u64, 0u8, 0usize, 0usize);
    for (x, y) in a.data.iter().zip(&b.data) {
        let d = x.abs_diff(*y);
        sum += u64::from(d);
        max = max.max(d);
        over += usize::from(d > 64);
        differ += usize::from(d > 0);
    }
    Ok(Diff {
        mean_abs: sum as f64 / a.data.len() as f64 / 255.0,
        max_abs: max,
        px_over_quarter: over,
        px_different: differ,
    })
}

/// Darkest mean coverage of a horizontal stroke expected at `y_pt` between
/// `x0_pt` and `x1_pt`, searching ±2 pt vertically.
pub fn probe_hline(g: &Gray, dpi: u32, x0_pt: f64, x1_pt: f64, y_pt: f64) -> f64 {
    let s = f64::from(dpi) / 72.0;
    let (xa, xb) = (
        (x0_pt * s) as usize,
        ((x1_pt * s) as usize).min(g.width - 1),
    );
    let (ya, yb) = (
        ((y_pt - 2.0) * s) as usize,
        (((y_pt + 2.0) * s) as usize).min(g.height - 1),
    );
    (ya..=yb)
        .map(|y| (xa..=xb).map(|x| g.cov(x, y)).sum::<f64>() / (xb - xa + 1) as f64)
        .fold(0.0, f64::max)
}
