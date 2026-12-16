//! Analysis identity and region records (task 2.3, ADR 0003).
//!
//! An analysis is one segmentation of one rendered page. Its identity is the
//! render identity plus everything that can change the label map: the
//! algorithm version, its parameters and the effective barriers. Regions are
//! referenced as `(analysis revision, region id)`; region ids are only
//! meaningful inside their analysis.

use crate::RenderIdentity;
use crate::space::{Page, Point};
use std::fmt;

/// One region of a label map. Ids are 1-based and dense: region `id` is
/// element `id - 1` of its [`Regions`] list; label 0 means "no region".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub id: u32,
    /// Pixels of the region as segmented. For a dropped region
    /// (`kept == false`) those pixels carry label 0 in the label map.
    pub area: u64,
    /// `[x0, y0, x1, y1)` in canvas pixels; all zero when `area` is 0.
    pub bbox: [u32; 4],
    pub touches_border: bool,
    /// False when the region was dropped for being smaller than the minimum
    /// area; its pixels then carry label 0.
    pub kept: bool,
    /// Enclosing region (containment hierarchy), if any.
    pub parent: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionError {
    /// Region at this index does not have id index + 1.
    IdNotDense {
        index: usize,
    },
    /// The parent id does not exist, is the region itself, or forms a cycle.
    BadParent {
        id: u32,
    },
    /// The bounding box is empty, inverted or outside the canvas, or does not
    /// match the area (zero area must have an all-zero box).
    BadBbox {
        id: u32,
    },
    /// The area exceeds the bounding box or the canvas.
    BadArea {
        id: u32,
    },
    TooManyRegions,
}

impl fmt::Display for RegionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdNotDense { index } => {
                write!(f, "region at index {index} must have id {}", index + 1)
            }
            Self::BadParent { id } => write!(f, "region {id} has an invalid parent"),
            Self::BadBbox { id } => write!(f, "region {id} has an invalid bounding box"),
            Self::BadArea { id } => write!(f, "region {id} has an invalid area"),
            Self::TooManyRegions => write!(f, "more regions than u32 ids"),
        }
    }
}

impl std::error::Error for RegionError {}

/// Validated region list for a `width × height` canvas. Construct it from
/// untrusted input (for example a stored analysis) with [`Regions::new`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regions {
    width: u32,
    height: u32,
    regions: Vec<Region>,
}

impl Regions {
    pub fn new(width: u32, height: u32, regions: Vec<Region>) -> Result<Self, RegionError> {
        if u32::try_from(regions.len()).is_err() {
            return Err(RegionError::TooManyRegions);
        }
        let canvas = u64::from(width) * u64::from(height);
        for (index, r) in regions.iter().enumerate() {
            if r.id as usize != index + 1 {
                return Err(RegionError::IdNotDense { index });
            }
            let [x0, y0, x1, y1] = r.bbox;
            if r.area == 0 {
                if r.bbox != [0; 4] {
                    return Err(RegionError::BadBbox { id: r.id });
                }
            } else {
                if !(x0 < x1 && y0 < y1 && x1 <= width && y1 <= height) {
                    return Err(RegionError::BadBbox { id: r.id });
                }
                let boxed = u64::from(x1 - x0) * u64::from(y1 - y0);
                if r.area > boxed || r.area > canvas {
                    return Err(RegionError::BadArea { id: r.id });
                }
            }
            if let Some(p) = r.parent
                && (p == 0 || p as usize > regions.len() || p == r.id)
            {
                return Err(RegionError::BadParent { id: r.id });
            }
        }
        // Cycle check: following parents from any region must terminate
        // within n steps.
        let n = regions.len();
        for r in &regions {
            let mut cur = r.parent;
            let mut steps = 0usize;
            while let Some(p) = cur {
                steps += 1;
                if steps > n {
                    return Err(RegionError::BadParent { id: r.id });
                }
                cur = regions[p as usize - 1].parent;
            }
        }
        Ok(Self {
            width,
            height,
            regions,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub fn as_slice(&self) -> &[Region] {
        &self.regions
    }

    pub fn get(&self, id: u32) -> Option<&Region> {
        id.checked_sub(1).and_then(|i| self.regions.get(i as usize))
    }

    /// Top-level id of a region (terminates: cycles are rejected on construction).
    pub fn root(&self, mut id: u32) -> u32 {
        while let Some(p) = self.get(id).and_then(|r| r.parent) {
            id = p;
        }
        id
    }

    /// Candidate rooms: kept top-level regions not touching the canvas border.
    pub fn rooms(&self) -> Vec<u32> {
        self.regions
            .iter()
            .filter(|r| r.kept && r.parent.is_none() && !r.touches_border)
            .map(|r| r.id)
            .collect()
    }

    pub fn into_vec(self) -> Vec<Region> {
        self.regions
    }
}

/// Who placed a barrier. Provenance is recorded but does not change the
/// segmentation, so it is not part of the analysis identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarrierSource {
    User,
    Agent,
}

/// Largest absolute barrier coordinate, in points (about 3.5 km): bounds the
/// rasterization work of one barrier.
pub const MAX_BARRIER_COORD: f64 = 1.0e7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarrierError {
    /// A coordinate is not finite or exceeds [`MAX_BARRIER_COORD`].
    InvalidCoordinate,
}

impl fmt::Display for BarrierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCoordinate => write!(
                f,
                "barrier coordinates must be finite and within ±{MAX_BARRIER_COORD} pt"
            ),
        }
    }
}

impl std::error::Error for BarrierError {}

/// A virtual wall (task 2.5, TR-04): a straight segment in canonical page
/// space, applied as ink before labelling. Only approved barriers exist as
/// values of this type; automatic proposals (task 2.8) are separate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Barrier {
    from: Point<Page>,
    to: Point<Page>,
    source: BarrierSource,
}

impl Barrier {
    pub fn new(
        from: Point<Page>,
        to: Point<Page>,
        source: BarrierSource,
    ) -> Result<Self, BarrierError> {
        let ok = |v: f64| v.is_finite() && v.abs() <= MAX_BARRIER_COORD;
        if ![from.x, from.y, to.x, to.y].into_iter().all(ok) {
            return Err(BarrierError::InvalidCoordinate);
        }
        Ok(Self { from, to, source })
    }

    pub fn from(&self) -> Point<Page> {
        self.from
    }

    pub fn to(&self) -> Point<Page> {
        self.to
    }

    pub fn source(&self) -> BarrierSource {
        self.source
    }

    /// Direction-independent geometry with negative zero canonicalized:
    /// endpoints ordered by (x, y).
    fn key(&self) -> [f64; 4] {
        let z = |v: f64| if v == 0.0 { 0.0 } else { v };
        let a = [z(self.from.x), z(self.from.y)];
        let b = [z(self.to.x), z(self.to.y)];
        let first = a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).is_le();
        if first {
            [a[0], a[1], b[0], b[1]]
        } else {
            [b[0], b[1], a[0], a[1]]
        }
    }
}

/// Complete identity of an analysis: what was rendered, how it was
/// segmented, and the effective barriers.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalysisIdentity {
    render: RenderIdentity,
    algorithm: String,
    parameters: String,
    barriers: Vec<Barrier>,
}

impl AnalysisIdentity {
    /// `algorithm` names the segmenter and its version; `parameters` is the
    /// canonical text of its profile. Both are opaque here (the vision crate
    /// owns their meaning) but must be stable for equal inputs.
    pub fn new(
        render: RenderIdentity,
        algorithm: String,
        parameters: String,
        barriers: Vec<Barrier>,
    ) -> Self {
        Self {
            render,
            algorithm,
            parameters,
            barriers,
        }
    }

    /// Barriers as given, with their provenance.
    pub fn barriers(&self) -> &[Barrier] {
        &self.barriers
    }

    /// Effective barrier geometry: direction-independent, sorted, without
    /// duplicates. Order and duplication cannot change the rasterized ink.
    pub fn barrier_geometry(&self) -> Vec<[f64; 4]> {
        let mut keys: Vec<[f64; 4]> = self.barriers.iter().map(Barrier::key).collect();
        let cmp = |a: &[f64; 4], b: &[f64; 4]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| x.total_cmp(y))
                .find(|o| o.is_ne())
                .unwrap_or(std::cmp::Ordering::Equal)
        };
        keys.sort_by(cmp);
        keys.dedup_by(|a, b| cmp(a, b).is_eq());
        keys
    }

    pub fn render(&self) -> &RenderIdentity {
        &self.render
    }

    pub fn algorithm(&self) -> &str {
        &self.algorithm
    }

    pub fn parameters(&self) -> &str {
        &self.parameters
    }

    /// Canonical encoding v2, in order, without padding:
    /// - Literal `planpaint/analysis/2\0`.
    /// - Render identity canonical bytes: length (u64), then the bytes.
    /// - Algorithm UTF-8: length (u64), then the bytes.
    /// - Parameters UTF-8: length (u64), then the bytes.
    /// - Barrier count (u64), then each barrier of [`Self::barrier_geometry`]
    ///   as four f64 (x0, y0, x1, y1). Provenance is excluded.
    ///
    /// v1 (task 2.3) had no barrier data. Integers are little endian, floats
    /// IEEE 754 binary64 little endian. Every variable-length field is
    /// length-prefixed, so distinct identities cannot share an encoding.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        fn field(out: &mut Vec<u8>, bytes: &[u8]) {
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        let render = self.render.canonical_bytes();
        let mut out =
            Vec::with_capacity(64 + render.len() + self.algorithm.len() + self.parameters.len());
        out.extend_from_slice(b"planpaint/analysis/2\0");
        field(&mut out, &render);
        field(&mut out, self.algorithm.as_bytes());
        field(&mut out, self.parameters.as_bytes());
        let geometry = self.barrier_geometry();
        out.extend_from_slice(&(geometry.len() as u64).to_le_bytes());
        for key in geometry {
            for v in key {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }
}

/// Reference to a region: only meaningful together with its analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionRef {
    pub analysis_revision: u64,
    pub region: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layout, PageGeometry, RenderProfile, Rotation, Sha256, UserRect};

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

    fn render() -> RenderIdentity {
        let rect = UserRect::from_corners([0.0, 0.0, 300.0, 200.0]).unwrap();
        let g = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
        let profile = RenderProfile::new(72.0, Layout::Whole).unwrap();
        RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, g, profile).unwrap()
    }

    #[test]
    fn valid_hierarchy_roots_and_rooms() {
        let mut border = region(1, 50, [0, 0, 10, 10], None);
        border.touches_border = true;
        let mut dropped = region(4, 0, [0; 4], None);
        dropped.kept = false;
        let r = Regions::new(
            10,
            10,
            vec![
                border,
                region(2, 20, [2, 2, 8, 8], None),
                region(3, 4, [3, 3, 5, 5], Some(2)),
                dropped,
            ],
        )
        .unwrap();
        assert_eq!(r.rooms(), vec![2]);
        assert_eq!(r.root(3), 2);
        assert_eq!(r.get(0), None);
        assert_eq!(r.get(5), None);
        assert_eq!(r.get(3).unwrap().parent, Some(2));
    }

    #[test]
    fn rejects_every_invalid_record() {
        let ok = |id| region(id, 4, [0, 0, 2, 2], None);
        let cases: Vec<(Vec<Region>, RegionError)> = vec![
            (vec![ok(2)], RegionError::IdNotDense { index: 0 }),
            (vec![ok(1), ok(1)], RegionError::IdNotDense { index: 1 }),
            (
                vec![region(1, 4, [0, 0, 2, 2], Some(1))],
                RegionError::BadParent { id: 1 },
            ),
            (
                vec![region(1, 4, [0, 0, 2, 2], Some(0))],
                RegionError::BadParent { id: 1 },
            ),
            (
                vec![region(1, 4, [0, 0, 2, 2], Some(2))],
                RegionError::BadParent { id: 1 },
            ),
            (
                vec![
                    region(1, 4, [0, 0, 2, 2], Some(2)),
                    region(2, 4, [0, 0, 2, 2], Some(1)),
                ],
                RegionError::BadParent { id: 1 },
            ),
            (
                vec![region(1, 4, [2, 0, 2, 2], None)],
                RegionError::BadBbox { id: 1 },
            ),
            (
                vec![region(1, 4, [0, 0, 11, 2], None)],
                RegionError::BadBbox { id: 1 },
            ),
            (
                vec![region(1, 0, [0, 0, 1, 1], None)],
                RegionError::BadBbox { id: 1 },
            ),
            (
                vec![region(1, 5, [0, 0, 2, 2], None)],
                RegionError::BadArea { id: 1 },
            ),
        ];
        for (regions, want) in cases {
            assert_eq!(
                Regions::new(10, 10, regions.clone()),
                Err(want),
                "{regions:?}"
            );
        }
    }

    #[test]
    fn identity_bytes_separate_every_field() {
        let a = AnalysisIdentity::new(render(), "seg/1".into(), "thr32".into(), vec![]);
        let bytes = a.canonical_bytes();
        assert!(bytes.starts_with(b"planpaint/analysis/2\0"));
        assert_eq!(bytes, a.clone().canonical_bytes());
        // Moving a character between length-prefixed fields changes the bytes.
        let shifted = AnalysisIdentity::new(render(), "seg/1t".into(), "hr32".into(), vec![]);
        assert_ne!(bytes, shifted.canonical_bytes());
        let algo = AnalysisIdentity::new(render(), "seg/2".into(), "thr32".into(), vec![]);
        assert_ne!(bytes, algo.canonical_bytes());
        let params = AnalysisIdentity::new(render(), "seg/1".into(), "thr33".into(), vec![]);
        assert_ne!(bytes, params.canonical_bytes());
        let other = RenderProfile::new(150.0, Layout::Whole).unwrap();
        let g = PageGeometry::new(
            UserRect::from_corners([0.0, 0.0, 300.0, 200.0]).unwrap(),
            None,
            Rotation::R0,
            1.0,
        )
        .unwrap();
        let r150 = RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, g, other).unwrap();
        assert_ne!(
            bytes,
            AnalysisIdentity::new(r150, "seg/1".into(), "thr32".into(), vec![]).canonical_bytes()
        );
    }

    fn bar(x0: f64, y0: f64, x1: f64, y1: f64, src: BarrierSource) -> Barrier {
        Barrier::new(Point::new(x0, y0), Point::new(x1, y1), src).unwrap()
    }

    #[test]
    fn barriers_validate_coordinates() {
        let p = |x, y| Point::<Page>::new(x, y);
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1.0e7 + 1.0, -2.0e7] {
            assert_eq!(
                Barrier::new(p(bad, 0.0), p(1.0, 1.0), BarrierSource::User),
                Err(BarrierError::InvalidCoordinate),
                "{bad}"
            );
            assert!(Barrier::new(p(0.0, 0.0), p(1.0, bad), BarrierSource::User).is_err());
        }
        assert!(Barrier::new(p(-1.0e7, 1.0e7), p(0.0, 0.0), BarrierSource::Agent).is_ok());
    }

    #[test]
    fn barrier_identity_ignores_order_direction_duplicates_and_source() {
        use BarrierSource::{Agent, User};
        let id = |b: Vec<Barrier>| {
            AnalysisIdentity::new(render(), "seg/1".into(), "thr32".into(), b).canonical_bytes()
        };
        let a = bar(10.0, 20.0, 30.0, 40.0, User);
        let b = bar(5.0, 5.0, 5.0, 50.0, User);
        let base = id(vec![a, b]);
        assert_eq!(base, id(vec![b, a]), "order");
        assert_eq!(
            base,
            id(vec![bar(30.0, 40.0, 10.0, 20.0, User), b]),
            "direction"
        );
        assert_eq!(base, id(vec![a, b, a]), "duplicate");
        assert_eq!(
            base,
            id(vec![bar(10.0, 20.0, 30.0, 40.0, Agent), b]),
            "source"
        );
        assert_eq!(
            id(vec![bar(0.0, 1.0, 2.0, 3.0, User)]),
            id(vec![bar(-0.0, 1.0, 2.0, 3.0, User)]),
            "negative zero"
        );
        // Geometry changes do change the identity.
        assert_ne!(base, id(vec![a]));
        assert_ne!(base, id(vec![]));
        assert_ne!(base, id(vec![bar(10.0, 20.0, 30.0, 40.5, User), b]));
        // A barrier from (x0,y0) to (x1,y1) differs from one with swapped axes.
        assert_ne!(
            id(vec![bar(1.0, 2.0, 3.0, 4.0, User)]),
            id(vec![bar(2.0, 1.0, 4.0, 3.0, User)])
        );
        // Provenance is kept for the record.
        let kept = AnalysisIdentity::new(render(), "s".into(), "p".into(), vec![a, a]);
        assert_eq!(kept.barriers().len(), 2);
        assert_eq!(kept.barrier_geometry().len(), 1);
    }
}
