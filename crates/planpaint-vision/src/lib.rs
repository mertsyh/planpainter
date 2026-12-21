//! Rust-native region detection on a rendered page (D-014), promoted from
//! `spikes/vision` (task 2.1). ADR 0005: depends on `planpaint-domain` and
//! `planpaint-raster` only.
//!
//! Pipeline: intensity → ink mask (coverage = 255 − intensity ≥ threshold) →
//! optional closing by exact Euclidean dilation of radius `r` → 4-connected
//! labelling of free space → regrow into the dilation ring without crossing
//! original ink → regions touching the canvas border are "outside" → small
//! regions dropped → door swings and stair treads merged into whole regions
//! ([`merge`], task V.1) → containment hierarchy (a region enclosed by another
//! region's outer boundary is its child).
//!
//! Deterministic: decisions use integers only (the distance transform is exact),
//! and region ids follow the raster order of each region's first pixel.

pub use planpaint_domain::{Barrier, RasterGrid, Region, RegionError, Regions};
use planpaint_raster::{Exterior, Gray8, LabelMap};
use std::collections::VecDeque;
use std::fmt;

pub mod confidence;
mod doors;
pub mod edit;
mod ink;
mod merge;
pub mod paint;
pub mod preview;

pub use doors::{DOOR_RADIUS_PT, door_barriers};

/// Version of this algorithm; part of the analysis identity (task 2.3).
pub const ALGORITHM_VERSION: &str = "planpaint-vision/segment/5";

/// Largest dpi accepted for analysis.
pub const MAX_DPI: u32 = 10_000;

/// Most free-space components a segmentation may produce (Codex 2E review:
/// region tables and containment grow with this count). More fails with
/// [`VisionError::WorkBudget`].
pub const MAX_REGIONS: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Coverage (1–255, 255 = black) at or above which a pixel is ink. Real CAD
    /// plots draw most lines grey (task 1.10), so low values are expected.
    pub ink_threshold: u8,
    /// Closing radius in pixels; gaps narrower than about 2·r are sealed.
    pub close_radius: u32,
    /// Regions smaller than this many pixels are dropped (noise, hatch cells).
    pub min_area: u32,
    /// Thickest ink run, in pixels, that counts as a thin line between two
    /// regions when merging door swings and stair treads (task V.1); 0 turns
    /// merging off.
    pub separator: u32,
    /// Widest strip, in pixels, that can be a stair tread (task V.1).
    pub tread_max: u32,
    /// Thinnest ink mass, in pixels, that becomes an ink region (cut wall,
    /// column; task 4.12); below 2 turns ink regions off.
    pub ink_min: u32,
    /// Smallest ink region in pixels: `min_area`, but never below
    /// [`INK_MIN_AREA_PT2`], so a small free-space minimum (stools, treads)
    /// does not turn letters and line ends into ink regions (task Q5).
    pub ink_min_area: u32,
}

/// Smallest ink region, pt² (task Q5): the old default minimum area.
pub const INK_MIN_AREA_PT2: u32 = 100;

/// Thin-line thickness for fragment merging, in 1/100 pt: 1.5 pt (about
/// 0.5 mm), so hairlines and single CAD pens count and wall pairs do not.
/// Part of the algorithm (version `segment/2`), not of the profile.
pub const SEPARATOR_CPT: u32 = 150;

/// Widest stair tread on paper, in 1/100 pt: 18 pt (6.35 mm), a 30 cm tread
/// at 1:50 or coarser scales, narrower than any room drawn at those scales.
pub const TREAD_MAX_CPT: u32 = 1800;

/// Thinnest ink mass that becomes an ink region, in 1/100 pt: 3 pt (about
/// 1 mm on paper, a 5 cm wall at 1:50), twice the thin-line limit, so lines,
/// text and symbol strokes stay ink. Part of the algorithm (`segment/3`).
pub const INK_MIN_CPT: u32 = 400;

/// Preprocessing profile in page units, independent of the render resolution
/// (task 2.2). Lengths are integers so the profile has one exact byte form for
/// the analysis identity: radius in hundredths of a point, area in pt².
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Profile {
    /// Coverage (1–255) at or above which a pixel is ink.
    pub ink_threshold: u8,
    /// Closing radius in 1/100 pt.
    pub close_radius_cpt: u32,
    /// Minimum region area in pt².
    pub min_area_pt2: u32,
}

impl Profile {
    /// Default profile (task 2.2). Threshold 32 keeps light CAD pens and grey
    /// hairlines as ink: on the hairline fixtures 128 drops mean IoU to 0.07
    /// while 32 restores 0.78, and black fixtures are unaffected (measured).
    /// On the real plan of task 1.10 the same choice is qualitative only.
    pub const DEFAULT: Self = Self {
        ink_threshold: 32,
        close_radius_cpt: 0,
        min_area_pt2: 20,
    };

    /// Pixel parameters at `dpi`, computed exactly in integers: the radius
    /// rounds half up to the nearest pixel, the area truncates (as in spike
    /// 0.7, so its baselines are unchanged). Analysis needs a whole-number dpi
    /// so that boundary cases cannot flip on floating-point error (Codex 2A
    /// review); fractional values are rejected.
    pub fn params(&self, dpi: f64) -> Result<Params, VisionError> {
        if !(dpi.is_finite() && dpi >= 1.0 && dpi <= f64::from(MAX_DPI) && dpi.fract() == 0.0) {
            return Err(VisionError::InvalidDpi);
        }
        if self.ink_threshold == 0 {
            return Err(VisionError::ZeroInkThreshold);
        }
        let dpi = dpi as u128;
        // radius_px = cpt / 100 · dpi / 72, rounded half up.
        let radius = (2 * u128::from(self.close_radius_cpt) * dpi + 7200) / 14400;
        // area_px = pt² · (dpi / 72)², truncated.
        let area = u128::from(self.min_area_pt2) * dpi * dpi / 5184;
        let ink_area = u128::from(self.min_area_pt2.max(INK_MIN_AREA_PT2)) * dpi * dpi / 5184;
        Ok(Params {
            ink_threshold: self.ink_threshold,
            close_radius: u32::try_from(radius).map_err(|_| VisionError::InvalidDpi)?,
            min_area: u32::try_from(area).map_err(|_| VisionError::InvalidDpi)?,
            separator: u32::try_from((2 * u128::from(SEPARATOR_CPT) * dpi + 7200) / 14400)
                .map_err(|_| VisionError::InvalidDpi)?,
            tread_max: u32::try_from((2 * u128::from(TREAD_MAX_CPT) * dpi + 7200) / 14400)
                .map_err(|_| VisionError::InvalidDpi)?,
            ink_min: u32::try_from((2 * u128::from(INK_MIN_CPT) * dpi + 7200) / 14400)
                .map_err(|_| VisionError::InvalidDpi)?,
            ink_min_area: u32::try_from(ink_area).map_err(|_| VisionError::InvalidDpi)?,
        })
    }

    /// Stable text form for identities and reports, e.g. `thr128-r0cpt-min100pt2`.
    pub fn canonical(&self) -> String {
        format!(
            "thr{}-r{}cpt-min{}pt2",
            self.ink_threshold, self.close_radius_cpt, self.min_area_pt2
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisionError {
    /// A threshold of 0 would make every pixel ink.
    ZeroInkThreshold,
    /// The dpi is not a whole number in 1..=MAX_DPI, or the profile does not
    /// fit in pixel parameters at that dpi.
    InvalidDpi,
    /// The image size differs from the raster grid the barriers are mapped with.
    GridMismatch,
    /// Internal invariant broken: the region list failed domain validation.
    Region(RegionError),
    /// The label map could not be built (size limits of `planpaint-raster`).
    Raster(String),
    /// Assessment would exceed its memory or work budget (task 2.8).
    WorkBudget,
    /// No region with this id has pixels.
    UnknownRegion(u32),
    /// A selected child region is not enclosed by any paint target.
    NotEnclosed(u32),
}

impl fmt::Display for VisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroInkThreshold => f.write_str("ink threshold must be at least 1"),
            Self::InvalidDpi => write!(f, "analysis needs a whole-number dpi in 1..={MAX_DPI}"),
            Self::Raster(m) => write!(f, "label map: {m}"),
            Self::Region(e) => write!(f, "region list: {e}"),
            Self::GridMismatch => f.write_str("image size differs from the raster grid"),
            Self::WorkBudget => f.write_str("region assessment exceeds its work budget"),
            Self::UnknownRegion(id) => write!(f, "region {id} does not exist or has no pixels"),
            Self::NotEnclosed(id) => write!(f, "region {id} is not enclosed by a paint target"),
        }
    }
}

impl std::error::Error for VisionError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segmentation {
    /// 0 = ink, dropped or unassigned; otherwise a region id (1-based index into
    /// `regions`).
    pub labels: LabelMap,
    pub regions: Regions,
}

impl Segmentation {
    pub fn region(&self, id: u32) -> &Region {
        self.regions
            .get(id)
            .expect("region id from this segmentation")
    }

    /// Label at a pixel; 0 outside the canvas.
    pub fn label(&self, x: u32, y: u32) -> u32 {
        self.labels.get(x, y).unwrap_or(0)
    }

    /// Top-level id of a region: follow parents up.
    pub fn root(&self, id: u32) -> u32 {
        self.regions.root(id)
    }

    /// Candidate rooms: kept top-level regions not touching the canvas border.
    pub fn rooms(&self) -> Vec<u32> {
        self.regions.rooms()
    }

    /// Per-pixel candidate room: the pixel's top-level region if that is a room
    /// (see [`Segmentation::rooms`]), else 0. Children (furniture, symbols) count
    /// as part of their room.
    pub fn room_labels(&self) -> Vec<u32> {
        let rooms: std::collections::BTreeSet<u32> = self.rooms().into_iter().collect();
        self.labels
            .data()
            .iter()
            .map(|&l| {
                if l == 0 {
                    return 0;
                }
                let root = self.root(l);
                if rooms.contains(&root) { root } else { 0 }
            })
            .collect()
    }
}

/// Draws each barrier (task 2.5) into `image` as black ink, so segmentation
/// treats it as a wall: it is never crossed by labelling or regrowth, at any
/// threshold or closing radius.
///
/// Each segment is mapped to raster space with `grid`, clipped to the canvas
/// (plus one pixel), and drawn as a **4-connected** chain of pixels between
/// the cells containing its endpoints. Free space is labelled and regrown
/// with 4-connectivity, which an 8-connected line would already block; the
/// 4-connected chain is a deliberate margin (no diagonal pinholes for any
/// later 8-connected step). A barrier that reaches ink at both ends seals the
/// gap. Work per barrier is bounded by the canvas
/// size. Deterministic: f64 mapping and clipping, then integer stepping.
pub fn apply_barriers(
    image: &mut Gray8,
    grid: &RasterGrid,
    barriers: &[Barrier],
) -> Result<(), VisionError> {
    if (image.width(), image.height()) != (grid.width, grid.height) {
        return Err(VisionError::GridMismatch);
    }
    for b in barriers {
        for (x, y) in barrier_cells(grid, b) {
            image
                .set(x, y, 0)
                .map_err(|e| VisionError::Raster(format!("{e:?}")))?;
        }
    }
    Ok(())
}

/// Canvas pixels of one barrier, in drawing order (see [`apply_barriers`]).
/// Shared by barriers and cell splitting so both cut along the same pixels.
pub fn barrier_cells(grid: &RasterGrid, barrier: &Barrier) -> Vec<(u32, u32)> {
    let to_raster = grid.page_to_raster();
    let (w, h) = (i64::from(grid.width), i64::from(grid.height));
    let (from, to) = barrier.canonical_endpoints();
    let a = to_raster.apply(from);
    let c = to_raster.apply(to);
    let Some(((x0, y0), (x1, y1))) = clip(
        (a.x, a.y),
        (c.x, c.y),
        (-1.0, -1.0, w as f64 + 1.0, h as f64 + 1.0),
    ) else {
        return Vec::new();
    };
    let cell = |v: f64| v.floor() as i64;
    let (mut x, mut y) = (cell(x0), cell(y0));
    let (ex, ey) = (cell(x1), cell(y1));
    let (dx, dy) = ((ex - x).abs(), -(ey - y).abs());
    let (sx, sy) = ((ex - x).signum(), (ey - y).signum());
    let mut err = dx + dy;
    let mut out = Vec::new();
    loop {
        if (0..w).contains(&x) && (0..h).contains(&y) {
            out.push((x as u32, y as u32));
        }
        if x == ex && y == ey {
            break;
        }
        // 4-connected Bresenham: one axis step at a time, never diagonal.
        let e2 = 2 * err;
        if e2 - dy > dx - e2 {
            err += dy;
            x += sx;
        } else {
            err += dx;
            y += sy;
        }
    }
    out
}

/// Liang–Barsky clipping of segment `a`–`b` to the box `(x0, y0, x1, y1)`.
fn clip(
    a: (f64, f64),
    b: (f64, f64),
    (bx0, by0, bx1, by1): (f64, f64, f64, f64),
) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, a.0 - bx0),
        (dx, bx1 - a.0),
        (-dy, a.1 - by0),
        (dy, by1 - a.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    // Unclipped ends are returned exactly: a + 1·(b − a) need not equal b.
    let start = if t0 == 0.0 {
        a
    } else {
        (a.0 + t0 * dx, a.1 + t0 * dy)
    };
    let end = if t1 == 1.0 {
        b
    } else {
        (a.0 + t1 * dx, a.1 + t1 * dy)
    };
    Some((start, end))
}

/// Squared Euclidean distance to the nearest `true` pixel (exact, Felzenszwalb–Huttenlocher).
pub fn distance2(mask: &[bool], w: usize, h: usize) -> Vec<u64> {
    const INF: u64 = u64::MAX / 4;
    let mut g = vec![INF; w * h];
    // Columns.
    let mut f = vec![0u64; h.max(w)];
    let mut d = vec![0u64; h.max(w)];
    for x in 0..w {
        for y in 0..h {
            f[y] = if mask[y * w + x] { 0 } else { INF };
        }
        edt_1d(&f[..h], &mut d[..h]);
        for y in 0..h {
            g[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&g[y * w..y * w + w]);
        edt_1d(&f[..w], &mut d[..w]);
        g[y * w..y * w + w].copy_from_slice(&d[..w]);
    }
    g
}

#[allow(clippy::needless_range_loop)] // index arithmetic mirrors the published algorithm
fn edt_1d(f: &[u64], d: &mut [u64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    const INF: u64 = u64::MAX / 4;
    // Lower envelope of parabolas, integer arithmetic on intersections (as i128).
    let mut v = vec![0usize; n];
    let mut z = vec![0i128; n + 1];
    let mut k = 0usize;
    let first = (0..n).find(|&q| f[q] < INF);
    let Some(first) = first else {
        d.fill(INF);
        return;
    };
    v[0] = first;
    z[0] = i128::MIN;
    z[1] = i128::MAX;
    // Intersection of parabolas from q and p: s = ((f[q]+q²) − (f[p]+p²)) / (2q − 2p).
    // Compare with floor to stay in integers: envelope test uses s numerators.
    let inter = |q: usize, p: usize| -> i128 {
        let num = (f[q] as i128 + (q * q) as i128) - (f[p] as i128 + (p * p) as i128);
        let den = 2 * (q as i128 - p as i128);
        num.div_euclid(den)
    };
    for q in first + 1..n {
        if f[q] >= INF {
            continue;
        }
        let mut s = inter(q, v[k]);
        while s <= z[k] {
            if k == 0 {
                break;
            }
            k -= 1;
            s = inter(q, v[k]);
        }
        if s <= z[k] && k == 0 {
            v[0] = q;
            z[0] = i128::MIN;
            z[1] = i128::MAX;
            continue;
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = i128::MAX;
    }
    let mut k = 0usize;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as i128 {
            k += 1;
        }
        let dq = q as i128 - v[k] as i128;
        *out = (dq * dq) as u64 + f[v[k]];
    }
}

/// Draws `barriers` into `image` (see [`apply_barriers`]) and segments it;
/// fragment merging never crosses a barrier line.
pub fn segment_with_barriers(
    image: &mut Gray8,
    grid: &RasterGrid,
    barriers: &[Barrier],
    p: Params,
) -> Result<Segmentation, VisionError> {
    apply_barriers(image, grid, barriers)?;
    if barriers.is_empty() {
        return segment_masked(image, p, None);
    }
    let w = image.width() as usize;
    let mut blocked = vec![false; w * image.height() as usize];
    for b in barriers {
        for (x, y) in barrier_cells(grid, b) {
            if x < image.width() && y < image.height() {
                blocked[y as usize * w + x as usize] = true;
            }
        }
    }
    segment_masked(image, p, Some(&blocked))
}

/// Segments the free space of `image` (intensity, 0 = black).
pub fn segment(image: &Gray8, p: Params) -> Result<Segmentation, VisionError> {
    segment_masked(image, p, None)
}

/// [`segment`] where `blocked` pixels (barrier lines) are never a thin line
/// for fragment merging.
fn segment_masked(
    image: &Gray8,
    p: Params,
    blocked: Option<&[bool]>,
) -> Result<Segmentation, VisionError> {
    if p.ink_threshold == 0 {
        return Err(VisionError::ZeroInkThreshold);
    }
    let (w, h) = (image.width(), image.height());
    let (wu, hu) = (w as usize, h as usize);
    let ink: Vec<bool> = image
        .data()
        .iter()
        .map(|&v| 255 - v >= p.ink_threshold)
        .collect();
    let r2 = u64::from(p.close_radius) * u64::from(p.close_radius);
    let closed: Vec<bool> = if p.close_radius == 0 {
        ink.clone()
    } else {
        distance2(&ink, wu, hu).iter().map(|&d| d <= r2).collect()
    };

    // Label free space (4-connected), union-find, then renumber in raster order.
    let mut parent: Vec<u32> = (0..(wu * hu) as u32).collect();
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    for y in 0..hu {
        for x in 0..wu {
            let i = y * wu + x;
            if closed[i] {
                continue;
            }
            for j in [
                if x > 0 { Some(i - 1) } else { None },
                if y > 0 { Some(i - wu) } else { None },
            ]
            .into_iter()
            .flatten()
            {
                if !closed[j] {
                    let (a, b) = (find(&mut parent, i as u32), find(&mut parent, j as u32));
                    if a != b {
                        let (lo, hi) = (a.min(b), a.max(b));
                        parent[hi as usize] = lo;
                    }
                }
            }
        }
    }
    let mut labels = vec![0u32; wu * hu];
    let mut root_to_id = std::collections::HashMap::new();
    let mut next = 1u32;
    for i in 0..wu * hu {
        if closed[i] {
            continue;
        }
        let r = find(&mut parent, i as u32);
        let id = match root_to_id.get(&r) {
            Some(&id) => id,
            None => {
                if next > MAX_REGIONS {
                    return Err(VisionError::WorkBudget);
                }
                root_to_id.insert(r, next);
                next += 1;
                next - 1
            }
        };
        labels[i] = id;
    }
    drop(parent);

    // Regrow into the dilation ring (free in `ink`, sealed in `closed`) by multi-source
    // BFS up to `close_radius` steps, never entering original ink. Raster-order seeds.
    if p.close_radius > 0 {
        let mut dist = vec![u32::MAX; wu * hu];
        let mut q = VecDeque::new();
        for i in 0..wu * hu {
            if labels[i] != 0 {
                dist[i] = 0;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            if dist[i] >= p.close_radius {
                continue;
            }
            let (x, y) = (i % wu, i / wu);
            let nbrs = [
                (x > 0).then(|| i - 1),
                (x + 1 < wu).then(|| i + 1),
                (y > 0).then(|| i - wu),
                (y + 1 < hu).then(|| i + wu),
            ];
            for j in nbrs.into_iter().flatten() {
                if !ink[j] && labels[j] == 0 && dist[j] == u32::MAX {
                    labels[j] = labels[i];
                    dist[j] = dist[i] + 1;
                    q.push_back(j);
                }
            }
        }
    }

    // Region stats.
    let n = (next - 1) as usize;
    let mut regions: Vec<Region> = (1..=n as u32)
        .map(|id| Region {
            id,
            area: 0,
            bbox: [u32::MAX, u32::MAX, 0, 0],
            touches_border: false,
            kept: true,
            parent: None,
            ink: false,
            stair: false,
        })
        .collect();
    for y in 0..hu {
        for x in 0..wu {
            let l = labels[y * wu + x];
            if l == 0 {
                continue;
            }
            let r = &mut regions[l as usize - 1];
            r.area += 1;
            r.bbox[0] = r.bbox[0].min(x as u32);
            r.bbox[1] = r.bbox[1].min(y as u32);
            r.bbox[2] = r.bbox[2].max(x as u32 + 1);
            r.bbox[3] = r.bbox[3].max(y as u32 + 1);
            if x == 0 || y == 0 || x + 1 == wu || y + 1 == hu {
                r.touches_border = true;
            }
        }
    }

    // Drop small regions (relabel to 0) but keep ids stable.
    for r in regions.iter_mut() {
        r.kept = r.area >= u64::from(p.min_area);
    }
    for l in labels.iter_mut() {
        if *l != 0 && regions[*l as usize - 1].area < u64::from(p.min_area) {
            *l = 0;
        }
    }
    merge::merge_fragments(
        &mut labels,
        wu,
        hu,
        &mut regions,
        p.separator,
        p.tread_max,
        blocked,
    );

    let labels = LabelMap::new(w, h, labels).map_err(|e| VisionError::Raster(format!("{e:?}")))?;
    let canvas = u64::from(w) * u64::from(h);
    let parents = containment(
        &labels,
        &regions,
        p.min_area,
        MIN_CONTAINMENT_WORK.max(canvas.saturating_mul(16)),
    )?;
    for (r, parent) in regions.iter_mut().zip(parents) {
        r.parent = parent;
    }
    // Ink regions come after containment: they are never parents or children.
    let mut labels = labels.into_data();
    ink::add_ink_regions(
        &mut labels,
        &ink,
        wu,
        hu,
        &mut regions,
        p.ink_min / 2,
        p.ink_min_area,
    )?;
    let labels = LabelMap::new(w, h, labels).map_err(|e| VisionError::Raster(format!("{e:?}")))?;
    let regions = Regions::new(w, h, regions).map_err(VisionError::Region)?;
    Ok(Segmentation { labels, regions })
}

/// Containment work (Exterior pixels plus candidate checks): the larger of
/// this and 16 × the canvas (Codex 2E review).
pub const MIN_CONTAINMENT_WORK: u64 = 64_000_000;

/// For each kept, non-border region A (tightest bounding box first), the
/// pixels enclosed by A's outer boundary are found with [`Exterior`]; every
/// other kept, non-border region whose bbox lies inside A's with a strictly
/// smaller box area, and whose first pixel is enclosed, gets A as parent
/// unless it already has a tighter one. Candidates are found through an
/// index of bbox corners by row; work beyond `work` fails with
/// [`VisionError::WorkBudget`].
fn containment(
    labels: &LabelMap,
    regions: &[Region],
    min_area: u32,
    mut work: u64,
) -> Result<Vec<Option<u32>>, VisionError> {
    let region = |id: u32| &regions[id as usize - 1];
    let mut order: Vec<u32> = regions
        .iter()
        .filter(|r| r.area >= u64::from(min_area) && !r.touches_border)
        .map(|r| r.id)
        .collect();
    // Tightest container first: order by bounding-box area, not pixel area. A thin
    // ring can enclose an interior with far more pixels than itself.
    let bbox_area = |id: u32| {
        let [x0, y0, x1, y1] = region(id).bbox;
        u64::from(x1 - x0) * u64::from(y1 - y0)
    };
    order.sort_by_key(|&id| (bbox_area(id), id));
    // Top-left corners sorted by (y, x), for range queries per row.
    let mut corners: Vec<(u32, u32, u32)> = order
        .iter()
        .map(|&id| (region(id).bbox[1], region(id).bbox[0], id))
        .collect();
    corners.sort_unstable();
    let w = labels.width() as usize;
    let first_px: Vec<Option<usize>> = {
        let mut v = vec![None; regions.len()];
        for (i, &l) in labels.data().iter().enumerate() {
            if l != 0 && v[l as usize - 1].is_none() {
                v[l as usize - 1] = Some(i);
            }
        }
        v
    };
    let mut charge = |n: u64| -> Result<(), VisionError> {
        work = work.checked_sub(n).ok_or(VisionError::WorkBudget)?;
        Ok(())
    };
    let mut parents: Vec<Option<u32>> = vec![None; regions.len()];
    for &a in &order {
        let [bx0, by0, bx1, by1] = region(a).bbox;
        // Children have strictly smaller boxes inside A's, so a region with
        // a 1 x 1 box has none; skip its Exterior.
        if bbox_area(a) <= 1 {
            continue;
        }
        charge(u64::from(bx1 - bx0 + 2) * u64::from(by1 - by0 + 2))?;
        let exterior = Exterior::of(labels, a, region(a).bbox);
        for y in by0..by1 {
            charge(1)?;
            let lo = corners.partition_point(|&(cy, cx, _)| (cy, cx) < (y, bx0));
            for &(cy, cx, b) in &corners[lo..] {
                if cy != y || cx >= bx1 {
                    break;
                }
                charge(1)?;
                if b == a || parents[b as usize - 1].is_some() {
                    continue;
                }
                let [_, _, cx1, cy1] = region(b).bbox;
                // A child's bbox lies inside the container's and is strictly
                // smaller, which also rules out mutual containment.
                if cx1 > bx1 || cy1 > by1 || bbox_area(b) >= bbox_area(a) {
                    continue;
                }
                if let Some(i) = first_px[b as usize - 1]
                    && exterior.encloses((i % w) as u32, (i / w) as u32)
                {
                    parents[b as usize - 1] = Some(a);
                }
            }
        }
    }
    Ok(parents)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Coverage (255 = ink) to an intensity image.
    fn image(cov: &[u8], w: u32, h: u32) -> Gray8 {
        Gray8::new(w, h, cov.iter().map(|&c| 255 - c).collect()).unwrap()
    }

    fn brute(mask: &[bool], w: usize, h: usize) -> Vec<u64> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                (0..w * h)
                    .filter(|&j| mask[j])
                    .map(|j| {
                        let (a, b) = ((j % w) as i64 - x, (j / w) as i64 - y);
                        (a * a + b * b) as u64
                    })
                    .min()
                    .unwrap_or(u64::MAX / 4)
            })
            .collect()
    }

    #[test]
    fn distance_transform_is_exact() {
        let (w, h) = (23, 17);
        let mut s = 7u64;
        let mask: Vec<bool> = (0..w * h)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                (s >> 60) == 0
            })
            .collect();
        assert_eq!(distance2(&mask, w, h), brute(&mask, w, h));
    }

    /// A 1-px free ring between two ink outlines encloses a much larger interior:
    /// the interior must become the ring's child even though it has more pixels.
    #[test]
    fn thin_ring_contains_larger_interior() {
        let (w, h) = (50u32, 50u32);
        let mut cov = vec![0u8; (w * h) as usize];
        let mut outline = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    if x == x0 || y == y0 || x + 1 == x1 || y + 1 == y1 {
                        cov[(y * w + x) as usize] = 255;
                    }
                }
            }
        };
        outline(5, 5, 45, 45);
        outline(7, 7, 43, 43); // ring of free pixels at distance 1 between the outlines
        let seg = segment(
            &image(&cov, w, h),
            Params {
                ink_threshold: 128,
                close_radius: 0,
                min_area: 4,
                separator: 0,
                tread_max: 0,
                ink_min: 0,
                ink_min_area: 4,
            },
        )
        .unwrap();
        let ring = seg.label(20, 6);
        let interior = seg.label(25, 25);
        assert!(ring != 0 && interior != 0 && ring != interior);
        assert!(seg.region(interior).area > seg.region(ring).area);
        assert_eq!(seg.region(interior).parent, Some(ring));
        assert_eq!(seg.rooms(), vec![ring]);
        let rooms = seg.room_labels();
        assert_eq!(
            rooms[(25 * w + 25) as usize],
            ring,
            "child maps to its room"
        );
        assert_eq!(rooms[0], 0, "border region is not a room");
    }

    /// Two rooms in a box; a 4-px gap in the partition. r=1 leaks, r=2 seals.
    #[test]
    fn closing_seals_small_gaps_and_containment_finds_children() {
        let (w, h) = (60u32, 40u32);
        let mut cov = vec![0u8; (w * h) as usize];
        let mut ink = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        };
        ink(5, 5, 55, 7);
        ink(5, 33, 55, 35);
        ink(5, 5, 7, 35);
        ink(53, 5, 55, 35);
        ink(29, 7, 31, 18);
        ink(29, 22, 31, 33); // gap rows 18..22
        // A small square inside the left room, 5 px from the walls (more than 2·r for r=2).
        ink(12, 12, 20, 13);
        ink(12, 20, 20, 21);
        ink(12, 12, 13, 21);
        ink(19, 12, 20, 21);
        let p = |r| Params {
            ink_threshold: 128,
            close_radius: r,
            min_area: 4,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 4,
        };
        let leak = segment(&image(&cov, w, h), p(1)).unwrap();
        assert_eq!(leak.rooms().len(), 1, "gap of 4 px is not sealed by r=1");
        let sealed = segment(&image(&cov, w, h), p(2)).unwrap();
        assert_eq!(sealed.rooms().len(), 2);
        let inner = sealed.label(16, 16);
        let left = sealed.label(10, 28);
        assert_ne!(inner, 0);
        assert_eq!(sealed.region(inner).parent, Some(left));
    }

    #[test]
    fn profile_converts_page_units_to_pixels() {
        let p = Profile {
            ink_threshold: 128,
            close_radius_cpt: 150,
            min_area_pt2: 100,
        };
        // 1.5 pt at 150 dpi = 3.125 px -> 3; 100 pt² -> 434.03 px² -> 434 (spike 0.7).
        assert_eq!(
            p.params(150.0).unwrap(),
            Params {
                ink_threshold: 128,
                close_radius: 3,
                min_area: 434,
                separator: 3,
                tread_max: 38,
                ink_min: 8,
                ink_min_area: 434,
            }
        );
        // Task Q5.1: a smaller free-space minimum keeps ink regions at 100 pt².
        let small = Profile {
            min_area_pt2: 20,
            ..p
        }
        .params(150.0)
        .unwrap();
        assert_eq!((small.min_area, small.ink_min_area), (86, 434));
        let large = Profile {
            min_area_pt2: 400,
            ..p
        }
        .params(150.0)
        .unwrap();
        assert_eq!(large.ink_min_area, large.min_area, "never below min_area");
        assert_eq!(
            p.params(72.0).unwrap().close_radius,
            2,
            "1.5 px rounds half away from zero"
        );
        assert_eq!(p.canonical(), "thr128-r150cpt-min100pt2");
        // Exact boundaries that f64 arithmetic got wrong (Codex 2A review):
        // 0.36 pt at 100 dpi is exactly 0.5 px -> 1; 1296 pt² at 110 dpi is
        // exactly 3025 px².
        let edge = Profile {
            ink_threshold: 1,
            close_radius_cpt: 36,
            min_area_pt2: 1296,
        };
        assert_eq!(edge.params(100.0).unwrap().close_radius, 1);
        assert_eq!(edge.params(110.0).unwrap().min_area, 3025);
        // Exhaustive check against exact rational arithmetic.
        for dpi in [1u128, 71, 72, 100, 110, 150, 300, 600] {
            for v in 0..2000u32 {
                let q = Profile {
                    ink_threshold: 1,
                    close_radius_cpt: v,
                    min_area_pt2: v,
                };
                let got = q.params(dpi as f64).unwrap();
                let (n, d) = (u128::from(v) * dpi, 7200u128);
                let want_r = n / d + u128::from(2 * (n % d) >= d);
                assert_eq!(u128::from(got.close_radius), want_r, "r {v} @ {dpi}");
                assert_eq!(u128::from(got.min_area), u128::from(v) * dpi * dpi / 5184);
            }
        }
        for bad in [
            0.0,
            -1.0,
            0.5,
            150.5,
            10_001.0,
            f64::NAN,
            f64::INFINITY,
            1e300,
        ] {
            assert_eq!(p.params(bad), Err(VisionError::InvalidDpi), "{bad}");
        }
        let zero = Profile {
            ink_threshold: 0,
            ..p
        };
        assert_eq!(zero.params(150.0), Err(VisionError::ZeroInkThreshold));
    }

    #[test]
    fn zero_threshold_is_rejected_and_intensity_is_inverted() {
        let img = Gray8::filled(4, 4, 255).unwrap();
        let p = Params {
            ink_threshold: 0,
            close_radius: 0,
            min_area: 1,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 4,
        };
        assert_eq!(segment(&img, p), Err(VisionError::ZeroInkThreshold));
        // A white canvas is one free region touching the border: no rooms.
        let seg = segment(
            &img,
            Params {
                ink_threshold: 1,
                ..p
            },
        )
        .unwrap();
        assert_eq!(seg.regions.len(), 1);
        assert!(seg.rooms().is_empty());
        // Intensity 200 is coverage 55: ink at threshold 55, free at 56.
        let grey = Gray8::filled(4, 4, 200).unwrap();
        assert!(
            segment(
                &grey,
                Params {
                    ink_threshold: 55,
                    ..p
                }
            )
            .unwrap()
            .regions
            .is_empty()
        );
        assert_eq!(
            segment(
                &grey,
                Params {
                    ink_threshold: 56,
                    ..p
                }
            )
            .unwrap()
            .regions
            .len(),
            1
        );
    }

    fn grid(w: u32, h: u32) -> RasterGrid {
        RasterGrid {
            dpi: 72.0,
            width: w,
            height: h,
        }
    }

    fn barrier(x0: f64, y0: f64, x1: f64, y1: f64) -> Barrier {
        use planpaint_domain::{BarrierSource, Point};
        Barrier::new(Point::new(x0, y0), Point::new(x1, y1), BarrierSource::User).unwrap()
    }

    /// Two rooms joined by a 4-px gap merge; a barrier across the gap splits
    /// them, at r = 0 and with closing. A barrier that stops short does not.
    #[test]
    fn barrier_across_a_gap_separates_rooms() {
        let (w, h) = (60u32, 40u32);
        let mut cov = vec![0u8; (w * h) as usize];
        let mut ink = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        };
        ink(5, 5, 55, 7);
        ink(5, 33, 55, 35);
        ink(5, 5, 7, 35);
        ink(53, 5, 55, 35);
        ink(29, 7, 31, 18);
        ink(29, 22, 31, 33); // gap rows 18..22
        let p = |r| Params {
            ink_threshold: 128,
            close_radius: r,
            min_area: 4,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 4,
        };
        let base = image(&cov, w, h);
        assert_eq!(segment(&base, p(0)).unwrap().rooms().len(), 1, "gap merges");

        for b in [
            barrier(30.0, 17.5, 30.0, 22.5), // vertical, inside the wall column
            barrier(29.2, 22.9, 30.9, 17.1), // steep diagonal, reversed direction
            barrier(25.0, 16.0, 35.0, 24.0), // shallow diagonal across the gap
        ] {
            for r in [0, 2] {
                let mut img = base.clone();
                apply_barriers(&mut img, &grid(w, h), &[b]).unwrap();
                let seg = segment(&img, p(r)).unwrap();
                assert_eq!(seg.rooms().len(), 2, "{b:?} r={r}");
                assert_ne!(seg.label(10, 20), seg.label(45, 20));
            }
        }
        // Negative control: the gap is rows 18..=21; a barrier over rows
        // 19..=21 leaves row 18 open and the rooms stay merged.
        let mut img = base.clone();
        apply_barriers(&mut img, &grid(w, h), &[barrier(30.0, 19.0, 30.0, 21.9)]).unwrap();
        assert_eq!(segment(&img, p(0)).unwrap().rooms().len(), 1);
    }

    /// Codex 2C review: barriers with the same identity draw the same pixels,
    /// and an unclipped endpoint keeps its exact cell.
    #[test]
    fn barrier_pixels_do_not_depend_on_direction() {
        let g = grid(40, 40);
        let cells = |b: Barrier| {
            barrier_cells(&g, &b)
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
        };
        for (x0, y0, x1, y1) in [
            (1.0, 1.0, 2.0, 2.0),
            (0.5, 3.5, 30.5, 17.25),
            (35.0, 2.0, 3.0, 33.0),
            (10.0, 10.0, 10.0, 30.0),
        ] {
            assert_eq!(
                cells(barrier(x0, y0, x1, y1)),
                cells(barrier(x1, y1, x0, y0)),
                "({x0},{y0})-({x1},{y1})"
            );
        }
        // -0.01 .. 2.0: the end cell (2, 2) must be drawn.
        let c = barrier_cells(&g, &barrier(-0.01, -0.01, 2.0, 2.0));
        assert!(c.contains(&(2, 2)), "{c:?}");
    }

    #[test]
    fn barriers_are_clipped_bounded_and_checked() {
        let mut img = Gray8::filled(10, 10, 255).unwrap();
        // Far outside on both ends but crossing the canvas: drawn across it.
        apply_barriers(&mut img, &grid(10, 10), &[barrier(-1.0e7, 5.5, 1.0e7, 5.5)]).unwrap();
        assert!((0..10).all(|x| img.get(x, 5) == Some(0)));
        assert_eq!(img.data().iter().filter(|&&v| v == 0).count(), 10);
        // Entirely outside: nothing drawn.
        let mut img = Gray8::filled(10, 10, 255).unwrap();
        apply_barriers(&mut img, &grid(10, 10), &[barrier(20.0, 0.0, 30.0, 9.0)]).unwrap();
        assert!(img.data().iter().all(|&v| v == 255));
        // Every drawn chain is 4-connected.
        let mut img = Gray8::filled(10, 10, 255).unwrap();
        apply_barriers(&mut img, &grid(10, 10), &[barrier(0.5, 0.5, 9.5, 6.5)]).unwrap();
        let on: Vec<(u32, u32)> = (0..100)
            .filter(|i| img.data()[*i as usize] == 0)
            .map(|i| (i % 10, i / 10))
            .collect();
        assert_eq!(on.first(), Some(&(0, 0)));
        assert_eq!(on.last(), Some(&(9, 6)));
        assert_eq!(on.len(), 9 + 6 + 1, "|dx| + |dy| + 1 cells");
        // Size mismatch is an error.
        assert_eq!(
            apply_barriers(&mut img, &grid(11, 10), &[]),
            Err(VisionError::GridMismatch)
        );
    }

    /// White pixels at even (x, y) on black: one component per pixel.
    fn dots(side: u32) -> Gray8 {
        let data = (0..side * side)
            .map(|i| {
                if (i % side).is_multiple_of(2) && (i / side).is_multiple_of(2) {
                    255
                } else {
                    0
                }
            })
            .collect();
        Gray8::new(side, side, data).unwrap()
    }

    /// Codex 2E review: about 800 000 one-pixel regions segment in linear
    /// time (containment used to compare every pair), and more than
    /// `MAX_REGIONS` components fail before region tables are built.
    #[test]
    fn many_regions_are_bounded() {
        let p = Params {
            ink_threshold: 128,
            close_radius: 0,
            min_area: 1,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 4,
        };
        let start = std::time::Instant::now();
        let seg = segment(&dots(1790), p).unwrap();
        assert_eq!(seg.regions.len(), 895 * 895);
        assert!(seg.regions.as_slice().iter().all(|r| r.parent.is_none()));
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
        assert_eq!(segment(&dots(2002), p).err(), Some(VisionError::WorkBudget));
    }

    #[test]
    fn containment_work_is_budgeted() {
        // A ring around a room: one parent link, which a tiny budget refuses.
        let (w, h) = (40u32, 40u32);
        let mut cov = vec![0u8; (w * h) as usize];
        for y in 5..35 {
            for x in 5..35 {
                if (5..7).contains(&x)
                    || (33..35).contains(&x)
                    || (5..7).contains(&y)
                    || (33..35).contains(&y)
                {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        }
        for y in 15..25 {
            for x in 15..25 {
                if x == 15 || x == 24 || y == 15 || y == 24 {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        }
        let p = Params {
            ink_threshold: 128,
            close_radius: 0,
            min_area: 1,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 4,
        };
        let seg = segment(&image(&cov, w, h), p).unwrap();
        let regions = seg.regions.as_slice();
        let linked = regions.iter().filter(|r| r.parent.is_some()).count();
        assert_eq!(linked, 1, "{regions:?}");
        assert_eq!(
            containment(&seg.labels, regions, 1, 10).err(),
            Some(VisionError::WorkBudget)
        );
        let full = containment(&seg.labels, regions, 1, u64::MAX).unwrap();
        assert_eq!(full, regions.iter().map(|r| r.parent).collect::<Vec<_>>());
    }
}
