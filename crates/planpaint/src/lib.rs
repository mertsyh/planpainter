//! PlanPaint facade (ADR 0005): wires the engine crates and adapters behind one
//! small, synchronous API. Apps (CLI, future MCP and GUI) depend only on this
//! crate.
//!
//! Page indices are zero-based here; user interfaces may present 1-based numbers.

use planpaint_application::{RenderError, render_page};
use planpaint_pdf_pdfium::{DocId, PdfiumRenderer, Worker};
use planpaint_store_fs::{ExportImage, FsRenderCache};
use serde::Serialize;
use std::fmt;
use std::path::{Path, PathBuf};

pub use planpaint_domain::{
    Layout, PageEvidence, Project, RenderProfile, Rotation, Stroke, TextChar, VectorPath, Word,
};
pub use planpaint_raster::Gray8;

/// Default memory budget for one render window: 1 GiB.
pub const DEFAULT_BUDGET_BYTES: u64 = 1 << 30;

/// Facade error: a category plus a human-readable message for CLI and agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    /// Set for a missing page: (requested 0-based index, page count), so user
    /// interfaces can report it in their own numbering.
    pub page_out_of_range: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// PDFium could not be started (missing or wrong DLL).
    Engine,
    /// The PDF is unreadable, or lopdf and PDFium disagree about it.
    Pdf,
    /// Project directory problems: not a project, not empty, tampered source.
    Project,
    /// Bad arguments: page out of range, invalid dpi, budget too small.
    Input,
    Io,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn err(kind: ErrorKind, e: impl fmt::Display) -> Error {
    Error {
        kind,
        message: e.to_string(),
        page_out_of_range: None,
    }
}

fn store_err(e: planpaint_store_fs::Error) -> Error {
    use planpaint_store_fs::Error as E;
    let kind = match e {
        E::Io { .. } => ErrorKind::Io,
        E::InvalidExport(_) => ErrorKind::Input,
        _ => ErrorKind::Project,
    };
    err(kind, e)
}

fn pdf_err(e: planpaint_pdf_pdfium::Error) -> Error {
    use planpaint_pdf_pdfium::Error as E;
    let kind = match e {
        E::MissingDll
        | E::RelativeDllPath
        | E::BindFailed
        | E::AlreadyStarted
        | E::SpawnFailed
        | E::WorkerStopped => ErrorKind::Engine,
        E::PageOutOfRange(_) | E::InvalidWindow | E::InvalidGrid(_) | E::InvalidMatrix => {
            ErrorKind::Input
        }
        _ => ErrorKind::Pdf,
    };
    err(kind, e)
}

/// Per-page facts for `inspect`. Invalid pages carry their rejection reason
/// instead of silently corrected geometry (D-017).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageInfo {
    pub index: usize,
    /// Canonical page size in points × UserUnit (ADR 0001), if the page is valid.
    pub size_pt: Option<[f64; 2]>,
    pub rotation_degrees: Option<u32>,
    pub user_unit: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectInfo {
    pub name: String,
    pub revision: u64,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub original_name: String,
    pub pages: Vec<PageInfo>,
}

/// One running engine. PDFium can be started once per process (ADR 0004), so
/// create one `Engine` and keep it for the life of the program.
pub struct Engine {
    worker: Worker,
}

impl Engine {
    /// Starts PDFium from `dll` if given, else from `PLANPAINT_PDFIUM_DLL`.
    pub fn start(dll: Option<PathBuf>) -> Result<Self> {
        let worker = match dll {
            Some(p) => Worker::start_with_path(p),
            None => Worker::start(),
        }
        .map_err(pdf_err)?;
        Ok(Self { worker })
    }

    /// Runs `f` with the document open, closing it afterwards in every case.
    fn with_doc<T>(&self, bytes: Vec<u8>, f: impl FnOnce(DocId) -> Result<T>) -> Result<T> {
        let doc = self.worker.open(bytes).map_err(pdf_err)?;
        let out = f(doc);
        let closed = self.worker.close(doc).map_err(pdf_err);
        let out = out?;
        closed?;
        Ok(out)
    }

    fn pages(&self, doc: DocId) -> Result<Vec<PageInfo>> {
        let count = self.worker.page_count(doc).map_err(pdf_err)?;
        Ok((0..count)
            .map(|index| match self.worker.inspect(doc, index) {
                Ok(i) => {
                    let (w, h) = i.geometry.page_size();
                    PageInfo {
                        index,
                        size_pt: Some([w, h]),
                        rotation_degrees: Some(u32::from(i.geometry.rotation.quarter_turns()) * 90),
                        user_unit: Some(i.geometry.user_unit),
                        error: None,
                    }
                }
                Err(e) => PageInfo {
                    index,
                    size_pt: None,
                    rotation_degrees: None,
                    user_unit: None,
                    error: Some(e.to_string()),
                },
            })
            .collect())
    }

    /// Imports `pdf` into a new project at `dir` (missing or empty). The PDF is
    /// opened and cross-checked first, so unreadable files never become projects.
    pub fn create_project(
        &self,
        dir: &Path,
        pdf: &Path,
        name: Option<&str>,
    ) -> Result<ProjectInfo> {
        let bytes = std::fs::read(pdf)
            .map_err(|e| err(ErrorKind::Io, format!("{}: {e}", pdf.display())))?;
        let pages = self.with_doc(bytes.clone(), |doc| self.pages(doc))?;
        let original = pdf
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let default_name = pdf
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project".into());
        let project =
            planpaint_store_fs::create(dir, name.unwrap_or(&default_name), &bytes, &original)
                .map_err(store_err)?;
        Ok(info(project, pages))
    }

    /// Opens the project, verifies its source and reports every page.
    pub fn inspect(&self, dir: &Path) -> Result<ProjectInfo> {
        let (project, bytes) = open_with_source(dir)?;
        let pages = self.with_doc(bytes, |doc| self.pages(doc))?;
        Ok(info(project, pages))
    }

    /// Renders one page through the project's render cache.
    pub fn render(
        &self,
        dir: &Path,
        page: usize,
        profile: RenderProfile,
        budget_bytes: u64,
    ) -> Result<Gray8> {
        let (project, bytes) = open_with_source(dir)?;
        self.with_doc(bytes, |doc| {
            let renderer = PdfiumRenderer::new(&self.worker, doc);
            let mut cache = FsRenderCache::new(dir);
            render_page(
                &renderer,
                &mut cache,
                project.source.sha256,
                page,
                profile,
                budget_bytes,
                || false,
            )
            .map_err(render_err)
        })
    }

    /// Vector paths and text of one page in canonical page space (task 2.7).
    /// Evidence is a hint: it lists objects regardless of optional-content
    /// visibility, and clipped objects keep their unclipped geometry.
    pub fn evidence(&self, dir: &Path, page: usize) -> Result<PageEvidence> {
        let (_, bytes) = open_with_source(dir)?;
        self.with_doc(bytes, |doc| {
            self.worker.evidence(doc, page).map_err(pdf_err)
        })
    }

    /// Renders a page and writes `exports/<stem>.png`; returns the file path.
    pub fn export_png(
        &self,
        dir: &Path,
        page: usize,
        profile: RenderProfile,
        budget_bytes: u64,
        stem: &str,
    ) -> Result<PathBuf> {
        let image = self.render(dir, page, profile, budget_bytes)?;
        planpaint_store_fs::export_png(dir, stem, ExportImage::Gray(&image), profile.dpi())
            .map_err(store_err)
    }
}

fn render_err<C: fmt::Display>(e: RenderError<planpaint_pdf_pdfium::Error, C>) -> Error {
    match e {
        RenderError::Renderer(p) => pdf_err(p),
        RenderError::Cache(c) => err(ErrorKind::Io, c),
        RenderError::PageOutOfRange { page, count } => Error {
            page_out_of_range: Some((page, count)),
            ..err(ErrorKind::Input, e)
        },
        RenderError::BudgetExceeded { .. } => err(ErrorKind::Input, e),
        other => err(ErrorKind::Pdf, other),
    }
}

fn open_with_source(dir: &Path) -> Result<(Project, Vec<u8>)> {
    let project = planpaint_store_fs::open(dir).map_err(store_err)?;
    let path = planpaint_store_fs::source_path(dir);
    let bytes =
        std::fs::read(&path).map_err(|e| err(ErrorKind::Io, format!("{}: {e}", path.display())))?;
    Ok((project, bytes))
}

fn info(project: Project, pages: Vec<PageInfo>) -> ProjectInfo {
    ProjectInfo {
        name: project.name,
        revision: project.revision,
        source_sha256: project.source.sha256.to_hex(),
        source_bytes: project.source.byte_len,
        original_name: project.source.original_name,
        pages,
    }
}
