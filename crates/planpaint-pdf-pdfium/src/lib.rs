//! Synchronous PDFium adapter. All page indices are zero-based.
//! Keep one Worker alive until application shutdown.

mod metadata;
mod renderer;
mod worker;

pub use metadata::read_geometries;
pub use planpaint_raster::{Gray8, Rgb8};
pub use renderer::PdfiumRenderer;
pub use worker::Worker;

use planpaint_domain::{GeometryError, PageGeometry, UserRect};
use std::fmt;

pub const PDFIUM_BUILD: &str = "chromium/8179";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocId(u64);

#[derive(Clone, Debug, PartialEq)]
pub struct PageError {
    pub page: usize,
    pub reason: GeometryError,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    MissingDll,
    RelativeDllPath,
    BindFailed,
    AlreadyStarted,
    SpawnFailed,
    WorkerStopped,
    InvalidPdf,
    InputTooLarge,
    OpenFailed,
    EmptyDocument,
    UnknownDocument(DocId),
    IdExhausted,
    PageOutOfRange(usize),
    InvalidPage(PageError),
    PageLoadFailed(usize),
    InspectionFailed(usize),
    PageCountMismatch {
        lopdf: usize,
        pdfium: usize,
    },
    GeometryMismatch {
        page: usize,
        field: &'static str,
    },
    InvalidGrid(GeometryError),
    InvalidWindow,
    InvalidMatrix,
    BitmapTooLarge,
    BitmapAllocation,
    BitmapLayout,
    /// PDFium could not report a page's paths or text.
    EvidenceFailed(usize),
    /// A page's evidence exceeds the point, character or nesting budget.
    EvidenceTooLarge(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPage(e) => {
                write!(f, "invalid page {}: {}", e.page, e.reason)
            }
            Self::GeometryMismatch { page, field } => {
                write!(f, "PDF geometry disagreement on page {page}: {field}")
            }
            Self::PageCountMismatch { lopdf, pdfium } => {
                write!(f, "page count disagreement: lopdf={lopdf}, PDFium={pdfium}")
            }
            Self::InvalidGrid(e) => write!(f, "invalid raster grid: {e}"),
            other => write!(f, "PDF adapter: {other:?}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// PDFium sizes and boxes are in PDF user units.
/// `geometry.page_size()` includes UserUnit and gives canonical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inspection {
    pub geometry: PageGeometry,
    pub pdfium_width: f64,
    pub pdfium_height: f64,
    pub rotation_quarters: i32,
    pub media_box: Option<UserRect>,
    pub crop_box: Option<UserRect>,
    pub bounding_box: UserRect,
}
