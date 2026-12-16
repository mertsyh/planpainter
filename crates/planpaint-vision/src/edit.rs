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
use planpaint_raster::{CropMask, LabelMap, Mask};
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

/// Whether `label` is `id` or one of its descendants.
fn within(regions: &Regions, mut label: u32, id: u32) -> bool {
    loop {
        if label == id {
            return true;
        }
        match regions.get(label).and_then(|r| r.parent) {
            Some(p) => label = p,
            None => return false,
        }
    }
}

/// Builds a crop mask from canvas pixels satisfying `inside`, scanning only
/// `bbox`; `None` when no pixel is set.
fn crop(
    bbox: [u32; 4],
    mut inside: impl FnMut(u32, u32) -> bool,
) -> Result<Option<CropMask>, EditError> {
    let [x0, y0, x1, y1] = bbox;
    let (mut mx0, mut my0, mut mx1, mut my1) = (u32::MAX, u32::MAX, 0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            if inside(x, y) {
                mx0 = mx0.min(x);
                my0 = my0.min(y);
                mx1 = mx1.max(x + 1);
                my1 = my1.max(y + 1);
            }
        }
    }
    if mx0 == u32::MAX {
        return Ok(None);
    }
    let (w, h) = (mx1 - mx0, my1 - my0);
    let mut data = Vec::with_capacity((w as usize) * (h as usize));
    for y in my0..my1 {
        for x in mx0..mx1 {
            data.push(u8::from(inside(x, y)));
        }
    }
    let mask = Mask::new(w, h, data).map_err(raster_err)?;
    CropMask::new(mx0, my0, mask).map(Some).map_err(raster_err)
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
    for &a in &set {
        for &b in &set {
            if a != b && within(regions, b, a) {
                return Err(EditError::NestedCells { outer: a, inner: b });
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
    let mask = crop(bbox, |x, y| {
        let l = labels.get(x, y).unwrap_or(0);
        l != 0 && set.iter().any(|&id| within(regions, l, id))
    })?
    .expect("kept cells have pixels");
    Ok(DerivedRegion {
        derivation: Derivation::Merge {
            cells: set.into_iter().collect(),
        },
        mask,
    })
}

/// Cuts a cell (with its descendants) along a barrier.
///
/// The barrier's pixels ([`barrier_cells`], the same pixels a barrier would
/// draw) are removed, the rest of the cell is split into 4-connected parts,
/// and the removed pixels are then given back to the part that reaches them
/// first (breadth-first, raster-order seeds), so the parts partition the
/// cell exactly. Barrier pixels no part reaches go to part 1. Parts are
/// numbered in raster order of their first pixel. Fails with `NotSplit`
/// unless at least two parts result.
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
    let [x0, y0, x1, y1] = regions.get(cell).expect("checked").bbox;
    let (bw, bh) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let local = |x: u32, y: u32| (y - y0) as usize * bw + (x - x0) as usize;

    // 0 = outside the cell, u32::MAX = cut pixel, else part number.
    const CUT: u32 = u32::MAX;
    let mut part = vec![0u32; bw * bh];
    for y in y0..y1 {
        for x in x0..x1 {
            let l = labels.get(x, y).unwrap_or(0);
            if l != 0 && within(regions, l, cell) {
                part[local(x, y)] = 1; // provisional "in cell"
            }
        }
    }
    let mut cut_any = false;
    for (x, y) in barrier_cells(grid, barrier) {
        if (x0..x1).contains(&x) && (y0..y1).contains(&y) && part[local(x, y)] != 0 {
            part[local(x, y)] = CUT;
            cut_any = true;
        }
    }
    if !cut_any {
        return Err(EditError::NotSplit);
    }

    // Label the uncut pixels: 4-connected components in raster order. Use a
    // separate marker so provisional 1s are not confused with part 1.
    let mut comp = vec![0u32; bw * bh];
    let mut parts = 0u32;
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
        if part[start] != 1 || comp[start] != 0 {
            continue;
        }
        parts += 1;
        comp[start] = parts;
        queue.push_back(start);
        while let Some(i) = queue.pop_front() {
            for j in neighbours(i).into_iter().flatten() {
                if part[j] == 1 && comp[j] == 0 {
                    comp[j] = parts;
                    queue.push_back(j);
                }
            }
        }
    }
    if parts < 2 {
        return Err(EditError::NotSplit);
    }

    // Give cut pixels back: multi-source BFS from all parts, raster order.
    for (i, &c) in comp.iter().enumerate() {
        if c != 0 {
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for j in neighbours(i).into_iter().flatten() {
            if part[j] == CUT && comp[j] == 0 {
                comp[j] = comp[i];
                queue.push_back(j);
            }
        }
    }
    for (i, c) in comp.iter_mut().enumerate() {
        if part[i] == CUT && *c == 0 {
            *c = 1;
        }
    }

    (1..=parts)
        .map(|k| {
            let mask = crop([x0, y0, x1, y1], |x, y| comp[local(x, y)] == k)?
                .expect("every part has pixels");
            Ok(DerivedRegion {
                derivation: Derivation::Split {
                    cell,
                    barrier: *barrier,
                    part: k,
                    parts,
                },
                mask,
            })
        })
        .collect()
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
}
