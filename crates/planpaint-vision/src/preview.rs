//! Region previews and the annotated overview (task 2.9, TR-22).
//!
//! The overview is one small image of the page: every cell (a kept region
//! off the border, with its descendants) is tinted, fragments are light
//! grey, gap proposals are red lines, and each non-fragment cell carries its
//! region id at its anchor. Together with the region table it is the
//! cheapest useful context for an agent. Region previews show one cell,
//! cropped and highlighted.
//!
//! Output is deterministic (integer arithmetic only) and size-capped. The
//! digits use a built-in 3 × 5 font, so no font files are involved.

use crate::VisionError;
use crate::confidence::{Assessment, RegionState};
use planpaint_domain::{Page, Point, RasterGrid, Regions};
use planpaint_raster::{Gray8, LabelMap, Rgb8};

pub const PREVIEW_VERSION: &str = "planpaint-vision/preview/1";
/// Default longest side of the overview, pixels.
pub const OVERVIEW_MAX_SIDE: u32 = 1600;
/// Default longest side of a region preview, pixels.
pub const REGION_MAX_SIDE: u32 = 512;
/// Most region labels the overview attempts to draw, in id order. A 1600 px
/// overview holds about 15 000 non-overlapping one-digit labels.
pub const MAX_LABELS: usize = 20_000;

/// Twelve light tints, chosen to stay distinguishable next to each other
/// and to keep black ink readable after multiplication.
const PALETTE: [[u8; 3]; 12] = [
    [255, 179, 186],
    [255, 223, 186],
    [255, 255, 186],
    [186, 255, 201],
    [186, 225, 255],
    [218, 198, 255],
    [255, 198, 236],
    [204, 236, 214],
    [255, 214, 165],
    [190, 240, 240],
    [230, 230, 160],
    [210, 210, 255],
];
const FRAGMENT: [u8; 3] = [215, 215, 215];
const PROPOSAL: [u8; 3] = [220, 0, 0];
const HIGHLIGHT: [u8; 3] = [255, 200, 90];

fn tint(id: u32) -> [u8; 3] {
    PALETTE[(id as usize) % PALETTE.len()]
}

/// Multiplies ink (grey) by a tint, keeping anti-aliased edges.
fn multiply(g: u8, c: [u8; 3]) -> [u8; 3] {
    c.map(|v| ((u16::from(v) * u16::from(g) + 127) / 255) as u8)
}

/// For each label, the outermost kept, non-border ancestor (itself
/// included), or 0 for ink, the border region and dropped regions.
fn cells(regions: &Regions) -> Vec<u32> {
    let n = regions.len();
    let mut cell = vec![0u32; n + 1];
    let mut order: Vec<_> = regions.as_slice().iter().collect();
    // Parents have strictly larger boxes: visit them first.
    let box_area = |r: &planpaint_domain::Region| {
        u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1])
    };
    // Own area plus everything enclosed, children before parents.
    let mut total = vec![0u64; n + 1];
    order.sort_by_key(|r| (box_area(r), r.id));
    for r in &order {
        total[r.id as usize] += r.area;
        if let Some(p) = r.parent {
            total[p as usize] += total[r.id as usize];
        }
    }
    // A hairline ring (task Q5.3) passes no cell down: the rooms inside
    // it keep their own tints and ids.
    let ring = |p: u32| {
        regions.as_slice()[p as usize - 1]
            .area
            .saturating_mul(crate::confidence::RING_SHARE)
            < total[p as usize]
    };
    order.sort_by_key(|r| (std::cmp::Reverse(box_area(r)), r.id));
    for r in order {
        let eligible = r.kept && !r.touches_border && r.area > 0;
        cell[r.id as usize] = match r.parent {
            Some(p) if cell[p as usize] != 0 && !ring(p) => cell[p as usize],
            _ if eligible => r.id,
            _ => 0,
        };
    }
    cell
}

/// Smallest integer factor that brings the longest side to `max_side`.
fn factor(w: u32, h: u32, max_side: u32) -> u32 {
    w.max(h).div_ceil(max_side.max(1)).max(1)
}

/// Box-filters `colour(x, y)` over `[x0, x0 + w) × [y0, y0 + h)` by `k`.
fn downscale(
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    k: u32,
    colour: impl Fn(u32, u32) -> [u8; 3],
) -> Result<Rgb8, VisionError> {
    let (ow, oh) = (w.div_ceil(k), h.div_ceil(k));
    let mut out = Vec::with_capacity(ow as usize * oh as usize);
    for oy in 0..oh {
        for ox in 0..ow {
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            for y in y0 + oy * k..(y0 + (oy + 1) * k).min(y0 + h) {
                for x in x0 + ox * k..(x0 + (ox + 1) * k).min(x0 + w) {
                    let c = colour(x, y);
                    for i in 0..3 {
                        sum[i] += u32::from(c[i]);
                    }
                    n += 1;
                }
            }
            out.push(sum.map(|v| ((v + n / 2) / n) as u8));
        }
    }
    Rgb8::new(ow, oh, out).map_err(|e| VisionError::Raster(format!("{e:?}")))
}

fn check(image: &Gray8, labels: &LabelMap, regions: &Regions) -> Result<(), VisionError> {
    let size = (image.width(), image.height());
    if size != (labels.width(), labels.height()) || size != (regions.width(), regions.height()) {
        return Err(VisionError::GridMismatch);
    }
    Ok(())
}

/// The annotated overview of one page (see the module docs).
pub fn overview(
    image: &Gray8,
    labels: &LabelMap,
    regions: &Regions,
    assessment: &Assessment,
    grid: &RasterGrid,
    max_side: u32,
) -> Result<Rgb8, VisionError> {
    check(image, labels, regions)?;
    if (grid.width, grid.height) != (image.width(), image.height()) {
        return Err(VisionError::GridMismatch);
    }
    let cell = cells(regions);
    let mut state = vec![None; regions.len() + 1];
    for f in &assessment.regions {
        state[f.region as usize] = Some(f.state);
    }
    let colour = |x: u32, y: u32| {
        let g = image.get(x, y).unwrap_or(255);
        let c = cell[labels.get(x, y).unwrap_or(0) as usize];
        if c == 0 {
            return [g; 3];
        }
        match state[c as usize] {
            Some(RegionState::Fragment) => multiply(g, FRAGMENT),
            _ => multiply(g, tint(c)),
        }
    };
    let k = factor(image.width(), image.height(), max_side);
    let mut out = downscale(0, 0, image.width(), image.height(), k, colour)?;

    let to_raster = grid.page_to_raster();
    let to_out = |p: Point<Page>| {
        let r = to_raster.apply(p);
        (r.x / f64::from(k), r.y / f64::from(k))
    };
    for p in &assessment.proposals {
        let (a, b) = (to_out(p.from), to_out(p.to));
        line(&mut out, a, b, PROPOSAL);
    }
    // Labels in id order; a label that would overlap an earlier one is
    // moved down or up by its height (first free of four offsets), and
    // drawn in place if none is free.
    // Occupied output pixels: checking a rectangle costs its area, not the
    // number of labels drawn so far (Codex 2E review). At most
    // `MAX_LABELS` labels are attempted.
    let (ow, oh) = (out.width() as usize, out.height() as usize);
    let mut occupied = vec![false; ow * oh];
    let mut attempts = 0usize;
    for f in &assessment.regions {
        if f.state != RegionState::Fragment && cell[f.region as usize] == f.region {
            if attempts == MAX_LABELS {
                break;
            }
            attempts += 1;
            let (x, y) = to_out(f.anchor);
            let Some(first) = label_rect(&out, x, y, f.region, SCALE) else {
                continue;
            };
            let h = f64::from(first[3] - first[1]);
            let free = |r: &[u32; 4]| {
                (r[1]..r[3]).all(|y| {
                    let row = y as usize * ow;
                    !occupied[row + r[0] as usize..row + r[2] as usize].contains(&true)
                })
            };
            let rect = [0.0, h, -h, 2.0 * h, -2.0 * h]
                .iter()
                .filter_map(|dy| label_rect(&out, x, y + dy, f.region, SCALE))
                .find(free)
                .unwrap_or(first);
            draw_label(&mut out, rect, f.region, SCALE);
            for y in rect[1]..rect[3] {
                let row = y as usize * ow;
                occupied[row + rect[0] as usize..row + rect[2] as usize].fill(true);
            }
        }
    }
    Ok(out)
}

/// One cell (the region with its descendants) cropped to its bounding box
/// plus `margin` pixels, highlighted, other cells in grey, downscaled to at
/// most `max_side`.
pub fn region_preview(
    image: &Gray8,
    labels: &LabelMap,
    regions: &Regions,
    region: u32,
    margin: u32,
    max_side: u32,
) -> Result<Rgb8, VisionError> {
    check(image, labels, regions)?;
    let r = regions
        .get(region)
        .filter(|r| r.area > 0)
        .ok_or(VisionError::UnknownRegion(region))?;
    // Membership: the region and its descendants (ancestors first by box).
    let n = regions.len();
    let mut member = vec![false; n + 1];
    let mut order: Vec<_> = regions.as_slice().iter().collect();
    let box_area = |r: &planpaint_domain::Region| {
        u64::from(r.bbox[2] - r.bbox[0]) * u64::from(r.bbox[3] - r.bbox[1])
    };
    order.sort_by_key(|r| (std::cmp::Reverse(box_area(r)), r.id));
    for q in order {
        member[q.id as usize] = q.id == region || q.parent.is_some_and(|p| member[p as usize]);
    }
    let x0 = r.bbox[0].saturating_sub(margin);
    let y0 = r.bbox[1].saturating_sub(margin);
    let x1 = r.bbox[2].saturating_add(margin).min(image.width());
    let y1 = r.bbox[3].saturating_add(margin).min(image.height());
    let (w, h) = (x1 - x0, y1 - y0);
    let colour = |x: u32, y: u32| {
        let g = image.get(x, y).unwrap_or(255);
        if member[labels.get(x, y).unwrap_or(0) as usize] {
            multiply(g, HIGHLIGHT)
        } else {
            // Context: lighter grey.
            [(u16::from(g) * 3 / 4 + 64) as u8; 3]
        }
    };
    downscale(x0, y0, w, h, factor(w, h, max_side), colour)
}

/// Fewest visible pixels for a region cut by a detail box to get a label.
const MIN_LABELLED_PX: u64 = 400;
/// Most nearest-neighbour enlargement of a detail view.
pub const DETAIL_MAX_ZOOM: u32 = 4;

/// A close-up of `rect` (`[x0, y0, x1, y1)` in raster pixels): every region
/// in it, children and fragments included, gets its own tint and its id at
/// its anchor, so an agent can tell stairs, furniture and fixtures apart and
/// decide about each one. Small crops are enlarged (nearest neighbour, at
/// most [`DETAIL_MAX_ZOOM`]) and large ones downscaled to `max_side`.
pub fn detail(
    image: &Gray8,
    labels: &LabelMap,
    regions: &Regions,
    assessment: &Assessment,
    grid: &RasterGrid,
    rect: [u32; 4],
    max_side: u32,
) -> Result<Rgb8, VisionError> {
    check(image, labels, regions)?;
    if (grid.width, grid.height) != (image.width(), image.height()) {
        return Err(VisionError::GridMismatch);
    }
    let x0 = rect[0].min(image.width());
    let y0 = rect[1].min(image.height());
    let x1 = rect[2].clamp(x0, image.width());
    let y1 = rect[3].clamp(y0, image.height());
    let (w, h) = (x1 - x0, y1 - y0);
    if w == 0 || h == 0 {
        return Err(VisionError::Raster("the detail box is empty".into()));
    }
    let drawn = |id: u32| {
        regions
            .get(id)
            .is_some_and(|r| r.kept && !r.touches_border && r.area > 0)
    };
    let colour = |x: u32, y: u32| {
        let g = image.get(x, y).unwrap_or(255);
        let id = labels.get(x, y).unwrap_or(0);
        if id == 0 || !drawn(id) {
            [g; 3]
        } else {
            multiply(g, tint(id))
        }
    };
    let longest = w.max(h);
    let zoom = (max_side.max(1) / longest).clamp(1, DETAIL_MAX_ZOOM);
    let (mut out, scale) = if zoom > 1 {
        let (ow, oh) = (w * zoom, h * zoom);
        let mut px = Vec::with_capacity(ow as usize * oh as usize);
        for oy in 0..oh {
            for ox in 0..ow {
                px.push(colour(x0 + ox / zoom, y0 + oy / zoom));
            }
        }
        let img = Rgb8::new(ow, oh, px).map_err(|e| VisionError::Raster(format!("{e:?}")))?;
        (img, f64::from(zoom))
    } else {
        let k = factor(w, h, max_side);
        (downscale(x0, y0, w, h, k, colour)?, 1.0 / f64::from(k))
    };
    // Where each region's id goes: its anchor if that lies in the box,
    // otherwise a pixel of it near the middle of its visible part, so large
    // regions cut by the box are named too.
    let to_raster = grid.page_to_raster();
    let mut spots: Vec<(u32, f64, f64)> = Vec::new();
    let mut seen = std::collections::BTreeMap::<u32, (u64, u64, u64)>::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let id = labels.get(x, y).unwrap_or(0);
            if id != 0 {
                let e = seen.entry(id).or_insert((0, 0, 0));
                e.0 += u64::from(x);
                e.1 += u64::from(y);
                e.2 += 1;
            }
        }
    }
    let inside = |x: f64, y: f64| {
        x >= f64::from(x0) && y >= f64::from(y0) && x < f64::from(x1) && y < f64::from(y1)
    };
    for f in &assessment.regions {
        let Some(&(sx, sy, n)) = seen.get(&f.region) else {
            continue;
        };
        if !drawn(f.region) {
            continue;
        }
        let a = to_raster.apply(f.anchor);
        if inside(a.x, a.y) {
            spots.push((f.region, a.x, a.y));
            continue;
        }
        if n < MIN_LABELLED_PX {
            continue;
        }
        let (cx, cy) = ((sx / n) as u32, (sy / n) as u32);
        let spot = if labels.get(cx, cy) == Some(f.region) {
            Some((cx, cy))
        } else {
            // The region's pixel in the box nearest to the centroid.
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| labels.get(x, y) == Some(f.region))
                .min_by_key(|&(x, y)| {
                    let dx = i64::from(x) - i64::from(cx);
                    let dy = i64::from(y) - i64::from(cy);
                    dx * dx + dy * dy
                })
        };
        if let Some((x, y)) = spot {
            spots.push((f.region, f64::from(x) + 0.5, f64::from(y) + 0.5));
        }
    }
    let ow = out.width() as usize;
    let mut occupied = vec![false; ow * out.height() as usize];
    for (id, rx, ry) in spots.into_iter().take(MAX_LABELS) {
        let (x, y) = ((rx - f64::from(x0)) * scale, (ry - f64::from(y0)) * scale);
        let Some(first) = label_rect(&out, x, y, id, SCALE) else {
            continue;
        };
        let lh = f64::from(first[3] - first[1]);
        let free = |r: &[u32; 4]| {
            (r[1]..r[3]).all(|y| {
                let row = y as usize * ow;
                !occupied[row + r[0] as usize..row + r[2] as usize].contains(&true)
            })
        };
        let Some(rect) = [0.0, lh, -lh, 2.0 * lh, -2.0 * lh]
            .iter()
            .filter_map(|dy| label_rect(&out, x, y + dy, id, SCALE))
            .find(free)
        else {
            continue;
        };
        draw_label(&mut out, rect, id, SCALE);
        for y in rect[1]..rect[3] {
            let row = y as usize * ow;
            occupied[row + rect[0] as usize..row + rect[2] as usize].fill(true);
        }
    }
    Ok(out)
}

/// 3 × 5 digit glyphs, one row per byte (bit 2 = left column).
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
/// Glyph scale: each font pixel is 2 × 2 image pixels.
const SCALE: u32 = 2;

fn put(img: &mut Rgb8, x: i64, y: i64, c: [u8; 3]) {
    if x >= 0 && y >= 0 && x < i64::from(img.width()) && y < i64::from(img.height()) {
        let _ = img.set(x as u32, y as u32, c);
    }
}

/// The box `[x0, y0, x1, y1)` of a label for `n` at glyph scale `s`
/// centred on `(cx, cy)`, kept inside the image; `None` if the image is too
/// small.
fn label_rect(img: &Rgb8, cx: f64, cy: f64, n: u32, s: u32) -> Option<[u32; 4]> {
    let s = s.max(1);
    let digits = n.to_string().len() as u32;
    let w = digits * 4 * s + s;
    let h = 7 * s;
    let (iw, ih) = (img.width(), img.height());
    if w > iw || h > ih {
        return None;
    }
    let left = ((cx - f64::from(w) / 2.0).round().max(0.0) as u32).min(iw - w);
    let top = ((cy - f64::from(h) / 2.0).round().max(0.0) as u32).min(ih - h);
    Some([left, top, left + w, top + h])
}

/// Black digits on a white box with a one-pixel black border.
fn draw_label(img: &mut Rgb8, [left, top, right, bottom]: [u32; 4], n: u32, s: u32) {
    let s = s.max(1);
    for y in top..bottom {
        for x in left..right {
            let edge = x == left || y == top || x == right - 1 || y == bottom - 1;
            let _ = img.set(x, y, if edge { [0; 3] } else { [255; 3] });
        }
    }
    for (i, ch) in n.to_string().bytes().enumerate() {
        let glyph = DIGITS[usize::from(ch - b'0')];
        let gx = left + s + i as u32 * 4 * s;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..3 {
                if bits & (0b100 >> col) != 0 {
                    for dy in 0..s {
                        for dx in 0..s {
                            let x = gx + col * s + dx;
                            let y = top + s + row as u32 * s + dy;
                            let _ = img.set(x, y, [0; 3]);
                        }
                    }
                }
            }
        }
    }
}

/// Draws the number `n` (black digits on a white box with a black border,
/// each font pixel `s × s` image pixels) centred on `(cx, cy)` and kept
/// inside the image, if `fits` accepts its box `[x0, y0, x1, y1)`.
/// Returns the box drawn, or `None` if it does not fit.
pub fn stamp_number(
    img: &mut Rgb8,
    cx: f64,
    cy: f64,
    n: u32,
    s: u32,
    fits: impl Fn([u32; 4]) -> bool,
) -> Option<[u32; 4]> {
    let r = label_rect(img, cx, cy, n, s).filter(|&r| fits(r))?;
    draw_label(img, r, n, s);
    Some(r)
}

#[cfg(test)]
fn label(img: &mut Rgb8, cx: f64, cy: f64, n: u32) {
    stamp_number(img, cx, cy, n, SCALE, |_| true);
}

/// A two-pixel-wide line (DDA), clipped to the image.
fn line(img: &mut Rgb8, a: (f64, f64), b: (f64, f64), c: [u8; 3]) {
    let steps = (b.0 - a.0)
        .abs()
        .max((b.1 - a.1).abs())
        .ceil()
        .clamp(1.0, 1e6) as u32;
    for s in 0..=steps {
        let t = f64::from(s) / f64::from(steps);
        let x = (a.0 + t * (b.0 - a.0)).floor() as i64;
        let y = (a.1 + t * (b.1 - a.1)).floor() as i64;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            put(img, x + dx, y + dy, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::confidence::{ConfidenceProfile, assess};
    use crate::{Params, segment};

    /// 300 × 130 page at 72 dpi: two rooms joined by a 30 pt door, and a
    /// 6 pt strip (fragment) cutting off the right end of the right room.
    fn page() -> (Gray8, RasterGrid) {
        let (w, h) = (300u32, 130u32);
        let mut data = vec![255u8; (w * h) as usize];
        let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    data[(y * w + x) as usize] = 0;
                }
            }
        };
        fill(10, 10, 290, 14);
        fill(10, 110, 290, 114);
        fill(10, 10, 14, 114);
        fill(286, 10, 290, 114);
        fill(110, 10, 114, 47);
        fill(110, 77, 114, 114);
        fill(210, 14, 212, 110);
        fill(218, 14, 220, 110);
        let grid = RasterGrid {
            dpi: 72.0,
            width: w,
            height: h,
        };
        (Gray8::new(w, h, data).unwrap(), grid)
    }

    fn analyse() -> (Gray8, RasterGrid, crate::Segmentation, Assessment) {
        let (image, grid) = page();
        let p = Params {
            ink_threshold: 128,
            close_radius: 0,
            min_area: 20,
            separator: 0,
            tread_max: 0,
            ink_min: 0,
            ink_min_area: 20,
        };
        let seg = segment(&image, p).unwrap();
        let a = assess(
            &seg.labels,
            &seg.regions,
            &grid,
            &[],
            &ConfidenceProfile::DEFAULT,
        )
        .unwrap();
        (image, grid, seg, a)
    }

    #[test]
    fn overview_tints_cells_marks_fragments_proposals_and_ids() {
        let (image, grid, seg, a) = analyse();
        let room = a
            .regions
            .iter()
            .find(|f| f.state == RegionState::Merged)
            .unwrap();
        let frag = a
            .regions
            .iter()
            .find(|f| f.state == RegionState::Fragment)
            .unwrap();
        assert_eq!(a.proposals.len(), 1);
        let out = overview(&image, &seg.labels, &seg.regions, &a, &grid, 1600).unwrap();
        assert_eq!(
            (out.width(), out.height()),
            (300, 130),
            "no downscale needed"
        );
        // Room interior (away from the label and the door): its tint.
        assert_eq!(out.get(30, 100), Some(tint(room.region)));
        // Fragment strip, ink, and the outside.
        assert_eq!(out.get(215, 100), Some(FRAGMENT));
        assert_eq!(out.get(11, 50), Some([0; 3]));
        assert_eq!(out.get(5, 5), Some([255; 3]));
        // The proposal crosses the door (x 110..114) in red.
        assert!((50..75).any(|y| out.get(112, y) == Some(PROPOSAL)));
        // The room id is drawn at its anchor: a white box with black digits.
        let (ax, ay) = (room.anchor.x as u32, room.anchor.y as u32);
        let near = |c: [u8; 3]| {
            (ay - 6..ay + 7).any(|y| (ax - 10..ax + 11).any(|x| out.get(x, y) == Some(c)))
        };
        assert!(near([255; 3]) && near([0; 3]));
        // Fragments carry no number.
        let (fx, fy) = (frag.anchor.x as u32, frag.anchor.y as u32);
        assert_eq!(out.get(fx, fy), Some(FRAGMENT));
        // Deterministic.
        assert_eq!(
            out,
            overview(&image, &seg.labels, &seg.regions, &a, &grid, 1600).unwrap()
        );
    }

    #[test]
    fn overview_is_size_capped_and_box_filtered() {
        let (image, grid, seg, a) = analyse();
        let out = overview(&image, &seg.labels, &seg.regions, &a, &grid, 100).unwrap();
        // k = ceil(300 / 100) = 3: 100 × 44 (ceil 130 / 3).
        assert_eq!((out.width(), out.height()), (100, 44));
        let other = RasterGrid { width: 301, ..grid };
        assert_eq!(
            overview(&image, &seg.labels, &seg.regions, &a, &other, 100),
            Err(VisionError::GridMismatch)
        );
        assert_eq!(factor(300, 130, 0), 300, "a zero limit is treated as 1");
    }

    #[test]
    fn region_preview_highlights_one_cell() {
        let (image, _, seg, a) = analyse();
        let frag = a
            .regions
            .iter()
            .find(|f| f.state == RegionState::Fragment)
            .unwrap();
        let out = region_preview(&image, &seg.labels, &seg.regions, frag.region, 4, 512).unwrap();
        let r = seg.regions.get(frag.region).unwrap();
        assert_eq!(out.width(), r.bbox[2] - r.bbox[0] + 8);
        assert_eq!(out.height(), r.bbox[3] - r.bbox[1] + 8);
        assert_eq!(out.get(6, 50), Some(HIGHLIGHT), "strip interior");
        assert_eq!(
            out.get(0, 50),
            Some([(255u16 * 3 / 4 + 64) as u8; 3]),
            "context"
        );
        let small = region_preview(&image, &seg.labels, &seg.regions, frag.region, 4, 20).unwrap();
        assert!(small.width().max(small.height()) <= 20);
        assert_eq!(
            region_preview(&image, &seg.labels, &seg.regions, 999, 4, 512),
            Err(VisionError::UnknownRegion(999))
        );
    }

    #[test]
    fn digits_render_their_glyphs() {
        let mut img = Rgb8::filled(40, 20, [128; 3]).unwrap();
        label(&mut img, 20.0, 10.0, 7);
        // Box 6 + 4 = 10 wide, 14 high, centred: left 15, top 3.
        assert_eq!(img.get(15, 3), Some([0; 3]), "border");
        assert_eq!(img.get(16, 4), Some([255; 3]), "padding");
        // Digit 7: top row full, then only the right column.
        for col in 0..3 {
            assert_eq!(img.get(17 + col * 2, 5), Some([0; 3]));
        }
        assert_eq!(img.get(17, 7), Some([255; 3]));
        assert_eq!(img.get(21, 7), Some([0; 3]));
        // Too small to hold the label: nothing is drawn.
        let mut tiny = Rgb8::filled(5, 5, [128; 3]).unwrap();
        label(&mut tiny, 2.0, 2.0, 12);
        assert!(tiny.data().iter().all(|&p| p == [128; 3]));
    }

    #[test]
    fn overlapping_labels_are_moved_apart() {
        // Two cells whose anchors are 4 px apart: their labels would overlap.
        use crate::confidence::RegionFeatures;
        let (image, grid, seg, mut a) = analyse();
        let ids: Vec<u32> = a
            .regions
            .iter()
            .filter(|f| f.state != RegionState::Fragment)
            .map(|f| f.region)
            .collect();
        assert!(ids.len() >= 2, "{ids:?}");
        let at = |f: &mut RegionFeatures, x: f64| f.anchor = Point::new(x, 60.0);
        for f in a.regions.iter_mut() {
            if f.region == ids[0] {
                at(f, 60.0);
            } else if f.region == ids[1] {
                at(f, 64.0);
            }
        }
        a.proposals.clear();
        let out = overview(&image, &seg.labels, &seg.regions, &a, &grid, 1600).unwrap();
        // Single-digit boxes are 10 × 14. The first sits at [55, 53, 65, 67];
        // the second would sit at [59, 53, 69, 67] and is moved down by its
        // height to [59, 67, 69, 81].
        let (first, second) = (ids[0].min(ids[1]), ids[0].max(ids[1]));
        assert!(first < 10 && second < 10, "single digits: {ids:?}");
        let corner =
            |x, y| out.get(x, y) == Some([0; 3]) && out.get(x + 1, y + 1) == Some([255; 3]);
        assert!(corner(55, 53), "first box");
        assert!(corner(59, 67), "second box moved down");
        assert_eq!(out.get(68, 80), Some([0; 3]), "second box bottom-right");
    }
}
