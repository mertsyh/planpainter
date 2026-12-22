//! Domain entities, invariants, typed geometry and operations, without I/O.
//! ADR 0005 permits no internal production dependencies.
//!
//! Geometry follows ADR 0001 (D-017): canonical page space is the displayed page
//! after `/Rotate`, CropBox-relative, y down, in points × UserUnit. Spaces are
//! marker types, so mixing them is a compile error.
//!
//! Promoted from `spikes/coordinates` (task 1.2). The PDF metadata reader stays
//! with the PDF adapter (`planpaint-pdf-pdfium`, task 1.3).

pub mod analysis;
pub mod evidence;
pub mod geometry;
pub mod history;
pub mod material;
pub mod project;
pub mod render;
pub mod scale;
pub mod shape;
pub mod space;

pub use analysis::{
    AnalysisFacts, AnalysisIdentity, Barrier, BarrierError, BarrierSource, Derivation,
    MAX_BARRIER_COORD, Region, RegionError, RegionRef, Regions, barrier_geometry,
};
pub use evidence::{PageEvidence, Stroke, TextChar, VectorPath, Word, flatten_cubic};
pub use geometry::{GeometryError, PageGeometry, RasterGrid, Rotation, UserRect, Window};
pub use history::{
    Actor, ChildPolicy, History, HistoryError, OpId, Opacity, Operation, OperationKind, Rgb,
};
pub use material::{
    Anchor, BlendMode, Material, MaterialError, MaterialSource, PatternSettings, SourceKind,
    is_slug,
};
pub use project::{Project, Sha256, SourceDocument};
pub use render::{Layout, ProfileError, RenderFacts, RenderIdentity, RenderProfile};
pub use scale::{DrawingScale, RatioSource, ScaleError, scale_notes};
pub use shape::{
    MAX_SHAPE_COORD, MAX_SHAPE_NAME, MAX_SHAPE_POINTS, ManualShape, ShapeError, ShapeGeometry,
};
pub use space::{Affine, Page, PdfUser, Point, Raster, Tile};
