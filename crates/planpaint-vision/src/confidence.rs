//! Region features, uncertainty states and conservative gap analysis
//! (task 2.8; PROJECT_SPEC §5.2, TR-03, TR-29).
//!
//! Nothing here changes an analysis. Features are named measurements; the
//! state is a rule over them (versioned by [`CONFIDENCE_VERSION`] and the
//! profile's canonical string). There is deliberately **no numeric
//! confidence score**: it would need calibration against labelled plans
//! (task 2.11, TR-29).
//!
//! Gap proposals are virtual-wall *suggestions* across narrow necks (door
//! openings). They are never applied here; a user or agent approves one by
//! adding it as a [`Barrier`](planpaint_domain::Barrier).

use crate::{VisionError, barrier_cells, distance2};
use planpaint_domain::{Barrier, BarrierSource, Page, Point, Raster, RasterGrid, Regions, Word};
use planpaint_raster::{Exterior, LabelMap};
use std::collections::VecDeque;

/// A region whose own pixels are less than 1/`RING_SHARE` of its cell
/// (itself and everything it encloses) is a ring around its contents.
pub(crate) const RING_SHARE: u64 = 20;

pub const CONFIDENCE_VERSION: &str = "planpaint-vision/confidence/5";

/// Thresholds in 1/100 pt (exact, like [`crate::Profile`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfidenceProfile {
    /// A region whose inscribed radius is below this is a `Fragment`
    /// (hatch strips, hollow wall interiors, stair treads).
    pub thin_max_cpt: u32,
    /// Widest opening treated as a gap (door width). Parts of a region
    /// farther than half of this from its boundary form the cores that a
    /// proposal separates.
    pub gap_max_cpt: u32,
}

impl ConfidenceProfile {
    pub const DEFAULT: Self = Self {
        thin_max_cpt: 800,
        gap_max_cpt: 4800,
    };

    pub fn canonical(&self) -> String {
        format!("thin{}cpt-gap{}cpt", self.thin_max_cpt, self.gap_max_cpt)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionState {
    /// No rule fired. Not a claim that the region is a room.
    Candidate,
    /// Thinner than `thin_max`: probably part of a hatch, wall or symbol.
    Fragment,
    /// Contains at least one verified gap proposal: probably several rooms
    /// joined through an opening.
    Merged,
    /// An ink region (task 4.12): a cut wall, column or other thick ink mass.
    Ink,
}

/// What a region probably is (task Q2): a hint for painting, from the
/// segmentation flags, the containment hierarchy and the features. Like
/// the state it is not a claim; the painter decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// A top-level space: room, hall, terrace, corridor.
    Room,
    /// Treads, and landings between flights, merged into one stair.
    Stair,
    /// A region inside another: furniture, a fixture, a symbol's interior.
    Furniture,
    /// A thin top-level region: hollow wall interior, parapet band, sill,
    /// threshold, hatch strip.
    Strip,
    /// A large or solid ink region: cut wall with its hatch, column.
    Wall,
    /// A small ink region that is not a solid block: a dense symbol
    /// (planter, post, figure).
    Symbol,
}

/// Whether a word names a stair or a landing (Turkish or English).
fn names_stair(word: &str) -> bool {
    let w = word.to_lowercase();
    ["merdiven", "sahanl", "stair", "landing"]
        .iter()
        .any(|k| w.contains(k))
}

/// Ink regions at least this large (pt²) are walls whatever their shape.
pub const WALL_MIN_PT2: f64 = 500.0;
/// Smaller ink regions are walls (columns) when at least this large and
/// filling their box this much.
pub const COLUMN_MIN_PT2: f64 = 150.0;
pub const COLUMN_MIN_FILL: f64 = 0.9;
/// ... and at least this thick (pt; 14 cm at 1:50), so handrails, sills
/// and thresholds drawn as solid bars stay symbols.
pub const COLUMN_MIN_SIDE_PT: f64 = 8.0;

/// Features of one kept region that does not touch the page border,
/// measured on its filled area (its pixels and everything it encloses).
#[derive(Clone, Debug, PartialEq)]
pub struct RegionFeatures {
    pub region: u32,
    /// Pixels of the region and its descendants, in pt².
    pub area_pt2: f64,
    /// `area / bbox area` of those pixels, in (0, 1].
    pub bbox_fill: f64,
    /// Largest distance from a filled pixel to the filled area's boundary, pt.
    pub inscribed_pt: f64,
    /// Centre of the first pixel (raster order) at that distance: a label
    /// point that lies inside the region even for L or U shapes.
    pub anchor: Point<Page>,
    /// Number of descendant regions.
    pub descendants: u32,
    /// Words whose box centre lies in this region's filled area and in no
    /// smaller region's, in text-layer order.
    pub words: Vec<String>,
    /// Verified gap proposals inside this region.
    pub proposals: u32,
    pub state: RegionState,
    pub kind: RegionKind,
}

/// A suggested virtual wall across a narrow neck of one region.
#[derive(Clone, Debug, PartialEq)]
pub struct GapProposal {
    pub region: u32,
    pub from: Point<Page>,
    pub to: Point<Page>,
    /// Length of the cut through the region, pt (≈ opening width).
    pub width_pt: f64,
    /// Areas of the two sides (geodesic partition of the region), pt².
    pub sides_pt2: [f64; 2],
    /// The region touches the page border: the proposal would close a room
    /// that is open to the outside.
    pub open: bool,
}

impl GapProposal {
    /// The proposal as a barrier, once approved by `source`.
    pub fn approve(&self, source: BarrierSource) -> Option<Barrier> {
        Barrier::new(self.from, self.to, source).ok()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assessment {
    /// Kept, non-border regions in id order.
    pub regions: Vec<RegionFeatures>,
    /// Sorted by region, then by the raster order of the cores.
    pub proposals: Vec<GapProposal>,
}

/// Largest window (a region's bbox plus one pixel) assessed, in pixels. About
/// 30 bytes of working memory per pixel. Larger border regions are skipped
/// (they have no features, only `open` proposals); larger other regions fail
/// with [`VisionError::WorkBudget`].
pub const MAX_WINDOW_PIXELS: u64 = 16_000_000;

/// Total pixels scanned (windows and verification floods): the larger of
/// this and 16 × the canvas.
pub const MIN_WORK_PIXELS: u64 = 64_000_000;

/// Exact thresholds in squared pixels, as fractions `num / den` (Codex 2D
/// review: no floating-point rounding at the boundaries).
#[derive(Clone, Copy, Debug)]
struct Thresholds {
    /// Gap radius² = (gap_cpt · dpi)² / 14400².
    gap_num: u128,
    gap_den: u128,
    /// Thin radius² = (thin_cpt · dpi)² / 7200².
    thin_num: u128,
    thin_den: u128,
    /// Gap radius in pixels, for lengths only.
    r: f64,
}

impl Thresholds {
    fn new(profile: &ConfidenceProfile, dpi: f64) -> Result<Self, VisionError> {
        if !(dpi.is_finite()
            && dpi >= 1.0
            && dpi <= f64::from(crate::MAX_DPI)
            && dpi.fract() == 0.0)
        {
            return Err(VisionError::InvalidDpi);
        }
        let dpi = dpi as u128;
        let gap = u128::from(profile.gap_max_cpt) * dpi;
        let thin = u128::from(profile.thin_max_cpt) * dpi;
        Ok(Self {
            gap_num: gap * gap,
            gap_den: 14400 * 14400,
            thin_num: thin * thin,
            thin_den: 7200 * 7200,
            r: gap as f64 / 14400.0,
        })
    }
    /// `d2 > r²`.
    fn beyond_gap(&self, d2: u64) -> bool {
        u128::from(d2) * self.gap_den > self.gap_num
    }
    /// `pixels >= r²` (a core big enough to count).
    fn big_core(&self, pixels: u64) -> bool {
        u128::from(pixels) * self.gap_den >= self.gap_num
    }
    /// `d2 < thin²`.
    fn thin(&self, d2: u64) -> bool {
        u128::from(d2) * self.thin_den < self.thin_num
    }
}

/// Remaining pixels of work.
struct Budget(u64);

impl Budget {
    fn charge(&mut self, pixels: u64) -> Result<(), VisionError> {
        self.0 = self.0.checked_sub(pixels).ok_or(VisionError::WorkBudget)?;
        Ok(())
    }
}

/// Descendant counts and pixel areas including descendants, indexed by id.
/// Children have strictly smaller boxes than their parents (validated by
/// `Regions`), so visiting by box area accumulates bottom-up in one pass.
fn cell_totals(regions: &Regions) -> (Vec<u32>, Vec<u64>) {
    let n = regions.len();
    let mut descendants = vec![0u32; n + 1];
    let mut area = vec![0u64; n + 1];
    let mut order: Vec<&planpaint_domain::Region> = regions.as_slice().iter().collect();
    let box_area = |r: &planpaint_domain::Region| {
        u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1])
    };
    order.sort_by_key(|r| (box_area(r), r.id));
    for r in order {
        area[r.id as usize] += r.area;
        if let Some(p) = r.parent {
            descendants[p as usize] += 1 + descendants[r.id as usize];
            area[p as usize] += area[r.id as usize];
        }
    }
    (descendants, area)
}

/// Measures every kept region and proposes barriers across narrow necks.
/// The grid's dpi must be a whole number in `1..=MAX_DPI`.
pub fn assess(
    labels: &LabelMap,
    regions: &Regions,
    grid: &RasterGrid,
    words: &[Word],
    profile: &ConfidenceProfile,
) -> Result<Assessment, VisionError> {
    let canvas = u64::from(grid.width) * u64::from(grid.height);
    assess_within(
        labels,
        regions,
        grid,
        words,
        profile,
        MIN_WORK_PIXELS.max(canvas.saturating_mul(16)),
    )
}

fn assess_within(
    labels: &LabelMap,
    regions: &Regions,
    grid: &RasterGrid,
    words: &[Word],
    profile: &ConfidenceProfile,
    work: u64,
) -> Result<Assessment, VisionError> {
    if (labels.width(), labels.height()) != (grid.width, grid.height)
        || (regions.width(), regions.height()) != (grid.width, grid.height)
    {
        return Err(VisionError::GridMismatch);
    }
    let t = Thresholds::new(profile, grid.dpi)?;
    let mut budget = Budget(work);
    let scale = grid.scale();
    let to_raster = grid.page_to_raster();
    // Word centres sorted by (y, x) for per-row range queries.
    let mut centres: Vec<(u32, u32, usize)> = words
        .iter()
        .enumerate()
        .filter_map(|(k, w)| {
            let c = to_raster.apply(Point::new(
                (w.bbox[0] + w.bbox[2]) / 2.0,
                (w.bbox[1] + w.bbox[3]) / 2.0,
            ));
            (c.x >= 0.0
                && c.y >= 0.0
                && c.x < f64::from(grid.width)
                && c.y < f64::from(grid.height))
            .then_some((c.y as u32, c.x as u32, k))
        })
        .collect();
    centres.sort_unstable();
    let (descendants, cell_area) = cell_totals(regions);

    // Innermost region (smallest bbox area) whose filled area holds each word.
    let mut word_owner: Vec<Option<(u64, u32)>> = vec![None; words.len()];
    let mut features = Vec::new();
    let mut proposals = Vec::new();
    for r in regions.as_slice() {
        if !r.kept || r.area == 0 {
            continue;
        }
        let win = Window::around(r.bbox, grid.width, grid.height);
        let pixels = win.len() as u64;
        if pixels > MAX_WINDOW_PIXELS {
            if r.touches_border {
                continue;
            }
            return Err(VisionError::WorkBudget);
        }
        budget.charge(pixels)?;
        let exterior = (!r.touches_border).then(|| Exterior::of(labels, r.id, r.bbox));
        let inside: Vec<bool> = (0..win.len())
            .map(|i| {
                let (x, y) = win.xy(i);
                match &exterior {
                    Some(e) => e.encloses(x, y),
                    None => labels.get(x, y) == Some(r.id),
                }
            })
            .collect();
        let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
        let d2 = distance2(&outside, win.w, win.h);
        drop(outside);
        // Largest distance and its first pixel (strictly greater keeps the
        // first in raster order).
        let (mut max_d2, mut anchor_i) = (0u64, 0usize);
        for (i, (&inn, &d)) in inside.iter().zip(&d2).enumerate() {
            if inn && d > max_d2 {
                (max_d2, anchor_i) = (d, i);
            }
        }
        let box_area = u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1]);

        if !r.touches_border {
            for y in win.y0..win.y0 + win.h as u32 {
                let lo = centres.partition_point(|&(cy, cx, _)| (cy, cx) < (y, win.x0));
                for &(cy, cx, k) in &centres[lo..] {
                    if cy != y || !win.contains(cx, cy) {
                        break;
                    }
                    if inside[win.index(cx, cy)] && word_owner[k].is_none_or(|(a, _)| box_area < a)
                    {
                        word_owner[k] = Some((box_area, r.id));
                    }
                }
            }
        }

        let found = if t.beyond_gap(max_d2) && !r.ink {
            gaps(
                labels,
                r.id,
                r.touches_border,
                &win,
                &inside,
                &d2,
                &t,
                grid,
                scale,
                &mut budget,
            )?
        } else {
            Vec::new()
        };
        if !r.touches_border {
            let state = if r.ink {
                RegionState::Ink
            } else if t.thin(max_d2) {
                RegionState::Fragment
            } else if !found.is_empty() {
                RegionState::Merged
            } else {
                RegionState::Candidate
            };
            let area_pt2 = cell_area[r.id as usize] as f64 / (scale * scale);
            let bbox_fill = cell_area[r.id as usize] as f64 / box_area as f64;
            let kind = if r.ink {
                if area_pt2 >= WALL_MIN_PT2
                    || (area_pt2 >= COLUMN_MIN_PT2
                        && bbox_fill >= COLUMN_MIN_FILL
                        && f64::from((r.bbox[2] - r.bbox[0]).min(r.bbox[3] - r.bbox[1])) / scale
                            >= COLUMN_MIN_SIDE_PT)
                {
                    RegionKind::Wall
                } else {
                    RegionKind::Symbol
                }
            } else if r.stair {
                RegionKind::Stair
            } else if r.area.saturating_mul(RING_SHARE) < cell_area[r.id as usize] {
                // Task Q5.3: a hairline ring around what it encloses (an
                // outer wall drawn as two lines) is a strip, never a room.
                RegionKind::Strip
            } else if r.parent.is_some() {
                RegionKind::Furniture
            } else if state == RegionState::Fragment {
                RegionKind::Strip
            } else {
                RegionKind::Room
            };
            features.push(RegionFeatures {
                region: r.id,
                area_pt2,
                bbox_fill,
                inscribed_pt: (max_d2 as f64).sqrt() / scale,
                anchor: {
                    let (x, y) = win.xy(anchor_i);
                    grid.raster_to_page()
                        .apply(Point::<Raster>::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                },
                descendants: descendants[r.id as usize],
                words: Vec::new(),
                proposals: found.len() as u32,
                state,
                kind,
            });
        }
        proposals.extend(found);
    }
    for (k, owner) in word_owner.iter().enumerate() {
        if let Some((_, id)) = owner
            && let Ok(i) = features.binary_search_by_key(id, |f| f.region)
        {
            features[i].words.push(words[k].text.clone());
        }
    }
    // Task Q5.3: a strip (thin, or a ring) or an ink region does not hold rooms. When an
    // outer wall is drawn as two lines with a hairline between them, that
    // strip encloses the whole floor; the spaces inside are rooms, not
    // furniture, so the region a child counts as inside is its nearest
    // ancestor that is neither.
    let holder = |id: u32| -> bool {
        features
            .binary_search_by_key(&id, |f| f.region)
            .is_ok_and(|i| {
                !matches!(
                    features[i].kind,
                    RegionKind::Strip | RegionKind::Wall | RegionKind::Symbol
                )
            })
    };
    let lifted: Vec<u32> = features
        .iter()
        .filter(|f| f.kind == RegionKind::Furniture)
        .filter(|f| {
            let mut up = regions.as_slice()[f.region as usize - 1].parent;
            while let Some(a) = up {
                if holder(a) {
                    return false;
                }
                up = regions.as_slice()[a as usize - 1].parent;
            }
            true
        })
        .map(|f| f.region)
        .collect();
    for f in &mut features {
        if lifted.binary_search(&f.region).is_ok() {
            f.kind = if f.state == RegionState::Fragment {
                RegionKind::Strip
            } else {
                RegionKind::Room
            };
        }
    }
    // A room labelled as a stair or landing is a stair (task Q2): escape
    // stairs whose treads did not merge still read as one.
    for f in &mut features {
        if f.kind == RegionKind::Room && f.words.iter().any(|w| names_stair(w)) {
            f.kind = RegionKind::Stair;
        }
    }
    Ok(Assessment {
        regions: features,
        proposals,
    })
}

/// A region's bbox grown by one pixel, clamped to the canvas.
struct Window {
    x0: u32,
    y0: u32,
    w: usize,
    h: usize,
}

impl Window {
    fn around(b: [u32; 4], width: u32, height: u32) -> Self {
        let x0 = b[0].saturating_sub(1);
        let y0 = b[1].saturating_sub(1);
        let x1 = b[2].saturating_add(1).min(width);
        let y1 = b[3].saturating_add(1).min(height);
        Self {
            x0,
            y0,
            w: (x1 - x0) as usize,
            h: (y1 - y0) as usize,
        }
    }
    fn len(&self) -> usize {
        self.w * self.h
    }
    fn xy(&self, i: usize) -> (u32, u32) {
        (self.x0 + (i % self.w) as u32, self.y0 + (i / self.w) as u32)
    }
    fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x0
            && y >= self.y0
            && ((x - self.x0) as usize) < self.w
            && ((y - self.y0) as usize) < self.h
    }
    fn index(&self, x: u32, y: u32) -> usize {
        (y - self.y0) as usize * self.w + (x - self.x0) as usize
    }
    fn neighbours(&self, i: usize) -> [Option<usize>; 4] {
        let (x, y) = (i % self.w, i / self.w);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < self.w).then(|| i + 1),
            (y > 0).then(|| i - self.w),
            (y + 1 < self.h).then(|| i + self.w),
        ]
    }
}

/// 4-connected components of `set`, numbered from 1 in raster order, with
/// their sizes and first pixels (index 0 unused).
fn components(win: &Window, set: &[bool]) -> (Vec<u32>, Vec<u64>, Vec<usize>) {
    let mut comp = vec![0u32; set.len()];
    let mut sizes = vec![0u64];
    let mut firsts = vec![0usize];
    let mut queue = VecDeque::new();
    for start in 0..set.len() {
        if !set[start] || comp[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        sizes.push(0);
        firsts.push(start);
        comp[start] = id;
        queue.push_back(start);
        while let Some(i) = queue.pop_front() {
            sizes[id as usize] += 1;
            for j in win.neighbours(i).into_iter().flatten() {
                if set[j] && comp[j] == 0 {
                    comp[j] = id;
                    queue.push_back(j);
                }
            }
        }
    }
    (comp, sizes, firsts)
}

/// Gap proposals inside one region (see the module docs).
///
/// 1. Cores: pixels farther than `r` from the boundary; components smaller
///    than `r²` pixels are ignored.
/// 2. With two or more cores, every pixel goes to the core that reaches it
///    first (breadth-first over the region, cores seeded in order).
/// 3. For each pair of touching partitions, the cut is the principal axis
///    of their boundary pixels, extended by two pixels at each end. It must
///    be no longer than `2r` plus those four pixels: a cut through one
///    opening. This rejects cuts through a room too small to have a core of
///    its own, and single cuts across several openings.
/// 4. Verification: with the cut's barrier pixels removed, the two cores
///    must no longer be connected. Otherwise (for example two rooms joined
///    by two doors) nothing is proposed.
#[allow(clippy::too_many_arguments)]
fn gaps(
    labels: &LabelMap,
    region: u32,
    open: bool,
    win: &Window,
    inside: &[bool],
    d2: &[u64],
    t: &Thresholds,
    grid: &RasterGrid,
    scale: f64,
    budget: &mut Budget,
) -> Result<Vec<GapProposal>, VisionError> {
    let r = t.r;
    let core: Vec<bool> = inside
        .iter()
        .zip(d2)
        .map(|(&i, &d)| i && t.beyond_gap(d))
        .collect();
    let (comp, sizes, firsts) = components(win, &core);
    let big: Vec<u32> = (1..sizes.len() as u32)
        .filter(|&c| t.big_core(sizes[c as usize]))
        .collect();
    if big.len() < 2 {
        return Ok(Vec::new());
    }
    // Map component id -> partition 1..=k.
    let mut part_of = vec![0u32; sizes.len()];
    for (k, &c) in big.iter().enumerate() {
        part_of[c as usize] = k as u32 + 1;
    }
    let mut part = vec![0u32; inside.len()];
    let mut queue = VecDeque::new();
    for i in 0..inside.len() {
        let p = part_of[comp[i] as usize];
        if p != 0 {
            part[i] = p;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for j in win.neighbours(i).into_iter().flatten() {
            if inside[j] && part[j] == 0 {
                part[j] = part[i];
                queue.push_back(j);
            }
        }
    }
    let k = big.len();
    let mut area = vec![0u64; k + 1];
    for &p in &part {
        area[p as usize] += 1;
    }
    // Boundary pixels of each touching pair (i < j), pixels on the i side.
    let mut seams: std::collections::BTreeMap<(u32, u32), Vec<usize>> = Default::default();
    for i in 0..inside.len() {
        let a = part[i];
        if a == 0 {
            continue;
        }
        for j in win.neighbours(i).into_iter().flatten() {
            let b = part[j];
            if b > a {
                let seam = seams.entry((a, b)).or_default();
                if seam.last() != Some(&i) {
                    seam.push(i);
                }
            }
        }
    }
    let to_page = grid.raster_to_page();
    // Partition p (1-based) is core big[p - 1]; its first pixel.
    let first_core = |p: u32| firsts[big[p as usize - 1] as usize];
    let mut out = Vec::new();
    for ((a, b), seam) in seams {
        let pts: Vec<(f64, f64)> = seam
            .iter()
            .map(|&i| {
                let (x, y) = win.xy(i);
                (f64::from(x) + 0.5, f64::from(y) + 0.5)
            })
            .collect();
        let Some((from, to)) = cut_line(&pts) else {
            continue;
        };
        if (to.0 - from.0).hypot(to.1 - from.1) > 2.0 * r + 4.0 {
            continue;
        }
        if !square_ends(labels, region, from, to, r) {
            continue;
        }
        let from = to_page.apply(Point::<Raster>::new(from.0, from.1));
        let to = to_page.apply(Point::<Raster>::new(to.0, to.1));
        let Ok(barrier) = Barrier::new(from, to, BarrierSource::Agent) else {
            continue;
        };
        budget.charge(win.len() as u64)?;
        if !separates(win, inside, grid, &barrier, first_core(a), first_core(b)) {
            continue;
        }
        let s2 = scale * scale;
        out.push(GapProposal {
            region,
            from,
            to,
            width_pt: from.distance(to),
            sides_pt2: [area[a as usize] as f64 / s2, area[b as usize] as f64 / s2],
            open,
        });
    }
    Ok(out)
}

/// Whether the cut meets the ink square at both ends (task V.2): a door
/// opening runs from wall end to wall end, or square to a wall face, so the
/// region continues on both sides of the cut at each end. On the region's
/// own pixels (not its filled area, which can hold whole rooms it
/// surrounds): from the first region pixel at each end (at most 4 px in from the end), every step of
/// 1..=s pixels perpendicular to the cut, both ways, must stay in the region,
/// with s = max(2, round(r / 8)). A cut that slants across a wall face, as
/// across an open-plan neck between two offset walls, hits the face within a
/// few pixels and is not proposed.
fn square_ends(labels: &LabelMap, region: u32, from: (f64, f64), to: (f64, f64), r: f64) -> bool {
    let len = (to.0 - from.0).hypot(to.1 - from.1);
    if len == 0.0 {
        return false;
    }
    let u = ((to.0 - from.0) / len, (to.1 - from.1) / len);
    let n = (-u.1, u.0);
    let steps = (r / 8.0).round().max(2.0) as i32;
    let at = |x: f64, y: f64| -> bool {
        if !(x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0) {
            return false;
        }
        labels.get(x.floor() as u32, y.floor() as u32) == Some(region)
    };
    [(from, 1.0), (to, -1.0)].into_iter().all(|(e, dir)| {
        let Some(p) = (0..=4).map(f64::from).find_map(|t| {
            let p = (e.0 + dir * u.0 * t, e.1 + dir * u.1 * t);
            at(p.0, p.1).then_some(p)
        }) else {
            return false;
        };
        (1..=steps).all(|s| {
            let s = f64::from(s);
            at(p.0 + n.0 * s, p.1 + n.1 * s) && at(p.0 - n.0 * s, p.1 - n.1 * s)
        })
    })
}

/// Principal axis of the seam pixel centres, from end to end, extended by
/// two pixels each way. A single pixel gives no direction: `None`.
fn cut_line(pts: &[(f64, f64)]) -> Option<((f64, f64), (f64, f64))> {
    if pts.len() < 2 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let (mx, my) = (mx / n, my / n);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &(x, y) in pts {
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
        sxy += (x - mx) * (y - my);
    }
    // Major eigenvector of [[sxx, sxy], [sxy, syy]].
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (ux, uy) = (theta.cos(), theta.sin());
    let proj = |p: &(f64, f64)| (p.0 - mx) * ux + (p.1 - my) * uy;
    let t0 = pts.iter().map(proj).fold(f64::INFINITY, f64::min) - 2.0;
    let t1 = pts.iter().map(proj).fold(f64::NEG_INFINITY, f64::max) + 2.0;
    Some(((mx + t0 * ux, my + t0 * uy), (mx + t1 * ux, my + t1 * uy)))
}

/// Whether removing the barrier's pixels disconnects `a` from `b` within
/// the region.
fn separates(
    win: &Window,
    inside: &[bool],
    grid: &RasterGrid,
    barrier: &Barrier,
    a: usize,
    b: usize,
) -> bool {
    let mut open: Vec<bool> = inside.to_vec();
    for (x, y) in barrier_cells(grid, barrier) {
        if win.contains(x, y) {
            open[win.index(x, y)] = false;
        }
    }
    if !open[a] || !open[b] {
        return false;
    }
    let mut seen = vec![false; open.len()];
    let mut queue = VecDeque::from([a]);
    seen[a] = true;
    while let Some(i) = queue.pop_front() {
        if i == b {
            return false;
        }
        for j in win.neighbours(i).into_iter().flatten() {
            if open[j] && !seen[j] {
                seen[j] = true;
                queue.push_back(j);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Params, segment};
    use planpaint_raster::Gray8;

    /// White canvas with black rectangles `[x0, y0, x1, y1)` at 72 dpi
    /// (1 px = 1 pt).
    fn draw(w: u32, h: u32, walls: &[[u32; 4]]) -> (Gray8, RasterGrid) {
        let mut data = vec![255u8; (w * h) as usize];
        for &[x0, y0, x1, y1] in walls {
            for y in y0..y1 {
                for x in x0..x1 {
                    data[(y * w + x) as usize] = 0;
                }
            }
        }
        let grid = RasterGrid {
            dpi: 72.0,
            width: w,
            height: h,
        };
        (Gray8::new(w, h, data).unwrap(), grid)
    }

    fn frame(x0: u32, y0: u32, x1: u32, y1: u32) -> Vec<[u32; 4]> {
        vec![
            [x0, y0, x1, y0 + 4],
            [x0, y1 - 4, x1, y1],
            [x0, y0, x0 + 4, y1],
            [x1 - 4, y0, x1, y1],
        ]
    }

    fn params() -> Params {
        Params {
            ink_threshold: 128,
            close_radius: 0,
            min_area: 20,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 20,
        }
    }

    fn run(image: &Gray8, grid: &RasterGrid, words: &[Word]) -> (crate::Segmentation, Assessment) {
        let seg = segment(image, params()).unwrap();
        let a = assess(
            &seg.labels,
            &seg.regions,
            grid,
            words,
            &ConfidenceProfile::DEFAULT,
        )
        .unwrap();
        (seg, a)
    }

    fn rooms(a: &Assessment) -> Vec<&RegionFeatures> {
        a.regions
            .iter()
            .filter(|f| f.state != RegionState::Fragment)
            .collect()
    }

    /// Two 100 × 100 rooms joined by a 30 pt door in the partition.
    fn two_rooms(door: bool) -> Vec<[u32; 4]> {
        let mut w = frame(10, 10, 214, 114);
        if door {
            w.push([110, 10, 114, 47]);
            w.push([110, 77, 114, 114]);
        } else {
            w.push([110, 10, 114, 114]);
        }
        w
    }

    #[test]
    fn a_door_between_two_rooms_is_proposed_and_verified() {
        let (image, grid) = draw(230, 130, &two_rooms(true));
        let (seg, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 1, "merged through the door");
        assert_eq!(rooms(&a)[0].state, RegionState::Merged);
        assert_eq!(a.proposals.len(), 1, "{:?}", a.proposals);
        let p = &a.proposals[0];
        assert!(!p.open);
        // The cut lies in the door (x 110..114, y 47..77), roughly vertical.
        for q in [p.from, p.to] {
            assert!((105.0..=119.0).contains(&q.x), "{q:?}");
        }
        assert!((p.from.y - p.to.y).abs() > 25.0, "{p:?}");
        assert!(p.sides_pt2[0] > 8000.0 && p.sides_pt2[1] > 8000.0, "{p:?}");
        // Approving it and segmenting again separates the rooms.
        let mut cut = image.clone();
        let b = p.approve(BarrierSource::Agent).unwrap();
        crate::apply_barriers(&mut cut, &grid, &[b]).unwrap();
        let (_, after) = run(&cut, &grid, &[]);
        assert_eq!(rooms(&after).len(), 2);
        assert!(after.proposals.is_empty());
        assert!(
            rooms(&after)
                .iter()
                .all(|f| f.state == RegionState::Candidate)
        );
        let _ = seg;
    }

    #[test]
    fn closed_rooms_and_wide_l_shapes_get_no_proposals() {
        // Negative controls: no opening, and an L shape whose arms (60 pt)
        // are wider than the largest gap (48 pt).
        let (image, grid) = draw(230, 130, &two_rooms(false));
        let (_, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 2);
        assert!(a.proposals.is_empty());
        let mut walls = frame(10, 10, 150, 150);
        walls.push([74, 74, 150, 150]);
        let (image, grid) = draw(160, 160, &walls);
        let (seg, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 1);
        assert!(a.proposals.is_empty(), "{:?}", a.proposals);
        assert_eq!(rooms(&a)[0].state, RegionState::Candidate);
        // The anchor lies inside the L (its bbox centre, 80,80, does not).
        let anchor = rooms(&a)[0].anchor;
        let (x, y) = (anchor.x as u32, anchor.y as u32);
        assert!(
            !(74..150).contains(&x) || !(74..150).contains(&y),
            "{anchor:?}"
        );
        let label = seg.labels.get(x, y).unwrap();
        assert_eq!(label, rooms(&a)[0].region);
    }

    /// Rooms of 96 × 96 pt in a row (frame 4 pt thick), separated by 4 pt
    /// walls at the given x positions, each with a 30 pt door at y 45..75.
    fn row(walls_x: &[u32], width: u32) -> Vec<[u32; 4]> {
        let mut w = frame(10, 10, width, 114);
        for &x in walls_x {
            w.push([x, 10, x + 4, 45]);
            w.push([x, 75, x + 4, 114]);
        }
        w
    }

    #[test]
    fn a_chain_of_rooms_gets_one_proposal_per_door() {
        let (image, grid) = draw(330, 130, &row(&[110, 210], 314));
        let (_, a) = run(&image, &grid, &[]);
        assert_eq!(a.proposals.len(), 2, "{:?}", a.proposals);
        assert!((105.0..=119.0).contains(&a.proposals[0].from.x));
        assert!((205.0..=219.0).contains(&a.proposals[1].from.x));
        let mut cut = image.clone();
        let barriers: Vec<_> = a
            .proposals
            .iter()
            .map(|p| p.approve(BarrierSource::User).unwrap())
            .collect();
        crate::apply_barriers(&mut cut, &grid, &barriers).unwrap();
        assert_eq!(rooms(&run(&cut, &grid, &[]).1).len(), 3);
    }

    #[test]
    fn rooms_joined_in_a_cycle_get_no_proposal() {
        // Conservative: A, B (top) and C (bottom) are joined A–B, A–C and
        // B–C, so no single cut separates two of them.
        let mut walls = frame(10, 10, 214, 214);
        walls.extend([
            [110, 10, 114, 45],
            [110, 75, 114, 110],
            [10, 110, 40, 114],
            [70, 110, 150, 114],
            [180, 110, 214, 114],
        ]);
        let (image, grid) = draw(230, 230, &walls);
        let (_, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 1);
        assert!(a.proposals.is_empty(), "{:?}", a.proposals);
    }

    #[test]
    fn a_room_too_small_for_a_core_is_not_cut_in_half() {
        // A (96 wide) – M (56 wide) – B (96 wide). M has no core of its own,
        // so the boundary between A's and B's partitions runs through M's
        // middle, far from any wall: rejected, not proposed.
        let (image, grid) = draw(290, 130, &row(&[110, 170], 274));
        let (_, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 1);
        assert!(a.proposals.is_empty(), "{:?}", a.proposals);
    }

    #[test]
    fn openings_wider_than_the_gap_limit_are_not_proposed() {
        // A 60 pt opening, and two 30 pt doors around a free-standing post
        // (the post is enclosed by the room, so it is filled like furniture
        // and the doors act as one 64 pt opening).
        for partition in [
            vec![[110, 10, 114, 32], [110, 92, 114, 114]],
            vec![[110, 10, 114, 30], [110, 60, 114, 64], [110, 94, 114, 114]],
        ] {
            let mut walls = frame(10, 10, 214, 114);
            walls.extend(partition);
            let (image, grid) = draw(230, 130, &walls);
            let (_, a) = run(&image, &grid, &[]);
            assert_eq!(rooms(&a).len(), 1);
            assert!(a.proposals.is_empty(), "{:?}", a.proposals);
        }
    }

    #[test]
    fn thin_regions_are_fragments_and_words_find_their_room() {
        // A hollow wall: two 4 pt lines 10 pt apart enclose a 6 pt strip.
        let mut walls = frame(10, 10, 214, 114);
        walls.push([100, 14, 104, 110]);
        walls.push([110, 14, 114, 110]);
        let (image, grid) = draw(230, 130, &walls);
        let word = |t: &str, x: f64| Word {
            text: t.into(),
            bbox: [x - 5.0, 50.0, x + 5.0, 60.0],
            origin: Point::new(x - 5.0, 60.0),
        };
        let words = [
            word("LEFT", 50.0),
            word("WALL", 107.0),
            word("RIGHT", 160.0),
            word("OUT", 222.0),
        ];
        let (_, a) = run(&image, &grid, &words);
        assert_eq!(a.regions.len(), 3);
        let strip = a
            .regions
            .iter()
            .find(|f| f.state == RegionState::Fragment)
            .unwrap();
        assert!((strip.inscribed_pt - 3.0).abs() <= 1.0, "{strip:?}");
        assert_eq!(strip.words, ["WALL"]);
        let r = rooms(&a);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].words, ["LEFT"]);
        assert_eq!(r[1].words, ["RIGHT"]);
        assert!(
            r.iter()
                .all(|f| f.inscribed_pt > 40.0 && f.bbox_fill > 0.99)
        );
    }

    #[test]
    fn grid_mismatch_is_rejected() {
        let (image, grid) = draw(60, 40, &frame(5, 5, 55, 35));
        let seg = segment(&image, params()).unwrap();
        let other = RasterGrid { width: 61, ..grid };
        assert_eq!(
            assess(
                &seg.labels,
                &seg.regions,
                &other,
                &[],
                &ConfidenceProfile::DEFAULT
            ),
            Err(VisionError::GridMismatch)
        );
    }

    /// White-box: `gaps` on a hand-made mask (no hole filling), 1 px = 1 pt.
    /// `rects` are filled with "inside"; a one-pixel margin stays outside.
    fn gaps_on(w: usize, h: usize, rects: &[[usize; 4]]) -> Vec<GapProposal> {
        let mut inside = vec![false; w * h];
        for &[x0, y0, x1, y1] in rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    inside[y * w + x] = true;
                }
            }
        }
        let outside: Vec<bool> = inside.iter().map(|&v| !v).collect();
        let d2 = distance2(&outside, w, h);
        let win = Window { x0: 0, y0: 0, w, h };
        let grid = RasterGrid {
            dpi: 72.0,
            width: w as u32,
            height: h as u32,
        };
        let t = Thresholds::new(&ConfidenceProfile::DEFAULT, 72.0).unwrap();
        let labels = LabelMap::new(
            w as u32,
            h as u32,
            inside.iter().map(|&v| u32::from(v)).collect(),
        )
        .unwrap();
        gaps(
            &labels,
            1,
            false,
            &win,
            &inside,
            &d2,
            &t,
            &grid,
            1.0,
            &mut Budget(u64::MAX),
        )
        .unwrap()
    }

    #[test]
    fn slanted_necks_between_offset_walls_are_not_proposed() {
        // Task V.2 (`ezgi-cati` region 17): two open-plan areas overlapping
        // in an offset neck, whose narrowest crossing slants across a wall
        // face. Before V.2 both were proposed (44.4 pt wide).
        for (ox, oy) in [(20, 35), (35, 20)] {
            let found = gaps_on(
                260,
                260,
                &[[1, 100, 120, 259], [120 - ox, 1, 259, 100 + oy]],
            );
            assert!(found.is_empty(), "{ox} {oy}: {found:?}");
        }
        // A square neck (a doorway between two wall ends) is still proposed.
        let door = gaps_on(
            260,
            260,
            &[[1, 1, 120, 259], [140, 1, 259, 259], [119, 100, 141, 130]],
        );
        assert_eq!(door.len(), 1, "{door:?}");
    }

    #[test]
    fn cuts_across_several_openings_are_not_proposed() {
        // A (top) and B (bottom), 220 × 120, joined by two 20 pt corridors.
        // One straight cut would cross both, but it is far longer than one
        // opening, so nothing is proposed. One corridor: one proposal.
        let a = [1, 1, 221, 121];
        let b = [1, 201, 221, 321];
        let left = [11, 121, 31, 201];
        let right = [191, 121, 211, 201];
        let one = gaps_on(230, 330, &[a, b, left]);
        assert_eq!(one.len(), 1, "{one:?}");
        assert!(
            one[0].width_pt <= 52.0 && one[0].width_pt >= 20.0,
            "{one:?}"
        );
        let two = gaps_on(230, 330, &[a, b, left, right]);
        assert!(two.is_empty(), "{two:?}");
    }

    #[test]
    fn a_cut_that_does_not_separate_is_not_proposed() {
        // Three cores in a triangle: A and B on top, C along the bottom,
        // each pair joined by a 20 pt corridor around an (unfilled) hole.
        // Every single cut leaves the other two corridors: nothing separates.
        let rects = [
            [1, 1, 121, 121],     // A
            [201, 1, 321, 121],   // B
            [1, 201, 321, 321],   // C
            [121, 51, 201, 71],   // A–B
            [41, 121, 61, 201],   // A–C
            [261, 121, 281, 201], // B–C
        ];
        let found = gaps_on(330, 330, &rects);
        assert!(found.is_empty(), "{found:?}");
        // Negative control: without the A–B corridor, A–C and B–C separate.
        let chain = gaps_on(
            330,
            330,
            &[rects[0], rects[1], rects[2], rects[4], rects[5]],
        );
        assert_eq!(chain.len(), 2, "{chain:?}");
    }

    /// Codex 2D review: thresholds are exact at their boundaries. At 100 dpi
    /// a 46.08 pt gap limit is a radius of exactly 32 px (f64 gave
    /// 31.999999999999996), and an 2.88 pt thin limit exactly 4 px.
    #[test]
    fn thresholds_are_exact_at_the_boundary() {
        let p = ConfidenceProfile {
            thin_max_cpt: 288,
            gap_max_cpt: 4608,
        };
        let t = Thresholds::new(&p, 100.0).unwrap();
        assert!(!t.beyond_gap(1024) && t.beyond_gap(1025));
        assert!(!t.big_core(1023) && t.big_core(1024));
        assert!(t.thin(15) && !t.thin(16));
        for dpi in [0.0, 100.5, f64::NAN, 10_001.0] {
            assert!(
                matches!(Thresholds::new(&p, dpi), Err(VisionError::InvalidDpi)),
                "{dpi}"
            );
        }
        // Two 120 px rooms joined through a 64 px opening: the pixels in the
        // middle of the opening are exactly 32 px from its jambs, so they are
        // not core, and the rooms have separate cores.
        let mut walls = frame(10, 10, 262, 138);
        walls.push([134, 10, 138, 42]);
        walls.push([134, 106, 138, 138]);
        let (image, mut grid) = draw(280, 150, &walls);
        grid.dpi = 100.0;
        let seg = segment(&image, params()).unwrap();
        let a = assess(&seg.labels, &seg.regions, &grid, &[], &p).unwrap();
        assert_eq!(a.proposals.len(), 1, "{:?}", a.proposals);
    }

    #[test]
    fn work_budget_is_enforced() {
        let (image, grid) = draw(230, 130, &two_rooms(true));
        let seg = segment(&image, params()).unwrap();
        let p = ConfidenceProfile::DEFAULT;
        let full = assess_within(&seg.labels, &seg.regions, &grid, &[], &p, u64::MAX).unwrap();
        assert_eq!(full.proposals.len(), 1);
        assert_eq!(
            assess_within(&seg.labels, &seg.regions, &grid, &[], &p, 1000),
            Err(VisionError::WorkBudget)
        );
        // Window expansion saturates at the largest coordinate.
        let w = Window::around([0, 0, u32::MAX, 1], u32::MAX, 1);
        assert_eq!((w.w, w.h), (u32::MAX as usize, 1));
    }

    /// Codex 2D review: totals over a deep valid chain take one sorted pass.
    #[test]
    fn cell_totals_are_linear_on_deep_chains() {
        use planpaint_domain::Region;
        let n = 50_000u32;
        let size = 2 * n + 4;
        let region = |id: u32, bbox: [u32; 4], parent: Option<u32>| Region {
            id,
            area: 1,
            bbox,
            touches_border: false,
            kept: true,
            parent,
            ink: false,
            stair: false,
        };
        let mut list = vec![Region {
            touches_border: true,
            ..region(1, [0, 0, size, size], None)
        }];
        for id in 2..=n {
            list.push(region(
                id,
                [id, id, size - id, size - id],
                (id > 2).then(|| id - 1),
            ));
        }
        let regions = Regions::new(size, size, list).unwrap();
        let start = std::time::Instant::now();
        let (desc, area) = cell_totals(&regions);
        assert!(start.elapsed().as_secs() < 2);
        assert_eq!(desc[2], n - 2);
        assert_eq!(area[2], u64::from(n - 1));
        assert_eq!((desc[n as usize], area[n as usize]), (0, 1));
    }
}
