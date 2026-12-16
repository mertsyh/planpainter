//! Phase 0 task 0.5 spike: typed coordinate spaces (D-017) and page geometry.
//!
//! Spike code (see `spikes/README.md`), written as a prototype for the future
//! geometry module of the engine. Pure Rust; no PDFium.

pub mod edge_cases;
pub mod geometry;
pub mod pdf;
pub mod space;

pub use geometry::{GeometryError, PageGeometry, RasterGrid, Rotation, UserRect, Window};
pub use space::{Affine, Page, PdfUser, Point, Raster, Tile};
