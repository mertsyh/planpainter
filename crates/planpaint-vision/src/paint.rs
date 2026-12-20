//! Effective paint area (task 3.2, ADR 0003): the pixels a paint covers,
//! derived from the label map of the analysis its targets belong to.
//!
//! A target paints its own pixels. Regions it encloses (furniture, symbols,
//! hatch islands) follow the child policy: all of them, none of them, or an
//! explicit selection. Ink carries label 0 and is never part of the area, so
//! the drawing's lines stay protected; composition (task 3.3) keeps them
//! visible on top.

use crate::{LabelMap, Regions, VisionError};
use planpaint_domain::ChildPolicy;
use planpaint_raster::{CropMask, Mask};

/// Whether region `id` can be painted: it exists, was kept and has pixels.
fn paintable(regions: &Regions, id: u32) -> bool {
    regions.get(id).is_some_and(|r| r.kept && r.area > 0)
}

/// The regions a paint covers, as a lookup indexed by region id.
pub fn covered_regions(
    regions: &Regions,
    targets: &[u32],
    children: &ChildPolicy,
) -> Result<Vec<bool>, VisionError> {
    let n = regions.len();
    let mut covered = vec![false; n + 1];
    for &t in targets {
        if !paintable(regions, t) {
            return Err(VisionError::UnknownRegion(t));
        }
        covered[t as usize] = true;
    }
    // Whether a region lies strictly inside a target.
    let inside_target = |id: u32| {
        let mut at = regions.get(id).and_then(|r| r.parent);
        while let Some(p) = at {
            if targets.binary_search(&p).is_ok() {
                return true;
            }
            at = regions.get(p).and_then(|r| r.parent);
        }
        false
    };
    match children {
        ChildPolicy::Exclude => {}
        ChildPolicy::Include => {
            // 0 unknown, 1 inside, 2 outside; parents are resolved first by
            // walking up, so the pass is linear in practice.
            let mut state = vec![0u8; n + 1];
            for &t in targets {
                state[t as usize] = 1;
            }
            let mut chain = Vec::new();
            for id in 1..=n as u32 {
                let mut at = Some(id);
                let verdict = loop {
                    match at {
                        None => break 2,
                        Some(a) if state[a as usize] != 0 => break state[a as usize],
                        Some(a) => {
                            chain.push(a);
                            at = regions.get(a).and_then(|r| r.parent);
                        }
                    }
                };
                for a in chain.drain(..) {
                    state[a as usize] = verdict;
                }
            }
            for id in 1..=n {
                covered[id] |= state[id] == 1 && paintable(regions, id as u32);
            }
        }
        ChildPolicy::Select(ids) => {
            for &id in ids {
                if !paintable(regions, id) || !inside_target(id) {
                    return Err(VisionError::NotEnclosed(id));
                }
                covered[id as usize] = true;
            }
        }
    }
    Ok(covered)
}

/// The effective area of a paint on `targets` (sorted, distinct region ids)
/// as a crop mask on the analysis canvas. Fails for a target that does not
/// exist, was dropped or has no pixels, and for a selected child that is not
/// enclosed by a target.
pub fn paint_mask(
    labels: &LabelMap,
    regions: &Regions,
    targets: &[u32],
    children: &ChildPolicy,
) -> Result<CropMask, VisionError> {
    if (labels.width(), labels.height()) != (regions.width(), regions.height()) {
        return Err(VisionError::GridMismatch);
    }
    if targets.is_empty() || targets.windows(2).any(|w| w[0] >= w[1]) {
        return Err(VisionError::Raster(
            "targets must be sorted and distinct".into(),
        ));
    }
    let covered = covered_regions(regions, targets, children)?;
    let mut bbox = [u32::MAX, u32::MAX, 0, 0];
    for r in regions.as_slice() {
        if covered[r.id as usize] {
            bbox[0] = bbox[0].min(r.bbox[0]);
            bbox[1] = bbox[1].min(r.bbox[1]);
            bbox[2] = bbox[2].max(r.bbox[2]);
            bbox[3] = bbox[3].max(r.bbox[3]);
        }
    }
    let [x0, y0, x1, y1] = bbox;
    let (w, h) = (x1 - x0, y1 - y0);
    let mut data = Vec::with_capacity(w as usize * h as usize);
    for y in y0..y1 {
        let row = labels.row(y).expect("bbox inside the canvas");
        data.extend(
            row[x0 as usize..x1 as usize]
                .iter()
                .map(|&l| u8::from(covered.get(l as usize).copied().unwrap_or(false))),
        );
    }
    let mask = Mask::new(w, h, data).map_err(|e| VisionError::Raster(e.to_string()))?;
    CropMask::new(x0, y0, mask).map_err(|e| VisionError::Raster(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use planpaint_domain::Region;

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

    /// 8 x 6 canvas: room 1 holds a table 2 that holds a vase 3; room 4 is
    /// separate; ink (0) between them.
    fn fixture() -> (LabelMap, Regions) {
        #[rustfmt::skip]
        let data = vec![
            0, 0, 0, 0, 0, 0, 0, 0,
            0, 1, 1, 1, 1, 0, 4, 0,
            0, 1, 2, 2, 1, 0, 4, 0,
            0, 1, 2, 3, 1, 0, 4, 0,
            0, 1, 1, 1, 1, 0, 4, 0,
            0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let labels = LabelMap::new(8, 6, data).unwrap();
        let regions = Regions::new(
            8,
            6,
            vec![
                region(1, 12, [1, 1, 5, 5], None),
                region(2, 3, [2, 2, 4, 4], Some(1)),
                region(3, 1, [3, 3, 4, 4], Some(2)),
                region(4, 4, [6, 1, 7, 5], None),
            ],
        )
        .unwrap();
        (labels, regions)
    }

    fn area(m: &CropMask) -> u64 {
        m.area()
    }

    #[test]
    fn child_policies() {
        let (l, r) = fixture();
        let inc = paint_mask(&l, &r, &[1], &ChildPolicy::Include).unwrap();
        assert_eq!((area(&inc), inc.bbox()), (16, [1, 1, 5, 5]));
        assert!(inc.contains(3, 3) && !inc.contains(0, 0));
        let exc = paint_mask(&l, &r, &[1], &ChildPolicy::Exclude).unwrap();
        assert_eq!(area(&exc), 12);
        assert!(!exc.contains(2, 2));
        let sel = paint_mask(&l, &r, &[1], &ChildPolicy::Select(vec![3])).unwrap();
        assert_eq!(area(&sel), 13, "the vase without the table");
        assert!(sel.contains(3, 3) && !sel.contains(2, 2));
        let two = paint_mask(&l, &r, &[1, 4], &ChildPolicy::Exclude).unwrap();
        assert_eq!((area(&two), two.bbox()), (16, [1, 1, 7, 5]));
        assert!(!two.contains(5, 2), "ink stays unpainted");
        // A child alone, with its own child.
        let table = paint_mask(&l, &r, &[2], &ChildPolicy::Include).unwrap();
        assert_eq!(area(&table), 4);
    }

    #[test]
    fn bad_targets_are_refused() {
        let (l, r) = fixture();
        for t in [0, 5] {
            assert_eq!(
                paint_mask(&l, &r, &[t], &ChildPolicy::Include),
                Err(VisionError::UnknownRegion(t))
            );
        }
        assert_eq!(
            paint_mask(&l, &r, &[1], &ChildPolicy::Select(vec![4])),
            Err(VisionError::NotEnclosed(4)),
            "4 is not inside 1"
        );
        assert_eq!(
            paint_mask(&l, &r, &[2], &ChildPolicy::Select(vec![1])),
            Err(VisionError::NotEnclosed(1)),
            "a parent is not a child"
        );
        assert!(paint_mask(&l, &r, &[4, 1], &ChildPolicy::Include).is_err());
        assert!(paint_mask(&l, &r, &[], &ChildPolicy::Include).is_err());
    }
}
