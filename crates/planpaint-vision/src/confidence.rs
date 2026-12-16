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

pub const CONFIDENCE_VERSION: &str = "planpaint-vision/confidence/1";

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
}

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
    /// Number of descendant regions.
    pub descendants: u32,
    /// Words whose box centre lies in this region's filled area and in no
    /// smaller region's, in text-layer order.
    pub words: Vec<String>,
    /// Verified gap proposals inside this region.
    pub proposals: u32,
    pub state: RegionState,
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

/// Measures every kept region and proposes barriers across narrow necks.
pub fn assess(
    labels: &LabelMap,
    regions: &Regions,
    grid: &RasterGrid,
    words: &[Word],
    profile: &ConfidenceProfile,
) -> Result<Assessment, VisionError> {
    if (labels.width(), labels.height()) != (grid.width, grid.height)
        || (regions.width(), regions.height()) != (grid.width, grid.height)
    {
        return Err(VisionError::GridMismatch);
    }
    let scale = grid.scale();
    let thin_px = f64::from(profile.thin_max_cpt) / 100.0 * scale;
    let gap_r_px = f64::from(profile.gap_max_cpt) / 200.0 * scale;
    let to_raster = grid.page_to_raster();
    let centres: Vec<Option<(u32, u32)>> = words
        .iter()
        .map(|w| {
            let c = to_raster.apply(Point::new(
                (w.bbox[0] + w.bbox[2]) / 2.0,
                (w.bbox[1] + w.bbox[3]) / 2.0,
            ));
            (c.x >= 0.0
                && c.y >= 0.0
                && c.x < f64::from(grid.width)
                && c.y < f64::from(grid.height))
            .then_some((c.x as u32, c.y as u32))
        })
        .collect();
    // Descendant counts and pixel areas including descendants.
    let n = regions.len();
    let mut descendants = vec![0u32; n + 1];
    let mut cell_area = vec![0u64; n + 1];
    for r in regions.as_slice() {
        cell_area[r.id as usize] += r.area;
        let mut p = r.parent;
        while let Some(id) = p {
            descendants[id as usize] += 1;
            cell_area[id as usize] += r.area;
            p = regions.get(id).and_then(|q| q.parent);
        }
    }

    // Innermost region (smallest bbox area) whose filled area holds each word.
    let mut word_owner: Vec<Option<(u64, u32)>> = vec![None; words.len()];
    let mut features = Vec::new();
    let mut proposals = Vec::new();
    for r in regions.as_slice() {
        if !r.kept || r.area == 0 {
            continue;
        }
        let win = Window::around(r.bbox, grid.width, grid.height);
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
        let max_d2 = inside
            .iter()
            .zip(&d2)
            .filter(|(i, _)| **i)
            .map(|(_, &d)| d)
            .max()
            .unwrap_or(0);
        let inscribed_px = (max_d2 as f64).sqrt();

        if !r.touches_border {
            let box_area = u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1]);
            for (k, c) in centres.iter().enumerate() {
                if let Some((x, y)) = *c
                    && win.contains(x, y)
                    && inside[win.index(x, y)]
                    && word_owner[k].is_none_or(|(a, _)| box_area < a)
                {
                    word_owner[k] = Some((box_area, r.id));
                }
            }
        }

        let found = if inscribed_px > gap_r_px {
            gaps(
                r.id,
                r.touches_border,
                &win,
                &inside,
                &d2,
                gap_r_px,
                grid,
                scale,
            )
        } else {
            Vec::new()
        };
        if !r.touches_border {
            let box_area = u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1]);
            let state = if inscribed_px < thin_px {
                RegionState::Fragment
            } else if !found.is_empty() {
                RegionState::Merged
            } else {
                RegionState::Candidate
            };
            features.push(RegionFeatures {
                region: r.id,
                area_pt2: cell_area[r.id as usize] as f64 / (scale * scale),
                bbox_fill: cell_area[r.id as usize] as f64 / box_area as f64,
                inscribed_pt: inscribed_px / scale,
                descendants: descendants[r.id as usize],
                words: Vec::new(),
                proposals: found.len() as u32,
                state,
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
        let x1 = (b[2] + 1).min(width);
        let y1 = (b[3] + 1).min(height);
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

/// 4-connected components of `set`, numbered from 1 in raster order.
fn components(win: &Window, set: &[bool]) -> (Vec<u32>, Vec<u64>) {
    let mut comp = vec![0u32; set.len()];
    let mut sizes = vec![0u64];
    let mut queue = VecDeque::new();
    for start in 0..set.len() {
        if !set[start] || comp[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        sizes.push(0);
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
    (comp, sizes)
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
    region: u32,
    open: bool,
    win: &Window,
    inside: &[bool],
    d2: &[u64],
    r: f64,
    grid: &RasterGrid,
    scale: f64,
) -> Vec<GapProposal> {
    let r2 = r * r;
    let core: Vec<bool> = inside
        .iter()
        .zip(d2)
        .map(|(&i, &d)| i && d as f64 > r2)
        .collect();
    let (comp, sizes) = components(win, &core);
    let big: Vec<u32> = (1..sizes.len() as u32)
        .filter(|&c| sizes[c as usize] as f64 >= r2)
        .collect();
    if big.len() < 2 {
        return Vec::new();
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
    let first_core = |p: u32| -> usize {
        (0..inside.len())
            .find(|&i| part_of[comp[i] as usize] == p)
            .expect("big core has pixels")
    };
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
        let from = to_page.apply(Point::<Raster>::new(from.0, from.1));
        let to = to_page.apply(Point::<Raster>::new(to.0, to.1));
        let Ok(barrier) = Barrier::new(from, to, BarrierSource::Agent) else {
            continue;
        };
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
    out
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
        let (_, a) = run(&image, &grid, &[]);
        assert_eq!(rooms(&a).len(), 1);
        assert!(a.proposals.is_empty(), "{:?}", a.proposals);
        assert_eq!(rooms(&a)[0].state, RegionState::Candidate);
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
        gaps(1, false, &win, &inside, &d2, 24.0, &grid, 1.0)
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
}
