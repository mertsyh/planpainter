//! Fragment merging (task V.1): door swings and stair treads must not split
//! rooms.
//!
//! Runs after small regions are dropped and before containment. Two regions
//! are *thinly adjacent* where a horizontal or vertical run of label-0 pixels
//! (ink or dropped specks) no longer than `separator` pixels has one of them
//! at each end; the number of such runs between a pair is their *contact*.
//! A run that crosses a `blocked` pixel (a barrier line) is no contact and
//! makes the pair *separated*: no merge, direct or through other regions,
//! ever puts a separated pair in one group.
//!
//! - **Door swing:** a region whose box is nearly square (sides within 4:5)
//!   and that is a quarter disc of radius r = the longer box side around one
//!   box corner: at most 2 % of its pixels lie outside the disc of radius
//!   r + 1 px (a ragged rim is tolerated), the pixel at 0.65 r along the
//!   diagonal is its own (the arc, not a chamfer), r ≥ max(8, 4 ×
//!   separator) px, and at most
//!   15 % of the disc (the whole r × r quarter, not clipped to the box) is
//!   missing. A rectangle fails (its far corner lies outside the disc). It
//!   is merged into its largest-contact neighbour when that neighbour is
//!   larger, off the border, and the contact is at least r (the arc runs
//!   along it) and at least twice the contact of any other neighbour at
//!   least as large as the swing (slivers beside the door leaf, kept at a
//!   small minimum area, do not compete).
//! - **Stair:** *strip cells* are kept, off-border regions filling ≥ 90 % of
//!   a box at least twice as long as wide and at most `tread_max` pixels
//!   wide (a tread on paper, not a room). Cells with the same orientation
//!   and box size (±2 px) whose contact is ≥ 80 % of the long side form a
//!   *run*; a run needs at least 3 cells. Runs whose cells touch (contact ≥
//!   half the short side, e.g. treads cut by the walking line) form one
//!   stair. A region outside every run whose contact with a run cell is
//!   ≥ 90 % of the cell's long side *ends* that run; a region that ends two
//!   runs which do not touch each other is a *landing* (or well) between
//!   flights. A stair is merged only with evidence: two runs of ≥ 4 cells,
//!   a run of ≥ 8 cells, or a landing joining runs of ≥ 4 cells from at
//!   least two flights (a row of equal cubicles is not a stair). A landing
//!   joins its stairs when its area is at most their combined area. A room at the end of a
//!   single flight, even one cut along by its walking line, is never
//!   attached.
//!
//! Each merged group keeps the id of its largest member (ties: lowest id);
//! the others keep their ids with area 0, an empty box and `kept == false`.
//! Deterministic: integer tests and fixed iteration orders only.

use planpaint_domain::Region;
use std::collections::{BTreeMap, BTreeSet};

/// Pixels the door-shape test may visit, as a multiple of the canvas; larger
/// candidates beyond it are left unmerged (in id order, so deterministically).
const DOOR_WORK_PER_CANVAS: u64 = 4;

/// Union-find over region ids whose unions respect separated pairs. Each
/// union checks every separated pair once (`O(pairs)`, and pairs are
/// distinct region pairs crossed by a barrier, so few).
struct Groups {
    parent: Vec<u32>,
    separated: Vec<Pair>,
}

impl Groups {
    fn new(n: usize, separated: BTreeSet<Pair>) -> Self {
        Self {
            parent: (0..=n as u32).collect(),
            separated: separated.into_iter().collect(),
        }
    }
    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            self.parent[x as usize] = self.parent[self.parent[x as usize] as usize];
            x = self.parent[x as usize];
        }
        x
    }
    /// Joins the groups of all `ids` unless that would put a separated pair
    /// together; all or nothing. Returns whether they were joined.
    fn union_all(&mut self, ids: &[u32]) -> bool {
        let roots: BTreeSet<u32> = ids.iter().map(|&x| self.find(x)).collect();
        if roots.len() < 2 {
            return true;
        }
        for k in 0..self.separated.len() {
            let (x, y) = self.separated[k];
            let (rx, ry) = (self.find(x), self.find(y));
            if rx != ry && roots.contains(&rx) && roots.contains(&ry) {
                return false;
            }
        }
        let lo = *roots.first().expect("two roots");
        for &r in &roots {
            self.parent[r as usize] = lo;
        }
        true
    }
    fn union(&mut self, a: u32, b: u32) -> bool {
        self.union_all(&[a, b])
    }
}

/// Plain union-find for grouping candidates (runs, stairs).
struct Uf(Vec<u32>);

impl Uf {
    fn new(n: usize) -> Self {
        Self((0..=n as u32).collect())
    }
    fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            self.0[x as usize] = self.0[self.0[x as usize] as usize];
            x = self.0[x as usize];
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b) as usize] = a.min(b);
        }
    }
}

/// A region pair, lower id first.
type Pair = (u32, u32);

/// Thin contacts between kept regions, `(lo, hi) -> runs`, and the pairs a
/// barrier separates.
fn contacts(
    labels: &[u32],
    w: usize,
    h: usize,
    separator: usize,
    blocked: Option<&[bool]>,
) -> (BTreeMap<Pair, u32>, BTreeSet<Pair>) {
    let mut out = BTreeMap::new();
    let mut separated = BTreeSet::new();
    let blocked_at = |i: usize| blocked.is_some_and(|b| b[i]);
    let mut scan = |len: usize, at: &dyn Fn(usize) -> usize| {
        // Last labelled pixel seen, and whether the gap since it is clean.
        let mut last: Option<(usize, u32)> = None;
        let mut clean = true;
        for k in 0..len {
            let i = at(k);
            let l = labels[i];
            if l == 0 {
                if blocked_at(i) {
                    clean = false;
                }
                continue;
            }
            if let Some((pk, pl)) = last
                && pl != l
            {
                let pair = (pl.min(l), pl.max(l));
                let gap = k - pk - 1;
                if !clean {
                    separated.insert(pair);
                } else if gap > 0 && gap <= separator {
                    *out.entry(pair).or_insert(0) += 1;
                }
            }
            last = Some((k, l));
            clean = true;
        }
    };
    for y in 0..h {
        scan(w, &|k| y * w + k);
    }
    for x in 0..w {
        scan(h, &|k| k * w + x);
    }
    (out, separated)
}

fn dims(r: &Region) -> (u32, u32) {
    (r.bbox[2] - r.bbox[0], r.bbox[3] - r.bbox[1])
}

/// Quarter-disc test (see the module docs), on pixel centres in doubled
/// integer coordinates.
fn is_quarter_disc(labels: &[u32], width: usize, r: &Region, min_rad: u32, work: &mut u64) -> bool {
    let (w, h) = dims(r);
    let rad = w.max(h);
    if rad < min_rad {
        return false;
    }
    let span = rad + 1;
    let cost = 4 * u64::from(span) * u64::from(span);
    if cost > *work || r.area == 0 {
        return false;
    }
    *work -= cost;
    let [x0, y0, ..] = r.bbox;
    // Doubled squared radii: the disc, and the disc one pixel wider that
    // tolerates a ragged rim when counting pixels outside.
    let r2 = 4 * i64::from(rad) * i64::from(rad);
    let rim2 = 4 * i64::from(span) * i64::from(span);
    let corners = [(false, false), (true, false), (false, true), (true, true)];
    corners.iter().any(|&(flip_x, flip_y)| {
        let (mut disc, mut inter, mut within) = (0u64, 0u64, 0u64);
        for j in 0..span {
            for i in 0..span {
                // Template pixel (i, j) away from the corner, into the box.
                let x = if flip_x {
                    i64::from(w) - 1 - i64::from(i)
                } else {
                    i64::from(i)
                };
                let y = if flip_y {
                    i64::from(h) - 1 - i64::from(j)
                } else {
                    i64::from(j)
                };
                let (dx, dy) = (2 * i64::from(i) + 1, 2 * i64::from(j) + 1);
                let d2 = dx * dx + dy * dy;
                let mine = (0..i64::from(w)).contains(&x)
                    && (0..i64::from(h)).contains(&y)
                    && labels[(i64::from(y0) + y) as usize * width + (i64::from(x0) + x) as usize]
                        == r.id;
                if d2 <= r2 {
                    disc += 1;
                    inter += u64::from(mine);
                }
                if d2 <= rim2 {
                    within += u64::from(mine);
                }
            }
        }
        // The arc itself: the pixel at 0.65 r along the diagonal is ours (a
        // chamfered corner, which cuts the diagonal near 0.5 r, fails).
        let d = u64::from(rad) * 65 / 100;
        let (dx, dy) = (d.min(u64::from(w) - 1), d.min(u64::from(h) - 1));
        let x = if flip_x { u64::from(w) - 1 - dx } else { dx };
        let y = if flip_y { u64::from(h) - 1 - dy } else { dy };
        let on_arc =
            labels[(u64::from(y0) + y) as usize * width + (u64::from(x0) + x) as usize] == r.id;
        let outside = r.area - within;
        on_arc && 50 * outside <= r.area && 100 * (disc - inter) <= 15 * disc
    })
}

/// Merges door swings and stair treads into whole regions; see the module
/// docs. `regions` must hold the stats of `labels`; both are updated.
pub(crate) fn merge_fragments(
    labels: &mut [u32],
    width: usize,
    height: usize,
    regions: &mut [Region],
    separator: u32,
    tread_max: u32,
    blocked: Option<&[bool]>,
) {
    if separator == 0 || regions.is_empty() {
        return;
    }
    let (contact, separated) = contacts(labels, width, height, separator as usize, blocked);
    let mut adj: BTreeMap<u32, BTreeMap<u32, u32>> = BTreeMap::new();
    for (&(a, b), &c) in &contact {
        adj.entry(a).or_default().insert(b, c);
        adj.entry(b).or_default().insert(a, c);
    }
    let reg = |id: u32| &regions[id as usize - 1];
    let live = |id: u32| {
        let r = reg(id);
        r.kept && r.area > 0 && !r.touches_border
    };
    let mut uf = Groups::new(regions.len(), separated);

    // Door swings: at least 8 px and 4 separators in radius.
    let min_rad = separator.saturating_mul(4).max(8);
    let mut work = DOOR_WORK_PER_CANVAS * (width as u64) * (height as u64);
    for (&id, nbrs) in &adj {
        if !live(id) {
            continue;
        }
        let r = reg(id);
        let (w, h) = dims(r);
        if 5 * u64::from(w) < 4 * u64::from(h) || 5 * u64::from(h) < 4 * u64::from(w) {
            continue;
        }
        // Largest contact first, then lowest id.
        let mut ranked: Vec<(u32, u32)> = nbrs.iter().map(|(&n, &c)| (c, n)).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let (c, n) = ranked[0];
        // Only neighbours at least as large as the swing compete for it (the
        // rooms it could open into); a sliver beside the door leaf does not.
        let second = ranked
            .iter()
            .skip(1)
            .find(|&&(_, m)| reg(m).area >= r.area)
            .map_or(0, |x| x.0);
        if !(live(n)
            && reg(n).area > r.area
            && c >= w.max(h)
            && u64::from(c) >= 2 * u64::from(second))
        {
            continue;
        }
        if is_quarter_disc(labels, width, r, min_rad, &mut work) {
            uf.union(id, n);
        }
    }

    // Stairs: strip cells, runs, stairs, end neighbours.
    let strip = |id: u32| {
        let r = reg(id);
        let (w, h) = dims(r);
        live(id)
            && 10 * r.area >= 9 * u64::from(w) * u64::from(h)
            && u64::from(w.max(h)) >= 2 * u64::from(w.min(h))
            && w.min(h) <= tread_max
    };
    let cells: Vec<u32> = adj.keys().copied().filter(|&id| strip(id)).collect();
    let cell_set: BTreeSet<u32> = cells.iter().copied().collect();
    let mut runs_uf = Uf::new(regions.len());
    for &a in &cells {
        let (aw, ah) = dims(reg(a));
        for (&b, &c) in &adj[&a] {
            if b <= a || !cell_set.contains(&b) {
                continue;
            }
            let (bw, bh) = dims(reg(b));
            if (aw > ah) == (bw > bh)
                && aw.abs_diff(bw) <= 2
                && ah.abs_diff(bh) <= 2
                && 5 * u64::from(c) >= 4 * u64::from(aw.max(ah))
            {
                runs_uf.union(a, b);
            }
        }
    }
    let mut runs: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &a in &cells {
        runs.entry(runs_uf.find(a)).or_default().push(a);
    }
    runs.retain(|_, v| v.len() >= 3);
    let run_of: BTreeMap<u32, u32> = runs
        .iter()
        .flat_map(|(&k, v)| v.iter().map(move |&c| (c, k)))
        .collect();
    // Stairs: runs whose cells touch.
    let mut stairs_uf = Uf::new(regions.len());
    let mut touching: BTreeSet<Pair> = BTreeSet::new();
    for (&a, &ra) in &run_of {
        let short = dims(reg(a)).0.min(dims(reg(a)).1);
        for (&b, &c) in &adj[&a] {
            if let Some(&rb) = run_of.get(&b)
                && rb != ra
                && 2 * u64::from(c) >= u64::from(short)
            {
                stairs_uf.union(ra, rb);
                touching.insert((ra.min(rb), ra.max(rb)));
            }
        }
    }
    // Per stair: area, runs of at least 4 cells, longest run.
    let mut stair_area: BTreeMap<u32, u64> = BTreeMap::new();
    let mut stair_runs: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (&k, v) in &runs {
        let s = stairs_uf.find(k);
        *stair_area.entry(s).or_insert(0) += v.iter().map(|&c| reg(c).area).sum::<u64>();
        let e = stair_runs.entry(s).or_insert((0, 0));
        e.0 += usize::from(v.len() >= 4);
        e.1 = e.1.max(v.len());
    }
    let evident = |s: &u32| {
        stair_runs
            .get(s)
            .is_some_and(|&(n, longest)| n >= 2 || longest >= 8)
    };
    // Regions ending runs: the runs they end, by run id.
    let mut ends: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (&a, &k) in &run_of {
        let long = dims(reg(a)).0.max(dims(reg(a)).1);
        for (&n, &c) in &adj[&a] {
            if !run_of.contains_key(&n) && live(n) && 10 * u64::from(c) >= 9 * u64::from(long) {
                ends.entry(n).or_default().insert(k);
            }
        }
    }
    // Landings and wells between flights: a region ending two runs that do
    // not touch each other (a single flight cut by its walking line does).
    // The flights it joins count together as evidence.
    let mut landings: Vec<(u32, BTreeSet<u32>)> = Vec::new();
    for (&n, ended) in &ends {
        let ended: Vec<u32> = ended.iter().copied().collect();
        let between = ended.iter().enumerate().any(|(i, &a)| {
            ended[i + 1..]
                .iter()
                .any(|&b| !touching.contains(&(a.min(b), a.max(b))))
        });
        if !between {
            continue;
        }
        let stairs: BTreeSet<u32> = ended.iter().map(|&k| stairs_uf.find(k)).collect();
        let flights: usize = stairs.iter().map(|s| stair_runs[s].0).sum();
        let total: u64 = stairs.iter().map(|s| stair_area[s]).sum();
        if (flights >= 2 || stairs.iter().any(evident)) && reg(n).area <= total {
            landings.push((n, stairs));
        }
    }
    let attached: BTreeSet<u32> = landings
        .iter()
        .flat_map(|(_, s)| s.iter().copied())
        .collect();
    // Treads of accepted stairs, flagged as stairs after grouping (task Q2).
    let mut stair_cells: Vec<u32> = Vec::new();
    for (&k, v) in &runs {
        let s = stairs_uf.find(k);
        if !(evident(&s) || attached.contains(&s)) {
            continue;
        }
        for &c in v {
            uf.union(c, k);
        }
        uf.union(k, s);
        stair_cells.extend(v);
    }
    for (n, stairs) in &landings {
        // All or nothing: a landing that cannot join one of its stairs (a
        // barrier) joins none.
        let mut ids = vec![*n];
        ids.extend(stairs);
        uf.union_all(&ids);
    }

    // Groups: keep the largest member's id.
    let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for id in 1..=regions.len() as u32 {
        if reg(id).kept && reg(id).area > 0 {
            groups.entry(uf.find(id)).or_default().push(id);
        }
    }
    let mut map: Vec<u32> = (0..=regions.len() as u32).collect();
    let mut any = false;
    for members in groups.values().filter(|m| m.len() > 1) {
        any = true;
        let keep = *members
            .iter()
            .max_by(|&&a, &&b| reg(a).area.cmp(&reg(b).area).then(b.cmp(&a)))
            .expect("non-empty group");
        for &m in members {
            map[m as usize] = keep;
        }
    }
    for &c in &stair_cells {
        regions[map[c as usize] as usize - 1].stair = true;
    }
    if !any {
        return;
    }
    for l in labels.iter_mut() {
        *l = map[*l as usize];
    }
    for id in 1..=regions.len() as u32 {
        let keep = map[id as usize];
        if keep == id {
            continue;
        }
        let gone = regions[id as usize - 1].clone();
        let k = &mut regions[keep as usize - 1];
        k.area += gone.area;
        k.bbox = [
            k.bbox[0].min(gone.bbox[0]),
            k.bbox[1].min(gone.bbox[1]),
            k.bbox[2].max(gone.bbox[2]),
            k.bbox[3].max(gone.bbox[3]),
        ];
        k.touches_border |= gone.touches_border;
        let g = &mut regions[id as usize - 1];
        g.area = 0;
        g.bbox = [0; 4];
        g.kept = false;
        g.touches_border = false;
    }
}

#[cfg(test)]
mod tests {
    use crate::{Gray8, Params, segment, segment_masked};

    const W: usize = 200;
    const H: usize = 120;

    fn params(separator: u32) -> Params {
        Params {
            ink_threshold: 128,
            close_radius: 0,
            min_area: 20,
            separator,
            tread_max: 20,
            ink_min: 0,
            ink_min_area: 20,
        }
    }

    fn walls() -> Vec<bool> {
        let mut ink = vec![false; W * H];
        for y in 10..110 {
            for x in 10..190 {
                if !(14..186).contains(&x) || !(14..106).contains(&y) {
                    ink[y * W + x] = true;
                }
            }
        }
        ink
    }

    fn hline(ink: &mut [bool], y: usize, x0: usize, x1: usize) {
        (x0..=x1).for_each(|x| ink[y * W + x] = true);
    }

    fn vline(ink: &mut [bool], x: usize, y0: usize, y1: usize) {
        (y0..=y1).for_each(|y| ink[y * W + x] = true);
    }

    /// A room with 4 px walls (10..190 × 10..110), a door swing in its
    /// top-left corner (1 px arc of radius 30), and a U-shaped stair in
    /// 1 px lines: two flights of five 7 px treads (x 100..140; y 31..44 and
    /// 51..64) with a narrow well between them (y 46..49), joined by a
    /// landing (x 141..150). Returns the ink mask and the arc pixels.
    fn plan() -> (Vec<bool>, Vec<bool>) {
        let mut ink = walls();
        let mut arc = vec![false; W * H];
        for y in 14..50 {
            for x in 14..50 {
                let (dx, dy) = (x as i64 - 14, y as i64 - 14);
                let d2 = dx * dx + dy * dy;
                if (29 * 29..=31 * 31).contains(&d2) {
                    ink[y * W + x] = true;
                    arc[y * W + x] = true;
                }
            }
        }
        hline(&mut ink, 30, 100, 151);
        hline(&mut ink, 65, 100, 151);
        hline(&mut ink, 45, 100, 140);
        hline(&mut ink, 50, 100, 140);
        vline(&mut ink, 100, 30, 65);
        vline(&mut ink, 151, 30, 65);
        for x in [108, 116, 124, 132, 140] {
            vline(&mut ink, x, 30, 45);
            vline(&mut ink, x, 50, 65);
        }
        (ink, arc)
    }

    fn image(ink: &[bool]) -> Gray8 {
        Gray8::new(
            W as u32,
            H as u32,
            ink.iter().map(|&i| if i { 0 } else { 255 }).collect(),
        )
        .unwrap()
    }

    #[test]
    fn door_swing_and_stair_become_whole_regions() {
        let (ink, _) = plan();
        let seg = segment(&image(&ink), params(3)).unwrap();
        let room = seg.label(80, 90);
        let door = seg.label(20, 20);
        let stair = seg.label(104, 38);
        assert_ne!(room, 0);
        assert_eq!(door, room, "the door swing is floor of the room");
        for (x, y) in [
            (112, 38),
            (136, 38),
            (104, 58),
            (136, 58),
            (145, 47),
            (120, 47),
        ] {
            assert_eq!(seg.label(x, y), stair, "tread or landing at ({x}, {y})");
        }
        assert_ne!(
            stair, room,
            "a room larger than the stair is never swallowed"
        );
        assert_eq!(seg.region(stair).bbox, [101, 31, 151, 65]);
        assert!(seg.region(stair).stair, "flagged as a stair (task Q2)");
        assert!(!seg.region(room).stair, "the room is not");
        assert_eq!(
            seg.regions.as_slice().iter().filter(|r| r.stair).count(),
            1,
            "only the merged stair is flagged"
        );
        // Merged-away regions keep their ids with no pixels.
        assert!(
            seg.regions
                .as_slice()
                .iter()
                .any(|r| r.area == 0 && !r.kept)
        );
        // Separator 0 keeps the old behaviour.
        let old = segment(&image(&ink), params(0)).unwrap();
        assert_ne!(old.label(20, 20), old.label(80, 90));
        assert_ne!(old.label(104, 38), old.label(145, 47));
    }

    #[test]
    fn a_door_leaf_sliver_does_not_block_the_swing() {
        // The door leaf drawn as a line 3 px from the wall leaves a sliver
        // (3 × 30 px) beside the swing; it is smaller than the swing, so it
        // does not compete for it (task Q5.1).
        let (mut ink, _) = plan();
        vline(&mut ink, 17, 14, 44);
        let seg = segment(&image(&ink), params(3)).unwrap();
        let sliver = seg.label(15, 30);
        assert_ne!(sliver, 0, "the sliver is a region at min area 20");
        assert_ne!(sliver, seg.label(80, 90));
        assert_eq!(
            seg.label(25, 25),
            seg.label(80, 90),
            "the swing joins the room"
        );
    }

    #[test]
    fn barrier_lines_are_never_merged_across() {
        let (ink, arc) = plan();
        let seg = segment_masked(&image(&ink), params(3), Some(&arc)).unwrap();
        assert_ne!(seg.label(20, 20), seg.label(80, 90));
        // A barrier on one tread line keeps those two treads apart, also
        // through the rest of the stair (Codex V.1 review).
        let mut blocked = vec![false; W * H];
        (31..=44).for_each(|y| blocked[y * W + 116] = true);
        let seg = segment_masked(&image(&ink), params(3), Some(&blocked)).unwrap();
        assert_ne!(seg.label(112, 38), seg.label(120, 38));
        // Nor through the landing: it joins no flight when it cannot join both.
        let mut blocked = vec![false; W * H];
        (31..=44).for_each(|y| blocked[y * W + 140] = true);
        let seg = segment_masked(&image(&ink), params(3), Some(&blocked)).unwrap();
        let landing = seg.label(145, 47);
        assert_ne!(landing, seg.label(104, 38));
        assert_ne!(landing, seg.label(104, 58));
    }

    #[test]
    fn a_rectangular_room_is_not_a_door_swing() {
        // A 50 × 40 room behind a single thin line from a larger room
        // (Codex V.1 review: the clipped disc test accepted rectangles).
        let mut ink = walls();
        vline(&mut ink, 64, 14, 105);
        hline(&mut ink, 54, 14, 64);
        let seg = segment(&image(&ink), params(3)).unwrap();
        assert_ne!(seg.label(30, 30), seg.label(120, 60));
    }

    #[test]
    fn a_chamfered_room_is_not_a_door_swing() {
        // 40 × 40 with the corner x + y >= 50 cut off (Codex V.1 fix check):
        // the diagonal point at 0.65 r lies outside it.
        let mut ink = walls();
        for y in 0..42 {
            for x in 0..42 {
                if (50..=51).contains(&(x + y)) || (x == 40 && y <= 11) || (y == 40 && x <= 11) {
                    ink[(14 + y) * W + 14 + x] = true;
                }
            }
        }
        let seg = segment(&image(&ink), params(3)).unwrap();
        assert_ne!(seg.label(20, 20), 0);
        assert_ne!(seg.label(20, 20), seg.label(120, 60));
    }

    #[test]
    fn a_single_flight_cut_by_its_walking_line_attaches_no_rooms() {
        // Five treads (x 80..120) cut along by a walking line at y = 60, with
        // a small room at each end (Codex V.1 fix check).
        let mut ink = walls();
        vline(&mut ink, 50, 14, 105);
        vline(&mut ink, 150, 14, 105);
        hline(&mut ink, 40, 50, 150);
        hline(&mut ink, 80, 50, 150);
        hline(&mut ink, 60, 80, 120);
        for x in [80, 88, 96, 104, 112, 120] {
            vline(&mut ink, x, 40, 80);
        }
        let seg = segment(&image(&ink), params(3)).unwrap();
        let (stair, left, right) = (seg.label(84, 50), seg.label(65, 60), seg.label(135, 60));
        assert_eq!(seg.label(116, 70), stair, "the flight is one stair");
        assert_ne!(left, stair);
        assert_ne!(right, stair);
        assert_ne!(left, right);
    }

    #[test]
    fn equal_rooms_and_single_flights_stay_apart() {
        // Three equal 40 px wide rooms behind thin partitions: wider than a
        // tread (Codex V.1 review).
        let mut ink = walls();
        for x in [54, 94, 134] {
            vline(&mut ink, x, 14, 105);
        }
        let seg = segment(&image(&ink), params(3)).unwrap();
        assert_ne!(seg.label(70, 50), seg.label(110, 50));
        // One flight of 4 treads between two rooms: neither room joins it,
        // and the flight alone is too little evidence to merge.
        let mut ink = walls();
        for x in [80, 88, 96, 104, 112] {
            vline(&mut ink, x, 14, 105);
        }
        let seg = segment(&image(&ink), params(3)).unwrap();
        let (left, right) = (seg.label(40, 50), seg.label(150, 50));
        assert_ne!(left, right);
        assert_ne!(seg.label(84, 50), left);
        assert_ne!(seg.label(84, 50), right);
    }

    #[test]
    fn merging_is_deterministic() {
        let (ink, _) = plan();
        let a = segment(&image(&ink), params(3)).unwrap();
        let b = segment(&image(&ink), params(3)).unwrap();
        assert_eq!(a, b);
    }
}
