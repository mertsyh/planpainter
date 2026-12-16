//! Deterministic fixture metrics, QUALITY_METRICS.md v1.
//!
//! All inputs are aligned, row-major rasters on the same evaluation grid.
//! The caller verifies DPI and transform identity and resolves containment.
//! Detection IDs are canonical, nonzero candidate IDs. Zero is unassigned.
//! Undefined ratios serialize as null. Counts are retained without rounding.

use crate::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, LABEL_OUTSIDE, LABEL_WALL, MAX_PIXELS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::{fmt, io};

pub const METRIC_VERSION: u32 = 1;

#[derive(Debug)]
pub enum MetricError {
    Dimensions,
    InvalidParameter(&'static str),
    InvalidTolerance(String),
    Json(serde_json::Error),
}

impl fmt::Display for MetricError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dimensions => write!(f, "invalid dimensions or raster length"),
            Self::InvalidParameter(p) => write!(f, "invalid metric parameter: {p}"),
            Self::InvalidTolerance(p) => write!(f, "invalid tolerance: {p}"),
            Self::Json(e) => write!(f, "invalid metric JSON: {e}"),
        }
    }
}

impl std::error::Error for MetricError {}

impl From<serde_json::Error> for MetricError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

fn check(w: u32, h: u32, lengths: &[usize]) -> Result<(), MetricError> {
    let n = u64::from(w) * u64::from(h);
    if n == 0 || n > MAX_PIXELS || lengths.iter().any(|&len| len as u64 != n) {
        return Err(MetricError::Dimensions);
    }
    Ok(())
}

fn room(label: u16) -> bool {
    (LABEL_FIRST_ROOM..LABEL_IGNORE).contains(&label)
}

fn ratio(n: u64, d: u64) -> Option<f64> {
    (d != 0).then(|| n as f64 / d as f64)
}

fn neighbours(i: usize, w: usize, n: usize) -> impl Iterator<Item = usize> {
    [
        (!i.is_multiple_of(w)).then(|| i - 1),
        (i % w + 1 < w).then_some(i + 1),
        (i >= w).then(|| i - w),
        (i + w < n).then_some(i + w),
    ]
    .into_iter()
    .flatten()
}

// ---- Detection -------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomReport {
    pub label: u16,
    pub matched: Option<u32>,
    pub truth_px: u64,
    pub predicted_px: u64,
    pub intersection_px: u64,
    pub iou: f64,
    pub precision: Option<f64>,
    pub recall: f64,
    /// Distinct intersecting candidates minus one, floored at zero.
    pub fragments: u64,
    pub largest_share: f64,
    pub spill_px: u64,
    pub spill_fraction: Option<f64>,
    pub wall_px: u64,
    pub outside_px: u64,
    pub other_room_px: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegionReport {
    pub rooms: Vec<RoomReport>,
    pub mean_iou: Option<f64>,
    pub min_iou: Option<f64>,
    pub detected_rooms: u64,
    pub missing_rooms: u64,
    pub fragments: u64,
    /// Area-weighted share covered by each room's largest fragment.
    pub largest_share: Option<f64>,
    /// All candidate pixels on outside or wall, counted once.
    pub spill_px: u64,
    pub merged_rooms: u64,
    pub merging_detections: u64,
    /// Detection ID to all truth rooms covered by strictly more than 5%.
    pub merges: BTreeMap<u32, Vec<u16>>,
    /// Includes shared winners below the independent 5% merge threshold.
    pub shared_matches: BTreeMap<u32, Vec<u16>>,
}

#[derive(Default)]
struct TruthRoom {
    area: u64,
    overlap: BTreeMap<u32, u64>,
    core_ids: BTreeSet<u32>,
}

#[derive(Default)]
struct Candidate {
    area: u64,
    wall: u64,
    outside: u64,
}

/// Use all labelled floor pixels as the detection core.
/// Use regions_with_core for an explicitly eroded evaluation core.
pub fn regions(
    truth: &[u16],
    detected: &[u32],
    width: u32,
    height: u32,
) -> Result<RegionReport, MetricError> {
    regions_with_core(truth, detected, width, height, None)
}

/// The optional core restricts fragment counting only. IoU, spill and the
/// strict 5% merge test always use full non-ignored truth-room areas.
pub fn regions_with_core(
    truth: &[u16],
    detected: &[u32],
    width: u32,
    height: u32,
    core: Option<&[bool]>,
) -> Result<RegionReport, MetricError> {
    check(width, height, &[truth.len(), detected.len()])?;
    if core.is_some_and(|c| c.len() != truth.len()) {
        return Err(MetricError::Dimensions);
    }

    let mut gt = BTreeMap::<u16, TruthRoom>::new();
    let mut candidates = BTreeMap::<u32, Candidate>::new();

    for (i, (&t, &d)) in truth.iter().zip(detected).enumerate() {
        if d != 0 {
            let c = candidates.entry(d).or_default();
            if t != LABEL_IGNORE {
                c.area += 1;
                c.wall += u64::from(t == LABEL_WALL);
                c.outside += u64::from(t == LABEL_OUTSIDE);
            }
        }
        if room(t) {
            let g = gt.entry(t).or_default();
            g.area += 1;
            if d != 0 {
                *g.overlap.entry(d).or_default() += 1;
                if core.is_none_or(|mask| mask[i]) {
                    g.core_ids.insert(d);
                }
            }
        }
    }

    let mut rooms = Vec::with_capacity(gt.len());
    let mut merges = BTreeMap::<u32, Vec<u16>>::new();
    let mut shared_matches = BTreeMap::<u32, Vec<u16>>::new();
    let (mut largest_sum, mut truth_sum) = (0u64, 0u64);

    for (&label, g) in &gt {
        let mut best = None;
        let (mut intersection, mut union) = (0u64, 1u64);
        let mut largest = 0;

        for (&id, &pixels) in &g.overlap {
            largest = largest.max(pixels);
            if pixels * 20 > g.area {
                merges.entry(id).or_default().push(label);
            }

            let candidate_union = g.area + candidates[&id].area - pixels;
            // Exact rational comparison. BTreeMap visits smaller IDs first.
            if pixels * union > intersection * candidate_union {
                best = Some(id);
                intersection = pixels;
                union = candidate_union;
            }
        }

        if let Some(id) = best {
            shared_matches.entry(id).or_default().push(label);
        }
        let empty = Candidate::default();
        let c = best.map_or(&empty, |id| &candidates[&id]);
        let spill = c.area - intersection;
        largest_sum += largest;
        truth_sum += g.area;

        rooms.push(RoomReport {
            label,
            matched: best,
            truth_px: g.area,
            predicted_px: c.area,
            intersection_px: intersection,
            iou: intersection as f64 / union as f64,
            precision: ratio(intersection, c.area),
            recall: intersection as f64 / g.area as f64,
            fragments: (g.core_ids.len() as u64).saturating_sub(1),
            largest_share: largest as f64 / g.area as f64,
            spill_px: spill,
            spill_fraction: ratio(spill, c.area),
            wall_px: c.wall,
            outside_px: c.outside,
            other_room_px: spill - c.wall - c.outside,
        });
    }

    merges.retain(|_, labels| labels.len() >= 2);
    shared_matches.retain(|_, labels| labels.len() >= 2);
    let merged: BTreeSet<u16> = merges.values().flatten().copied().collect();

    Ok(RegionReport {
        mean_iou: (!rooms.is_empty())
            .then(|| rooms.iter().map(|r| r.iou).sum::<f64>() / rooms.len() as f64),
        min_iou: rooms.iter().map(|r| r.iou).reduce(f64::min),
        detected_rooms: candidates.len() as u64,
        missing_rooms: rooms.iter().filter(|r| r.matched.is_none()).count() as u64,
        fragments: rooms.iter().map(|r| r.fragments).sum(),
        largest_share: ratio(largest_sum, truth_sum),
        spill_px: candidates.values().map(|c| c.wall + c.outside).sum(),
        merged_rooms: merged.len() as u64,
        merging_detections: merges.len() as u64,
        merges,
        shared_matches,
        rooms,
    })
}

// ---- Boundary --------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BoundaryReport {
    pub tolerance_px: f64,
    pub truth_px: u64,
    pub predicted_px: u64,
    pub truth_hits: u64,
    pub predicted_hits: u64,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
    pub f_score: Option<f64>,
    pub max_distance_px: Option<f64>,
}

const INF: i64 = i64::MAX / 4;

/// Lower envelope of squared-distance parabolas.
/// Each entry holds the site, its initial cost and first winning coordinate.
fn edt_line(line: &mut [i64], hull: &mut Vec<(i64, i64, i64)>) {
    hull.clear();
    for (q, &cost) in line.iter().enumerate() {
        if cost == INF {
            continue;
        }
        let q = q as i64;
        let mut start = 0;
        while let Some(&(p, previous, left)) = hull.last() {
            let numerator = cost + q * q - previous - p * p;
            start = numerator.div_euclid(2 * (q - p)) + 1;
            if start > left {
                break;
            }
            hull.pop();
        }
        hull.push((q, cost, start.max(0)));
    }

    for (x, value) in line.iter_mut().enumerate().rev() {
        while let Some(&(p, cost, left)) = hull.last() {
            if left <= x as i64 {
                *value = cost + (x as i64 - p).pow(2);
                break;
            }
            hull.pop();
        }
    }
}

/// Exact squared Euclidean distance transform, O(width * height).
fn distance2(mask: &[bool], w: usize, h: usize) -> Vec<i64> {
    let mut d: Vec<i64> = mask.iter().map(|&v| if v { 0 } else { INF }).collect();
    let mut hull = Vec::new();
    for row in d.chunks_exact_mut(w) {
        edt_line(row, &mut hull);
    }
    let mut column = vec![INF; h];
    for x in 0..w {
        for (y, value) in column.iter_mut().enumerate() {
            *value = d[y * w + x];
        }
        edt_line(&mut column, &mut hull);
        for (y, &value) in column.iter().enumerate() {
            d[y * w + x] = value;
        }
    }
    d
}

fn directed(from: &[bool], to: &[bool], w: usize, h: usize, tolerance: f64) -> (u64, i64) {
    let distances = distance2(to, w, h);
    let (mut hits, mut maximum) = (0u64, 0i64);
    for (&edge, d) in from.iter().zip(distances) {
        if edge {
            hits += u64::from((d as f64).sqrt() <= tolerance);
            maximum = maximum.max(d);
        }
    }
    (hits, maximum)
}

/// Compare inner boundaries across the page. A boundary pixel has an
/// in-bounds four-neighbour with a different label. Ignore transitions
/// contribute to neither side. Internal candidate splits remain visible.
///
/// Both boundaries empty gives N/A. Exactly one empty gives F = 0 and
/// undefined maximum displacement.
pub fn boundary(
    truth: &[u16],
    detected: &[u32],
    width: u32,
    height: u32,
    tolerance_px: f64,
) -> Result<BoundaryReport, MetricError> {
    check(width, height, &[truth.len(), detected.len()])?;
    if !tolerance_px.is_finite() || tolerance_px < 0.0 {
        return Err(MetricError::InvalidParameter("boundary tolerance"));
    }

    let (w, h) = (width as usize, height as usize);
    let mut expected = vec![false; truth.len()];
    let mut actual = vec![false; truth.len()];

    for (i, &t) in truth.iter().enumerate() {
        if t == LABEL_IGNORE {
            continue;
        }
        for j in neighbours(i, w, truth.len()) {
            if truth[j] != LABEL_IGNORE {
                expected[i] |= room(t) && t != truth[j];
                actual[i] |= detected[i] != 0 && detected[i] != detected[j];
            }
        }
    }

    let truth_px = expected.iter().filter(|&&v| v).count() as u64;
    let predicted_px = actual.iter().filter(|&&v| v).count() as u64;

    let (truth_hits, predicted_hits, max_distance_px) = if truth_px == 0 || predicted_px == 0 {
        (0, 0, None)
    } else {
        let (a, da) = directed(&expected, &actual, w, h, tolerance_px);
        let (b, db) = directed(&actual, &expected, w, h, tolerance_px);
        (a, b, Some((da.max(db) as f64).sqrt()))
    };

    let precision = ratio(predicted_hits, predicted_px);
    let recall = ratio(truth_hits, truth_px);
    let f_score = match (precision, recall) {
        (None, None) => None,
        (Some(p), Some(r)) if p + r > 0.0 => Some(2.0 * p * r / (p + r)),
        _ => Some(0.0),
    };

    Ok(BoundaryReport {
        tolerance_px,
        truth_px,
        predicted_px,
        truth_hits,
        predicted_hits,
        precision,
        recall,
        f_score,
        max_distance_px,
    })
}

// ---- Composite fidelity ----------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PixelClass {
    pub total: u64,
    pub inexact: u64,
    pub failures: u64,
    pub max_error: u8,
    pub absolute_channel_error: u64,
}

impl PixelClass {
    fn add(&mut self, expected: [u8; 3], actual: [u8; 3]) {
        let mut worst = 0;
        for (a, b) in expected.into_iter().zip(actual) {
            let error = a.abs_diff(b);
            worst = worst.max(error);
            self.absolute_channel_error += u64::from(error);
        }
        self.total += 1;
        self.inexact += u64::from(worst > 0);
        self.failures += u64::from(worst > 6);
        self.max_error = self.max_error.max(worst);
    }

    pub fn mean_absolute_error(&self) -> Option<f64> {
        ratio(self.absolute_channel_error, 3 * self.total)
    }

    pub fn success_rate(&self) -> Option<f64> {
        ratio(self.total - self.failures, self.total)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExportReport {
    pub dpi: u32,
    pub radius_px: u32,
    pub room_core: PixelClass,
    pub room_edge: PixelClass,
    pub non_room_core: PixelClass,
    pub non_room_edge: PixelClass,
    pub doorway: PixelClass,
    /// Four-connected opening components in first-pixel raster order.
    pub openings: Vec<PixelClass>,
    /// Subset of non_room_core.
    pub wall_core: PixelClass,
    /// Subset of room_core with an original channel below 200.
    pub ink: PixelClass,
    pub ink_preserved: u64,
    pub original_darkness: u64,
    pub output_darkness: u64,
    pub wall_darkness_ratio: Option<f64>,
    pub room_success_rate: Option<f64>,
    pub core_mean_absolute_error: Option<f64>,
    pub ink_preserved_rate: Option<f64>,
}

fn is_core(labels: &[u16], i: usize, w: usize, h: usize, r: usize) -> bool {
    let (x, y) = (i % w, i / w);
    if x < r || y < r || x >= w.saturating_sub(r) || y >= h.saturating_sub(r) {
        return false;
    }
    (y - r..=y + r).all(|row| {
        labels[row * w + x - r..=row * w + x + r]
            .iter()
            .all(|&label| label == labels[i])
    })
}

fn rgb_sum(rgb: [u8; 3]) -> u64 {
    rgb.into_iter().map(u64::from).sum()
}

/// Measure an independently rendered RGB8 composite on the sRGB grid.
/// Paint maps approved truth-room labels to per-channel factors in [0, 1].
/// Unapproved rooms retain their original RGB values.
pub fn export(
    truth: &[u16],
    original: &[[u8; 3]],
    output: &[[u8; 3]],
    width: u32,
    height: u32,
    dpi: u32,
    paint: &BTreeMap<u16, [f64; 3]>,
) -> Result<ExportReport, MetricError> {
    check(width, height, &[truth.len(), original.len(), output.len()])?;
    if dpi == 0 {
        return Err(MetricError::InvalidParameter("dpi"));
    }
    if paint
        .iter()
        .any(|(&label, factors)| !room(label) || factors.iter().any(|v| !(0.0..=1.0).contains(v)))
    {
        return Err(MetricError::InvalidParameter("paint"));
    }

    let (w, h) = (width as usize, height as usize);
    let radius_px = (dpi / 75).max(1);
    let mut report = ExportReport {
        dpi,
        radius_px,
        ..ExportReport::default()
    };
    let mut visited = vec![false; truth.len()];

    for (i, &label) in truth.iter().enumerate() {
        let (o, a) = (original[i], output[i]);

        // Doorways take precedence over all other classifications.
        if label == LABEL_IGNORE {
            report.doorway.add(o, a);
            if !visited[i] {
                let mut opening = PixelClass::default();
                let mut stack = vec![i];
                visited[i] = true;
                while let Some(p) = stack.pop() {
                    opening.add(original[p], output[p]);
                    for q in neighbours(p, w, truth.len()) {
                        if !visited[q] && truth[q] == LABEL_IGNORE {
                            visited[q] = true;
                            stack.push(q);
                        }
                    }
                }
                report.openings.push(opening);
            }
            continue;
        }

        let core = is_core(truth, i, w, h, radius_px as usize);
        if room(label) {
            let expected = paint.get(&label).map_or(o, |factor| {
                std::array::from_fn(|k| (f64::from(o[k]) * factor[k]).round() as u8)
            });

            if core {
                report.room_core.add(expected, a);
                if o.iter().any(|&v| v < 200) {
                    report.ink.add(expected, a);
                    report.ink_preserved += u64::from(rgb_sum(a) <= rgb_sum(expected) + 36);
                }
            } else {
                report.room_edge.add(expected, a);
            }
        } else if core {
            report.non_room_core.add(o, a);
            if label == LABEL_WALL {
                report.wall_core.add(o, a);
                report.original_darkness += 765 - rgb_sum(o);
                report.output_darkness += 765 - rgb_sum(a);
            }
        } else {
            report.non_room_edge.add(o, a);
        }
    }

    let total = report.room_core.total + report.room_edge.total;
    let failures = report.room_core.failures + report.room_edge.failures;
    report.room_success_rate = ratio(total - failures, total);
    report.wall_darkness_ratio = ratio(report.output_darkness, report.original_darkness);
    report.core_mean_absolute_error = report.room_core.mean_absolute_error();
    report.ink_preserved_rate = ratio(report.ink_preserved, report.ink.total);
    Ok(report)
}

// ---- Golden reports --------------------------------------------------------

/// Profile is an exact, caller-supplied identity for the fixture, evaluation
/// grid, algorithm parameters, containment policy and renderer configuration.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoldenReport {
    pub version: u32,
    pub profile: String,
    pub width: u32,
    pub height: u32,
    pub regions: RegionReport,
    pub boundary: BoundaryReport,
    pub export: Option<ExportReport>,
}

struct SixDecimals;

impl serde_json::ser::Formatter for SixDecimals {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        write!(writer, "{value:.6}")
    }
}

impl GoldenReport {
    fn validate(&self) -> Result<(), MetricError> {
        if self.version != METRIC_VERSION {
            return Err(MetricError::InvalidParameter("metric version"));
        }
        if self.profile.is_empty() {
            return Err(MetricError::InvalidParameter("profile"));
        }
        check(self.width, self.height, &[])?;
        let b = &self.boundary;
        let finite = |v: Option<f64>| v.is_none_or(f64::is_finite);
        if !b.tolerance_px.is_finite()
            || b.tolerance_px < 0.0
            || ![
                b.precision,
                b.recall,
                b.f_score,
                b.max_distance_px,
                self.regions.mean_iou,
                self.regions.min_iou,
                self.regions.largest_share,
            ]
            .into_iter()
            .all(finite)
            || self.regions.rooms.iter().any(|r| {
                !r.iou.is_finite()
                    || !r.recall.is_finite()
                    || !r.largest_share.is_finite()
                    || !finite(r.precision)
                    || !finite(r.spill_fraction)
            })
            || self.export.as_ref().is_some_and(|e| {
                ![
                    e.wall_darkness_ratio,
                    e.room_success_rate,
                    e.core_mean_absolute_error,
                    e.ink_preserved_rate,
                ]
                .into_iter()
                .all(finite)
            })
        {
            return Err(MetricError::InvalidParameter("non-finite metric"));
        }
        Ok(())
    }

    /// Recursively sorted keys, six fractional digits, one trailing LF.
    pub fn golden_json(&self) -> Result<String, MetricError> {
        self.validate()?;
        let mut value = serde_json::to_value(self)?;
        value.sort_all_objects();
        let mut bytes = Vec::new();
        value.serialize(&mut serde_json::Serializer::with_formatter(
            &mut bytes,
            SixDecimals,
        ))?;
        bytes.push(b'\n');
        String::from_utf8(bytes).map_err(|_| MetricError::InvalidParameter("UTF-8"))
    }

    pub fn from_json(json: &str) -> Result<Self, MetricError> {
        let report: Self = serde_json::from_str(json)?;
        report.validate()?;
        Ok(report)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Difference {
    pub path: String,
    pub expected: Value,
    pub actual: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegressionReport {
    pub differences: Vec<Difference>,
}

impl RegressionReport {
    pub fn passed(&self) -> bool {
        self.differences.is_empty()
    }
}

/// Absolute tolerances keyed by JSON Pointer, e.g. "/regions/mean_iou".
/// Unspecified metrics compare exactly at golden precision. Identity,
/// structural changes, new spill, merges and candidate counts remain strict.
pub fn compare_baseline(
    expected: &GoldenReport,
    actual: &GoldenReport,
    tolerances: &BTreeMap<String, f64>,
) -> Result<RegressionReport, MetricError> {
    let a: Value = serde_json::from_str(&expected.golden_json()?)?;
    let b: Value = serde_json::from_str(&actual.golden_json()?)?;

    for (path, &limit) in tolerances {
        let key = path.rsplit('/').next().unwrap_or_default();
        let protected = matches!(
            key,
            "version"
                | "width"
                | "height"
                | "dpi"
                | "radius_px"
                | "tolerance_px"
                | "label"
                | "matched"
                | "detected_rooms"
                | "merged_rooms"
                | "merging_detections"
                | "spill_px"
                | "wall_px"
                | "outside_px"
                | "other_room_px"
        ) || path.starts_with("/regions/merges/")
            || path.starts_with("/regions/shared_matches/");

        if protected
            || !limit.is_finite()
            || limit < 0.0
            || !a.pointer(path).is_some_and(Value::is_number)
        {
            return Err(MetricError::InvalidTolerance(path.clone()));
        }
    }

    let mut result = RegressionReport::default();
    compare_value("", &a, &b, tolerances, &mut result.differences);
    Ok(result)
}

fn compare_value(
    path: &str,
    expected: &Value,
    actual: &Value,
    limits: &BTreeMap<String, f64>,
    differences: &mut Vec<Difference>,
) {
    if expected == actual {
        return;
    }

    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let escaped = key.replace('~', "~0").replace('/', "~1");
                let child = format!("{path}/{escaped}");
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => compare_value(&child, x, y, limits, differences),
                    (x, y) => differences.push(Difference {
                        path: child,
                        expected: x.cloned().unwrap_or(Value::Null),
                        actual: y.cloned().unwrap_or(Value::Null),
                    }),
                }
            }
            return;
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                compare_value(&format!("{path}/{i}"), x, y, limits, differences);
            }
            return;
        }
        (Value::Number(a), Value::Number(b)) => {
            if let Some(&limit) = limits.get(path) {
                let within = match (a.as_u64(), b.as_u64()) {
                    (Some(x), Some(y)) => x.abs_diff(y) <= limit.floor() as u64,
                    _ => {
                        let micros = |v: f64| (v * 1_000_000.0).round() as i128;
                        match (a.as_f64(), b.as_f64()) {
                            (Some(x), Some(y)) => {
                                micros(x).abs_diff(micros(y))
                                    <= (limit * 1_000_000.0).floor() as u128
                            }
                            _ => false,
                        }
                    }
                };
                if within {
                    return;
                }
            }
        }
        _ => {}
    }

    differences.push(Difference {
        path: path.to_owned(),
        expected: expected.clone(),
        actual: actual.clone(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "actual {actual}, expected {expected}"
        );
    }

    #[test]
    fn perfect_and_missing() {
        let truth = [2, 2, 3, 3];
        let good = regions(&truth, &[8, 8, 9, 9], 4, 1).unwrap();
        assert_eq!(good.mean_iou, Some(1.0));
        assert_eq!(good.min_iou, Some(1.0));
        assert_eq!(good.spill_px, 0);
        assert_eq!(good.fragments, 0);
        assert_eq!(good.merged_rooms, 0);

        let bad = regions(&truth, &[8, 8, 0, 0], 4, 1).unwrap();
        assert_eq!(bad.mean_iou, Some(0.5));
        assert_eq!(bad.min_iou, Some(0.0));
        assert_eq!(bad.missing_rooms, 1);
        assert_eq!(bad.rooms[1].matched, None);
        assert_eq!(bad.rooms[1].precision, None);
        assert_eq!(bad.rooms[1].recall, 0.0);
        assert_eq!(bad.rooms[1].fragments, 0);
    }

    #[test]
    fn exact_iou_and_spill_breakdown() {
        let truth = [2, 2, 2, 3, LABEL_WALL, LABEL_OUTSIDE, LABEL_IGNORE];
        let detected = [7, 7, 0, 7, 7, 7, 7];
        let s = regions(&truth, &detected, 7, 1).unwrap();
        let a = &s.rooms[0];

        // G=3, P=5, intersection=2, union=6. Doorway is excluded.
        assert_eq!((a.truth_px, a.predicted_px, a.intersection_px), (3, 5, 2));
        close(a.iou, 1.0 / 3.0);
        close(a.precision.unwrap(), 2.0 / 5.0);
        close(a.recall, 2.0 / 3.0);
        assert_eq!((a.wall_px, a.outside_px, a.other_room_px), (1, 1, 1));
        assert_eq!(a.spill_px, 3);
        close(a.spill_fraction.unwrap(), 3.0 / 5.0);
        assert_eq!(s.spill_px, 2);
        close(s.rooms[1].iou, 1.0 / 5.0);
        close(s.mean_iou.unwrap(), 4.0 / 15.0);
    }

    #[test]
    fn highest_iou_wins_and_ties_use_smallest_id() {
        // Candidate 9 has more intersection but much more spill.
        let s = regions(
            &[2, 2, 2, 2, 2, 0, 0, 0, 0, 0],
            &[9, 9, 9, 4, 4, 9, 9, 9, 9, 9],
            10,
            1,
        )
        .unwrap();
        assert_eq!(s.rooms[0].matched, Some(4));
        close(s.rooms[0].iou, 0.4);
        close(s.rooms[0].largest_share, 0.6);

        let tie = regions(&[2, 2], &[99, 3], 2, 1).unwrap();
        assert_eq!(tie.rooms[0].matched, Some(3));
    }

    #[test]
    fn split_is_a_negative_control() {
        let s = regions(&[2; 6], &[7, 7, 7, 8, 8, 9], 6, 1).unwrap();
        assert_eq!(s.detected_rooms, 3);
        assert_eq!(s.fragments, 2);
        assert_eq!(s.rooms[0].fragments, 2);
        assert_eq!(s.rooms[0].largest_share, 0.5);
        assert_eq!(s.mean_iou, Some(0.5));

        let core = [true, true, true, true, true, false];
        let restricted =
            regions_with_core(&[2; 6], &[7, 7, 7, 8, 8, 9], 6, 1, Some(&core)).unwrap();
        assert_eq!(restricted.fragments, 1);
    }

    #[test]
    fn merged_rooms_are_detected() {
        let s = regions(&[2, 2, 3, 3], &[8; 4], 4, 1).unwrap();
        assert_eq!(s.mean_iou, Some(0.5));
        assert_eq!(s.merged_rooms, 2);
        assert_eq!(s.merging_detections, 1);
        assert_eq!(s.merges[&8], vec![2, 3]);
        assert_eq!(s.shared_matches[&8], vec![2, 3]);
        assert_eq!(s.spill_px, 0);
        assert_eq!(s.rooms[0].other_room_px, 2);
    }

    #[test]
    fn unmatched_six_percent_bridge_is_detected() {
        // Codex 0.7 regression. Each room retains its own 94% winner.
        let mut truth = [2u16; 100];
        truth[50..].fill(3);
        let mut detected = [1u32; 100];
        detected[50..].fill(2);
        detected[47..53].fill(3);

        let s = regions(&truth, &detected, 100, 1).unwrap();
        close(s.mean_iou.unwrap(), 0.94);
        assert_eq!(s.spill_px, 0);
        assert!(s.shared_matches.is_empty());
        assert_eq!(s.merging_detections, 1);
        assert_eq!(s.merged_rooms, 2);
        assert_eq!(s.merges[&3], vec![2, 3]);
    }

    #[test]
    fn exactly_five_percent_is_not_a_merge() {
        let mut truth = [2u16; 40];
        truth[20..].fill(3);
        let mut detected = [1u32; 40];
        detected[20..].fill(2);
        detected[19..21].fill(3);
        assert_eq!(regions(&truth, &detected, 40, 1).unwrap().merged_rooms, 0);
    }

    #[test]
    fn shifted_boundary_lowers_f_score() {
        let truth = [0, 2, 2, 2, 0, 0, 0];
        let perfect = [0, 7, 7, 7, 0, 0, 0];
        let shifted = [0, 0, 7, 7, 7, 0, 0];

        let good = boundary(&truth, &perfect, 7, 1, 0.0).unwrap();
        let bad = boundary(&truth, &shifted, 7, 1, 0.0).unwrap();
        assert_eq!(good.f_score, Some(1.0));
        assert_eq!(bad.f_score, Some(0.0));
        assert_eq!(bad.max_distance_px, Some(1.0));
        assert_eq!((bad.truth_px, bad.predicted_px), (2, 2));

        let tolerant = boundary(&truth, &shifted, 7, 1, 1.0).unwrap();
        assert_eq!(tolerant.f_score, Some(1.0));
        assert!(regions(&truth, &shifted, 7, 1).unwrap().spill_px > 0);
    }

    #[test]
    fn boundary_counts_and_euclidean_diagonal_are_exact() {
        let b = boundary(&[0, 2, 2, 2, 0], &[0, 7, 7, 0, 0], 5, 1, 0.0).unwrap();
        assert_eq!((b.truth_hits, b.predicted_hits), (1, 1));
        assert_eq!(b.f_score, Some(0.5));

        let truth = [2, 0, 0, 0];
        let detected = [0, 0, 0, 7];
        let b = boundary(&truth, &detected, 2, 2, 1.0).unwrap();
        assert_eq!(b.f_score, Some(0.0));
        close(b.max_distance_px.unwrap(), 2.0_f64.sqrt());
        assert_eq!(
            boundary(&truth, &detected, 2, 2, 1.5).unwrap().f_score,
            Some(1.0)
        );
    }

    #[test]
    fn ignored_transitions_and_empty_boundaries() {
        let b = boundary(&[2, LABEL_IGNORE, 3], &[7, 0, 8], 3, 1, 1.0).unwrap();
        assert_eq!((b.truth_px, b.predicted_px), (0, 0));
        assert_eq!(b.f_score, None);

        let missing = boundary(&[0, 2, 0], &[0; 3], 3, 1, 1.0).unwrap();
        assert_eq!(missing.f_score, Some(0.0));
        assert_eq!(missing.max_distance_px, None);

        let empty = regions(&[0, 1, LABEL_IGNORE], &[0; 3], 3, 1).unwrap();
        assert_eq!(empty.mean_iou, None);
        assert_eq!(empty.min_iou, None);
    }

    #[test]
    fn edt_matches_brute_force_on_every_three_by_three_mask() {
        for bits in 0u32..512 {
            let mask: Vec<bool> = (0..9).map(|i| bits & (1 << i) != 0).collect();
            let got = distance2(&mask, 3, 3);
            for (i, &distance) in got.iter().enumerate() {
                let expected = (0usize..9)
                    .filter(|&j| mask[j])
                    .map(|j| {
                        let dx = (i % 3).abs_diff(j % 3);
                        let dy = (i / 3).abs_diff(j / 3);
                        (dx * dx + dy * dy) as i64
                    })
                    .min()
                    .unwrap_or(INF);
                assert_eq!(distance, expected, "mask {bits}, pixel {i}");
            }
        }
    }

    #[test]
    fn composite_errors_zero_one_six_and_seven() {
        // 6x3 has four complete 3x3 neighbourhoods.
        let truth = [2u16; 18];
        let original = [[200u8; 3]; 18];
        let mut output = [[100u8; 3]; 18];
        output[8][0] += 1;
        output[9][0] += 6;
        output[10][0] += 7;
        output[0][2] += 20;

        let paint = BTreeMap::from([(2, [0.5; 3])]);
        let m = export(&truth, &original, &output, 6, 3, 72, &paint).unwrap();
        assert_eq!(m.room_core.total, 4);
        assert_eq!(m.room_core.inexact, 3);
        assert_eq!(m.room_core.failures, 1);
        assert_eq!(m.room_core.max_error, 7);
        assert_eq!(m.room_core.absolute_channel_error, 14);
        close(m.core_mean_absolute_error.unwrap(), 14.0 / 12.0);
        assert_eq!(m.room_edge.total, 14);
        assert_eq!(m.room_edge.failures, 1);
        assert_eq!(m.room_edge.max_error, 20);
        close(m.room_success_rate.unwrap(), 16.0 / 18.0);
        assert_eq!(m.ink_preserved_rate, None);
    }

    #[test]
    fn doorway_and_non_room_spill_are_separate() {
        let mut truth = [0u16; 25];
        truth[0] = LABEL_IGNORE;
        truth[1] = LABEL_IGNORE;
        truth[24] = LABEL_IGNORE;
        let original = [[255u8; 3]; 25];
        let mut output = original;
        output[0][0] = 248;
        output[1][0] = 249;
        output[24][1] = 240;
        output[12][2] = 245;
        output[4][0] = 235;

        let m = export(&truth, &original, &output, 5, 5, 72, &BTreeMap::new()).unwrap();
        assert_eq!(m.doorway.total, 3);
        assert_eq!(m.doorway.inexact, 3);
        assert_eq!(m.doorway.failures, 2);
        assert_eq!(m.doorway.max_error, 15);
        assert_eq!(m.openings.len(), 2);
        assert_eq!(m.openings[0].total, 2);
        assert_eq!(m.openings[0].failures, 1);
        assert_eq!(m.openings[1].failures, 1);
        assert_eq!(m.non_room_core.failures, 1);
        assert_eq!(m.non_room_edge.failures, 1);
        assert_eq!(m.room_success_rate, None);
    }

    #[test]
    fn erased_ink_and_faded_walls_fail() {
        let paint = BTreeMap::from([(2, [0.5; 3])]);
        let original = [[100u8; 3]; 9];
        let mut output = [[50u8; 3]; 9];

        output[4] = [62; 3]; // expected sum + 36
        let kept = export(&[2; 9], &original, &output, 3, 3, 72, &paint).unwrap();
        assert_eq!(kept.ink_preserved, 1);

        output[4] = [63, 62, 62]; // expected sum + 37
        let lost = export(&[2; 9], &original, &output, 3, 3, 72, &paint).unwrap();
        assert_eq!(lost.ink.total, 1);
        assert_eq!(lost.ink_preserved, 0);
        assert_eq!(lost.ink_preserved_rate, Some(0.0));

        let wall = export(
            &[LABEL_WALL; 9],
            &[[55; 3]; 9],
            &[[155; 3]; 9],
            3,
            3,
            72,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(wall.wall_core.total, 1);
        assert_eq!(wall.wall_darkness_ratio, Some(0.5));
        assert_eq!(wall.non_room_core.failures, 1);
        assert_eq!(wall.non_room_edge.failures, 8);
    }

    #[test]
    fn dpi_controls_core_radius_and_rounding_is_per_channel() {
        let original = [[101u8; 3]; 81];
        let output = [[51u8; 3]; 81];
        let paint = BTreeMap::from([(2, [0.5; 3])]);

        for (dpi, radius, count) in [(72, 1, 49), (150, 2, 25), (300, 4, 1)] {
            let m = export(&[2; 81], &original, &output, 9, 9, dpi, &paint).unwrap();
            assert_eq!(m.radius_px, radius);
            assert_eq!(m.room_core.total, count);
            assert_eq!(m.room_core.inexact, 0);
            assert_eq!(m.room_success_rate, Some(1.0));
        }
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert!(regions(&[], &[], 0, 0).is_err());
        assert!(regions(&[2], &[], 1, 1).is_err());
        assert!(regions(&[], &[], u32::MAX, u32::MAX).is_err());
        assert!(boundary(&[2], &[1], 1, 1, f64::NAN).is_err());
        assert!(boundary(&[2], &[1], 1, 1, -1.0).is_err());
        assert!(
            export(
                &[2],
                &[[0; 3]],
                &[[0; 3]],
                1,
                1,
                72,
                &BTreeMap::from([(2, [f64::NAN; 3])]),
            )
            .is_err()
        );
    }

    fn tiny_report() -> GoldenReport {
        let truth = [0, 2, 2, 2, 0];
        let predicted = [0, 1, 1, 0, 0];
        GoldenReport {
            version: METRIC_VERSION,
            profile: "tiny/truth-v1/72dpi/raw-v1".into(),
            width: 5,
            height: 1,
            regions: regions(&truth, &predicted, 5, 1).unwrap(),
            boundary: boundary(&truth, &predicted, 5, 1, 1.0).unwrap(),
            export: None,
        }
    }

    #[test]
    fn golden_round_trip_and_tolerances() {
        let expected = tiny_report();
        let json = expected.golden_json().unwrap();
        assert!(json.starts_with("{\"boundary\":"));
        assert!(json.contains("\"iou\":0.666667"));
        let loaded = GoldenReport::from_json(&json).unwrap();
        assert_eq!(loaded.golden_json().unwrap(), json);

        let mut actual = loaded.clone();
        actual.regions.mean_iou = Some(0.666665);
        let mut limits = BTreeMap::new();
        assert!(
            !compare_baseline(&loaded, &actual, &limits)
                .unwrap()
                .passed()
        );

        limits.insert("/regions/mean_iou".into(), 0.000002);
        assert!(
            compare_baseline(&loaded, &actual, &limits)
                .unwrap()
                .passed()
        );

        actual.regions.mean_iou = Some(0.666664);
        assert!(
            !compare_baseline(&loaded, &actual, &limits)
                .unwrap()
                .passed()
        );

        actual = loaded.clone();
        actual.profile.push_str("/different");
        assert!(
            !compare_baseline(&loaded, &actual, &limits)
                .unwrap()
                .passed()
        );

        limits.insert("/regions/spill_px".into(), 100.0);
        assert!(compare_baseline(&loaded, &actual, &limits).is_err());
    }

    #[test]
    fn new_candidate_with_flat_iou_still_fails_regression() {
        let expected = tiny_report();
        let mut actual = expected.clone();
        actual.regions = regions(&[0, 2, 2, 2, 0], &[0, 1, 1, 2, 0], 5, 1).unwrap();
        assert_eq!(actual.regions.mean_iou, expected.regions.mean_iou);
        assert_eq!(actual.regions.detected_rooms, 2);

        let result = compare_baseline(&expected, &actual, &BTreeMap::new()).unwrap();
        assert!(!result.passed());
        assert!(
            result
                .differences
                .iter()
                .any(|d| d.path == "/regions/detected_rooms")
        );
    }

    #[test]
    fn basic_two_rooms_ideal_golden() {
        let map = crate::raster::rasterize(&crate::fixtures::basic_two_rooms(), 72).unwrap();
        let detected: Vec<u32> = map
            .data
            .iter()
            .map(|&t| if room(t) { u32::from(t) - 1 } else { 0 })
            .collect();

        let actual = GoldenReport {
            version: METRIC_VERSION,
            profile: "basic-two-rooms/truth-v1/72dpi/ideal-v1".into(),
            width: map.width,
            height: map.height,
            regions: regions(&map.data, &detected, map.width, map.height).unwrap(),
            boundary: boundary(&map.data, &detected, map.width, map.height, 1.0).unwrap(),
            export: None,
        };

        let json =
            include_str!("../../../tests/visual-regression/goldens/v1/basic-two-rooms-72.json");
        let expected = GoldenReport::from_json(json).unwrap();
        let result = compare_baseline(&expected, &actual, &BTreeMap::new()).unwrap();
        assert!(result.passed(), "{:#?}", result.differences);
        assert_eq!(actual.golden_json().unwrap().trim_end(), json.trim_end());
    }
}
