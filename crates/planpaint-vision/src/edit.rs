//! Merge and split of cells into derived regions (task 2.6, ADR 0003).
//!
//! Both operations read one analysis (label map + regions) and return new
//! [`DerivedRegion`]s as bounding-box crop masks; the analysis itself is
//! never changed. A cell is a region together with its descendants
//! (furniture and symbols inside it), matching [`Segmentation::room_labels`].
//!
//! Ink pixels (label 0) between merged cells are not added: what is painted
//! under ink is decided by the export's effective paint area (ADR 0002).
//!
//! [`Segmentation::room_labels`]: crate::Segmentation::room_labels

use crate::barrier_cells;
use planpaint_domain::{Barrier, Derivation, RasterGrid, Regions};
use planpaint_raster::{CropMask, Exterior, LabelMap, Mask};
use std::collections::{BTreeSet, VecDeque};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct DerivedRegion {
    pub derivation: Derivation,
    pub mask: CropMask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    UnknownCell(u32),
    /// The cell was dropped for being too small; it has no pixels.
    DroppedCell(u32),
    /// The cell touches the canvas border (outside the building).
    BorderCell(u32),
    DuplicateCell(u32),
    /// `inner` is a descendant of `outer`, so it is already part of it.
    NestedCells {
        outer: u32,
        inner: u32,
    },
    TooFewCells,
    /// The label map and the region list belong to different canvases.
    SizeMismatch,
    /// The barrier does not cut the cell into two or more parts.
    NotSplit,
    Raster(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCell(id) => write!(f, "cell {id} does not exist"),
            Self::DroppedCell(id) => write!(f, "cell {id} was dropped (too small)"),
            Self::BorderCell(id) => write!(f, "cell {id} touches the page border"),
            Self::DuplicateCell(id) => write!(f, "cell {id} is listed twice"),
            Self::NestedCells { outer, inner } => {
                write!(f, "cell {inner} is inside cell {outer} already")
            }
            Self::TooFewCells => f.write_str("a merge needs at least two cells"),
            Self::SizeMismatch => f.write_str("label map and regions differ in size"),
            Self::NotSplit => f.write_str("the line does not cut the cell into parts"),
            Self::Raster(m) => write!(f, "mask: {m}"),
        }
    }
}

impl std::error::Error for EditError {}

fn raster_err(e: planpaint_raster::RasterError) -> EditError {
    EditError::Raster(format!("{e:?}"))
}

/// Checks that `id` is an editable cell: exists, kept, off the border.
fn check_cell(regions: &Regions, id: u32) -> Result<(), EditError> {
    let r = regions.get(id).ok_or(EditError::UnknownCell(id))?;
    if !r.kept {
        return Err(EditError::DroppedCell(id));
    }
    if r.touches_border {
        return Err(EditError::BorderCell(id));
    }
    Ok(())
}

/// `member[l]` for every label `l` (index 0 = no label): whether `l` is one
/// of `selected` or a descendant of one; and `nested[l]`: whether `l` has a
/// proper ancestor in `selected`. One pass, parents before children (a
/// parent's box is strictly larger, so ordering by box area descending puts
/// ancestors first). O(n log n) regardless of depth (Codex 2C review).
fn membership(regions: &Regions, selected: &BTreeSet<u32>) -> (Vec<bool>, Vec<bool>) {
    let n = regions.len();
    let mut order: Vec<u32> = (1..=n as u32).collect();
    let box_area = |id: u32| {
        let b = regions.get(id).expect("dense ids").bbox;
        u64::from(b[2] - b[0]) * u64::from(b[3] - b[1])
    };
    order.sort_by_key(|&id| (std::cmp::Reverse(box_area(id)), id));
    let mut member = vec![false; n + 1];
    let mut nested = vec![false; n + 1];
    for id in order {
        let parent = regions.get(id).expect("dense ids").parent;
        let inherited = parent.is_some_and(|p| member[p as usize]);
        nested[id as usize] = inherited;
        member[id as usize] = inherited || selected.contains(&id);
    }
    (member, nested)
}

fn label_at(labels: &LabelMap, x: u32, y: u32) -> usize {
    labels.get(x, y).unwrap_or(0) as usize
}

/// Builds one crop mask per part from a per-pixel part index over `bbox`
/// (0 = none), in a single pass plus one pass per part's own box.
fn crops(
    bbox: [u32; 4],
    parts: u32,
    part_at: impl Fn(u32, u32) -> u32,
) -> Result<Vec<CropMask>, EditError> {
    let [x0, y0, x1, y1] = bbox;
    let mut boxes = vec![[u32::MAX, u32::MAX, 0u32, 0u32]; parts as usize];
    for y in y0..y1 {
        for x in x0..x1 {
            let k = part_at(x, y);
            if k != 0 {
                let b = &mut boxes[k as usize - 1];
                b[0] = b[0].min(x);
                b[1] = b[1].min(y);
                b[2] = b[2].max(x + 1);
                b[3] = b[3].max(y + 1);
            }
        }
    }
    boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if b[0] == u32::MAX {
                return Err(EditError::Raster("empty part".into()));
            }
            let k = i as u32 + 1;
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            let mut data = Vec::with_capacity(w as usize * h as usize);
            for y in b[1]..b[3] {
                for x in b[0]..b[2] {
                    data.push(u8::from(part_at(x, y) == k));
                }
            }
            let mask = Mask::new(w, h, data).map_err(raster_err)?;
            CropMask::new(b[0], b[1], mask).map_err(raster_err)
        })
        .collect()
}

fn check_sizes(labels: &LabelMap, regions: &Regions) -> Result<(), EditError> {
    if (labels.width(), labels.height()) != (regions.width(), regions.height()) {
        return Err(EditError::SizeMismatch);
    }
    Ok(())
}

/// Union of two or more cells, each with its descendants.
pub fn merge_cells(
    labels: &LabelMap,
    regions: &Regions,
    cells: &[u32],
) -> Result<DerivedRegion, EditError> {
    check_sizes(labels, regions)?;
    let mut set = BTreeSet::new();
    for &id in cells {
        check_cell(regions, id)?;
        if !set.insert(id) {
            return Err(EditError::DuplicateCell(id));
        }
    }
    if set.len() < 2 {
        return Err(EditError::TooFewCells);
    }
    let (member, nested) = membership(regions, &set);
    for &inner in &set {
        if nested[inner as usize] {
            let mut outer = regions.get(inner).and_then(|r| r.parent);
            while let Some(o) = outer {
                if set.contains(&o) {
                    return Err(EditError::NestedCells { outer: o, inner });
                }
                outer = regions.get(o).and_then(|r| r.parent);
            }
        }
    }
    let mut bbox = [u32::MAX, u32::MAX, 0, 0];
    for &id in &set {
        let b = regions.get(id).expect("checked").bbox;
        bbox = [
            bbox[0].min(b[0]),
            bbox[1].min(b[1]),
            bbox[2].max(b[2]),
            bbox[3].max(b[3]),
        ];
    }
    let mask = crops(bbox, 1, |x, y| u32::from(member[label_at(labels, x, y)]))?
        .pop()
        .expect("one part");
    Ok(DerivedRegion {
        derivation: Derivation::Merge {
            cells: set.into_iter().collect(),
        },
        mask,
    })
}

/// Cuts a cell (with its descendants) along a barrier.
///
/// Connectivity is taken over the cell's **filled area**: its pixels plus
/// everything its outer boundary encloses ([`Exterior`]), including the ink
/// around furniture. So a child separated from its room by an ink outline
/// stays connected to it, and only a cut that really divides the room
/// produces parts (Codex 2C review). The barrier's pixels
/// ([`barrier_cells`], the same pixels a barrier draws) are removed from the
/// filled area, the rest is split into 4-connected components, and the
/// components containing cell pixels become the parts, numbered in raster
/// order of their first cell pixel. Removed pixels are given back to the
/// part that reaches them first (BFS, raster-order seeds); any that no part
/// reaches go to part 1. The parts partition the cell exactly. Fails with
/// `NotSplit` unless at least two parts result.
pub fn split_cell(
    labels: &LabelMap,
    regions: &Regions,
    grid: &RasterGrid,
    cell: u32,
    barrier: &Barrier,
) -> Result<Vec<DerivedRegion>, EditError> {
    check_sizes(labels, regions)?;
    if (grid.width, grid.height) != (labels.width(), labels.height()) {
        return Err(EditError::SizeMismatch);
    }
    check_cell(regions, cell)?;
    let bbox = regions.get(cell).expect("checked").bbox;
    let [x0, y0, x1, y1] = bbox;
    let (bw, bh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let local = |x: u32, y: u32| (y - y0) as usize * bw + (x - x0) as usize;
    let (member, _) = membership(regions, &BTreeSet::from([cell]));
    let exterior = Exterior::of(labels, cell, bbox);

    const OUT: u8 = 0; // not in the filled area
    const FILL: u8 = 1; // filled, not cut
    const CUT: u8 = 2; // filled and on the barrier
    let mut state = vec![OUT; bw * bh];
    for y in y0..y1 {
        for x in x0..x1 {
            if exterior.encloses(x, y) {
                state[local(x, y)] = FILL;
            }
        }
    }
    for (x, y) in barrier_cells(grid, barrier) {
        if (x0..x1).contains(&x) && (y0..y1).contains(&y) && state[local(x, y)] == FILL {
            state[local(x, y)] = CUT;
        }
    }
    let is_cell = |i: usize| member[label_at(labels, x0 + (i % bw) as u32, y0 + (i / bw) as u32)];

    // Components of FILL pixels, in raster order of discovery.
    let mut comp = vec![0u32; bw * bh];
    let mut count = 0u32;
    let mut queue = VecDeque::new();
    let neighbours = |i: usize| {
        let (x, y) = (i % bw, i / bw);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < bw).then(|| i + 1),
            (y > 0).then(|| i - bw),
            (y + 1 < bh).then(|| i + bw),
        ]
    };
    for start in 0..bw * bh {
        if state[start] != FILL || comp[start] != 0 {
            continue;
        }
        count += 1;
        comp[start] = count;
        queue.push_back(start);
        while let Some(i) = queue.pop_front() {
            for j in neighbours(i).into_iter().flatten() {
                if state[j] == FILL && comp[j] == 0 {
                    comp[j] = count;
                    queue.push_back(j);
                }
            }
        }
    }
    // Parts: components holding cell pixels, numbered by first cell pixel.
    let mut part_of = vec![0u32; count as usize + 1];
    let mut parts = 0u32;
    for (i, &c) in comp.iter().enumerate() {
        let c = c as usize;
        if c != 0 && part_of[c] == 0 && is_cell(i) {
            parts += 1;
            part_of[c] = parts;
        }
    }
    if parts < 2 {
        return Err(EditError::NotSplit);
    }
    let mut part: Vec<u32> = comp.iter().map(|&c| part_of[c as usize]).collect();

    // Give cut pixels back: multi-source BFS from all parts, raster order.
    for (i, &k) in part.iter().enumerate() {
        if k != 0 {
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for j in neighbours(i).into_iter().flatten() {
            if state[j] == CUT && part[j] == 0 {
                part[j] = part[i];
                queue.push_back(j);
            }
        }
    }
    for i in 0..bw * bh {
        if state[i] == CUT && part[i] == 0 {
            part[i] = 1;
        }
    }

    let masks = crops(bbox, parts, |x, y| {
        let i = local(x, y);
        if is_cell(i) { part[i] } else { 0 }
    })?;
    Ok(masks
        .into_iter()
        .enumerate()
        .map(|(k, mask)| DerivedRegion {
            derivation: Derivation::Split {
                cell,
                barrier: *barrier,
                part: k as u32 + 1,
                parts,
            },
            mask,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use planpaint_domain::{BarrierSource, Point, Region};

    const W: u32 = 30;
    const H: u32 = 20;

    fn region(id: u32, area: u64, bbox: [u32; 4], parent: Option<u32>) -> Region {
        Region {
            id,
            area,
            bbox,
            touches_border: false,
            kept: true,
            parent,
            ink: false,
            stair: false,
        }
    }

    /// Region 1: outside (border). Region 2: room [2,2)-[14,12) with child 3
    /// at [5,5)-[7,7). Region 4: room [16,2)-[28,12). Region 5: dropped.
    fn sample() -> (LabelMap, Regions) {
        let mut data = vec![1u32; (W * H) as usize];
        let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, l: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    data[(y * W + x) as usize] = l;
                }
            }
        };
        fill(1, 1, 29, 13, 0); // ink frame region
        fill(2, 2, 14, 12, 2);
        fill(5, 5, 7, 7, 3);
        fill(16, 2, 28, 12, 4);
        let mut outside = region(1, 0, [0, 0, W, H], None);
        outside.touches_border = true;
        let area1 = data.iter().filter(|&&l| l == 1).count() as u64;
        outside.area = area1;
        let mut dropped = region(5, 2, [20, 15, 22, 16], None);
        dropped.kept = false;
        let regions = Regions::new(
            W,
            H,
            vec![
                outside,
                region(2, 116, [2, 2, 14, 12], None),
                region(3, 4, [5, 5, 7, 7], Some(2)),
                region(4, 120, [16, 2, 28, 12], None),
                dropped,
            ],
        )
        .unwrap();
        (LabelMap::new(W, H, data).unwrap(), regions)
    }

    fn grid() -> RasterGrid {
        RasterGrid {
            dpi: 72.0,
            width: W,
            height: H,
        }
    }

    fn cut(x0: f64, y0: f64, x1: f64, y1: f64) -> Barrier {
        Barrier::new(Point::new(x0, y0), Point::new(x1, y1), BarrierSource::User).unwrap()
    }

    fn pixels(m: &CropMask) -> BTreeSet<(u32, u32)> {
        let [x0, y0, x1, y1] = m.bbox();
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .filter(|&(x, y)| m.contains(x, y))
            .collect()
    }

    fn cell_pixels(labels: &LabelMap, ids: &[u32]) -> BTreeSet<(u32, u32)> {
        (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .filter(|&(x, y)| ids.contains(&labels.get(x, y).unwrap()))
            .collect()
    }

    #[test]
    fn merge_unions_cells_with_children() {
        let (labels, regions) = sample();
        let d = merge_cells(&labels, &regions, &[4, 2]).unwrap();
        assert_eq!(d.derivation, Derivation::Merge { cells: vec![2, 4] });
        assert_eq!(pixels(&d.mask), cell_pixels(&labels, &[2, 3, 4]));
        assert_eq!(d.mask.area(), 116 + 4 + 120);
        assert_eq!(d.mask.bbox(), [2, 2, 28, 12]);
    }

    #[test]
    fn merge_rejects_invalid_selections() {
        let (labels, regions) = sample();
        let m = |c: &[u32]| merge_cells(&labels, &regions, c).unwrap_err();
        assert_eq!(m(&[2]), EditError::TooFewCells);
        assert_eq!(m(&[]), EditError::TooFewCells);
        assert_eq!(m(&[2, 2]), EditError::DuplicateCell(2));
        assert_eq!(m(&[2, 9]), EditError::UnknownCell(9));
        assert_eq!(m(&[2, 0]), EditError::UnknownCell(0));
        assert_eq!(m(&[2, 1]), EditError::BorderCell(1));
        assert_eq!(m(&[2, 5]), EditError::DroppedCell(5));
        assert_eq!(m(&[2, 3]), EditError::NestedCells { outer: 2, inner: 3 });
        let small = LabelMap::new(W, H - 1, vec![0; (W * (H - 1)) as usize]).unwrap();
        assert_eq!(
            merge_cells(&small, &regions, &[2, 4]).unwrap_err(),
            EditError::SizeMismatch
        );
    }

    #[test]
    fn split_partitions_the_cell_exactly() {
        let (labels, regions) = sample();
        let whole = cell_pixels(&labels, &[2, 3]);
        for b in [
            cut(10.5, 0.0, 10.5, 14.0), // vertical, wall to wall
            cut(0.0, 13.0, 15.0, 0.0),  // diagonal
            cut(1.0, 6.5, 15.0, 6.5),   // horizontal through the child
        ] {
            let parts = split_cell(&labels, &regions, &grid(), 2, &b).unwrap();
            assert!(parts.len() >= 2, "{b:?}");
            let mut union = BTreeSet::new();
            let mut total = 0;
            for (k, p) in parts.iter().enumerate() {
                let px = pixels(&p.mask);
                total += px.len();
                union.extend(px);
                assert_eq!(
                    p.derivation,
                    Derivation::Split {
                        cell: 2,
                        barrier: b,
                        part: k as u32 + 1,
                        parts: parts.len() as u32
                    }
                );
            }
            assert_eq!(union, whole, "{b:?}: parts cover the cell");
            assert_eq!(total, whole.len(), "{b:?}: parts do not overlap");
        }
        // Vertical cut at x = 10: part 1 left, part 2 right; the cut column
        // goes to the part that reaches it first (the left one, raster order).
        let parts = split_cell(&labels, &regions, &grid(), 2, &cut(10.5, 0.0, 10.5, 14.0)).unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].mask.contains(2, 2) && parts[1].mask.contains(13, 11));
        assert_eq!(parts[0].mask.area() + parts[1].mask.area(), 120);
    }

    #[test]
    fn split_rejects_cuts_that_do_not_divide() {
        let (labels, regions) = sample();
        let s = |b: Barrier| split_cell(&labels, &regions, &grid(), 2, &b);
        // Misses the cell entirely, and stops short of the far wall.
        assert_eq!(
            s(cut(20.0, 0.0, 20.0, 14.0)).unwrap_err(),
            EditError::NotSplit
        );
        assert_eq!(
            s(cut(10.5, 0.0, 10.5, 8.0)).unwrap_err(),
            EditError::NotSplit
        );
        assert_eq!(
            split_cell(&labels, &regions, &grid(), 1, &cut(0.0, 0.0, 1.0, 1.0)).unwrap_err(),
            EditError::BorderCell(1)
        );
        let other = RasterGrid {
            dpi: 72.0,
            width: W + 1,
            height: H,
        };
        assert_eq!(
            split_cell(&labels, &regions, &other, 2, &cut(10.5, 0.0, 10.5, 14.0)).unwrap_err(),
            EditError::SizeMismatch
        );
    }

    /// Codex 2C review: a child separated from its room by an ink outline is
    /// already its own component; a cut that leaves the room connected must
    /// still be `NotSplit`, and a real cut keeps the child with its side.
    #[test]
    fn ink_outlined_child_stays_with_its_room() {
        let (mut labels, regions) = sample();
        // Ring of ink (label 0) around child 3 at [5,5)-[7,7): pixels of the
        // room at [4,4)-[8,8) minus the child. The room's area shrinks.
        for y in 4..8 {
            for x in 4..8 {
                if labels.get(x, y) == Some(2) {
                    labels.set(x, y, 0).unwrap();
                }
            }
        }
        let mut list = regions.into_vec();
        list[1].area = 116 - 12;
        let regions = Regions::new(W, H, list).unwrap();
        let s = |b: Barrier| split_cell(&labels, &regions, &grid(), 2, &b);

        // Short cut from the top wall into the room: the room stays connected.
        assert_eq!(
            s(cut(10.5, 0.0, 10.5, 8.0)).unwrap_err(),
            EditError::NotSplit
        );
        // Full vertical cut right of the child: two parts, child on the left.
        let parts = s(cut(10.5, 0.0, 10.5, 14.0)).unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].mask.contains(5, 5) && !parts[1].mask.contains(5, 5));
        // Ink pixels are never part of the output.
        assert!(parts.iter().all(|p| !p.mask.contains(4, 4)));
        let total: u64 = parts.iter().map(|p| p.mask.area()).sum();
        assert_eq!(total, 104 + 4);
    }

    /// Codex 2C review: a deep valid chain merges in linear time.
    #[test]
    fn membership_is_linear_on_deep_chains() {
        let n = 50_000u32;
        let size = 2 * n + 4;
        let mut list = vec![{
            let mut o = region(1, 1, [0, 0, size, size], None);
            o.touches_border = true;
            o
        }];
        for id in 2..=n {
            let m = id;
            list.push(region(
                id,
                1,
                [m, m, size - m, size - m],
                (id > 2).then(|| id - 1),
            ));
        }
        list.push(region(n + 1, 1, [1, 1, 2, 2], None));
        let regions = Regions::new(size, size, list).unwrap();
        let start = std::time::Instant::now();
        let (member, nested) = membership(&regions, &BTreeSet::from([2, n]));
        assert!(start.elapsed().as_secs() < 2);
        assert!(member[n as usize] && nested[n as usize] && !nested[2]);
        assert!(!member[n as usize + 1]);
    }
}
