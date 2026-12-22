//! PlanPaint facade (ADR 0005): wires the engine crates and adapters behind one
//! small, synchronous API. Apps (CLI, future MCP and GUI) depend only on this
//! crate.
//!
//! Page indices are zero-based here; user interfaces may present 1-based numbers.

use planpaint_application::{PageRenderer, RenderError, render_page};
use planpaint_domain::{AnalysisIdentity, Barrier, Point, Raster, RasterGrid, RenderIdentity};
use planpaint_pdf_pdfium::{DocId, PdfiumRenderer, Worker};
pub use planpaint_store_fs::{ExportFormat, remove_stale_lock, stale_lock_pid};
use planpaint_store_fs::{ExportImage, FsRenderCache};
use planpaint_vision::confidence::{self, Assessment, ConfidenceProfile};
use planpaint_vision::{VisionError, preview};
use serde::Serialize;
use std::fmt;
use std::path::{Path, PathBuf};

mod barrier;
mod delivery;
mod history;
mod job;
mod material;
mod paint;
mod pdf;
mod quality;
pub(crate) mod scale;
mod shape;
mod style;
mod tiles;
mod view;

pub use barrier::{add_barrier, clear_barriers, page_barriers, remove_barrier};
pub use delivery::{
    DELIVERY_VERSION, DeliveryReport, FillUse, KindFills, UNPAINTED_MIN_PT2, UnpaintedRegion,
};
pub use history::{HistoryEntry, HistoryReport, history};
pub use job::{Job, Stage};
pub use material::{
    BlendMode, MaterialReport, MaterialRequest, SettingsReport, define_material,
    import_texture_folder, material_id_from_path, materials,
};
pub use paint::{
    Composition, EXPORT_MIN_DPI, EffectivePaint, Layers, LegendEntry, MAX_BATCH, MaterialPaint,
    OpReport, PaintFill, PaintLayer, PaintRequest, Protection, ShapeFill, ShapePaint, SolidPaint,
    approve_regions, effective_paints, material_defaults, protect, protect_shapes, redo, redo_as,
    undo, undo_as,
};
pub use pdf::{PageCheck, PdfExport};
pub use planpaint_domain::BarrierSource;
pub use planpaint_domain::{Actor, ChildPolicy, DrawingScale, Opacity, RatioSource, Rgb};
pub use planpaint_domain::{Anchor, ManualShape, PatternSettings, ShapeGeometry};
pub use planpaint_domain::{
    Layout, PageEvidence, Project, RenderProfile, Rotation, Stroke, TextChar, VectorPath, Window,
    Word,
};
pub use planpaint_raster::CropMask;
pub use planpaint_raster::{Gray8, Rgb8};
pub use quality::{CONTRAST_MIN, CONTRAST_WARN, PaintQuality, QualityReport};
pub use scale::{ScaleHint, ScaleReport, calibration, page_scale, ratio};
pub use shape::{ShapeInfo, create_shape, delete_shape, shapes, transform_shape};
pub use style::{
    MAX_STYLE_PAINTS, MissingTexture, PROFILES, Profile, StylePaint, StyleReport, StyleRequest,
    Surface, profile,
};
pub use tiles::{MAX_TILE_SIDE, PageSource};
pub use view::{AnalysisInfo, BoxSelect, MAX_OUTLINE_EDGES, RegionView, analyses, region_view};

/// Default memory budget for one render window: 1 GiB.
pub const DEFAULT_BUDGET_BYTES: u64 = 1 << 30;

/// Memory budget based on physical RAM: 50% of total, clamped to
/// [512 MiB, 4 GiB]. Falls back to `DEFAULT_BUDGET_BYTES` when the
/// platform query fails.
pub fn system_budget_bytes() -> u64 {
    let fallback = DEFAULT_BUDGET_BYTES;
    #[cfg(windows)]
    {
        use std::process::Command;
        let out = Command::new("wmic")
            .args(["computersystem", "get", "TotalPhysicalMemory", "/value"])
            .output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            for line in text.lines() {
                if let Some(val) = line.strip_prefix("TotalPhysicalMemory=")
                    && let Ok(bytes) = val.trim().parse::<u64>()
                {
                    return (bytes / 2).clamp(512 << 20, 4 << 30);
                }
            }
        }
        fallback
    }
    #[cfg(not(windows))]
    fallback
}

/// Margin around a region preview, pixels at the analysis resolution.
pub const REGION_PREVIEW_MARGIN: u32 = 16;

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
    /// The project changed since the caller read it, or another writer
    /// holds its lock.
    Conflict,
    /// The agent attempted something only the user may do (D-024): lift
    /// protection, or undo or redo the user's operations.
    Approval,
    /// The caller cancelled the job (task G0.2); nothing was published.
    Cancelled,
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

/// Barriers closing the doorways of the drawn door swings (task Q5.2).
fn door_barriers(evidence: &PageEvidence) -> Result<Vec<Barrier>> {
    planpaint_vision::door_barriers(evidence)
        .into_iter()
        .map(|b| {
            Barrier::new(
                Point::new(b[0], b[1]),
                Point::new(b[2], b[3]),
                BarrierSource::Agent,
            )
            .map_err(|e| err(ErrorKind::Engine, e))
        })
        .collect()
}

fn store_err(e: planpaint_store_fs::Error) -> Error {
    use planpaint_store_fs::Error as E;
    let kind = match e {
        E::Io { .. } => ErrorKind::Io,
        E::InvalidExport(_) | E::InvalidTexture(_) => ErrorKind::Input,
        _ => ErrorKind::Project,
    };
    err(kind, e)
}

fn vision_err(e: VisionError) -> Error {
    let kind = match e {
        VisionError::InvalidDpi
        | VisionError::WorkBudget
        | VisionError::UnknownRegion(_)
        | VisionError::NotEnclosed(_) => ErrorKind::Input,
        _ => ErrorKind::Engine,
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

/// Region state (task 2.8); see `planpaint-vision::confidence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionState {
    /// Plausible room or cell.
    Candidate,
    /// Too thin to be a room (hatch strip, hollow-wall interior).
    Fragment,
    /// Holds two or more room-sized parts joined by narrow necks.
    Merged,
    /// Thick drawing ink, not free space: a cut wall with its hatch, a
    /// column (task 4.12). Paint it like any region; the hatch stays visible.
    Ink,
}

impl RegionState {
    /// The serialized name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Fragment => "fragment",
            Self::Merged => "merged",
            Self::Ink => "ink",
        }
    }
}

/// What a region probably is (task Q2); see
/// `planpaint-vision::confidence::RegionKind`. A hint: the painter decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionKind {
    /// Top-level space: room, hall, terrace, corridor.
    Room,
    /// A whole stair: treads and landings.
    Stair,
    /// Inside another region: furniture, fixture, symbol interior.
    Furniture,
    /// Thin top-level region: wall cavity, parapet band, sill, threshold.
    Strip,
    /// Cut wall with its hatch, column.
    Wall,
    /// Small dense ink symbol (planter, post, figure).
    Symbol,
}

impl RegionKind {
    pub const ALL: [Self; 6] = [
        Self::Room,
        Self::Stair,
        Self::Furniture,
        Self::Strip,
        Self::Wall,
        Self::Symbol,
    ];

    /// The serialized name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::Stair => "stair",
            Self::Furniture => "furniture",
            Self::Strip => "strip",
            Self::Wall => "wall",
            Self::Symbol => "symbol",
        }
    }
}

/// One assessed region: kept and off the page border. Lengths are points,
/// coordinates canonical page points (ADR 0001), rounded to 0.01 pt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegionReport {
    pub id: u32,
    pub state: RegionState,
    pub kind: RegionKind,
    /// Enclosing region (holes and islands nest), if any.
    pub parent: Option<u32>,
    /// Area including descendants.
    pub area_pt2: f64,
    /// [x0, y0, x1, y1].
    pub bbox_pt: [f64; 4],
    /// A point inside the region, where the overview prints its id.
    pub anchor_pt: [f64; 2],
    /// Radius of the largest inscribed disc.
    pub inscribed_pt: f64,
    pub bbox_fill: f64,
    pub descendants: u32,
    /// Words whose centre lies in this region (innermost region wins).
    pub words: Vec<String>,
    pub proposals: u32,
}

/// A suggested barrier across a narrow opening. Pass `barrier` back to
/// [`Engine::analyze`] to approve it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposalReport {
    pub region: u32,
    /// [x0, y0, x1, y1] in canonical page points.
    pub barrier: [f64; 4],
    pub width_pt: f64,
    /// Areas of the two sides.
    pub sides_pt2: [f64; 2],
    /// The region touches the page border (an approval would close a room
    /// that is open to the outside).
    pub open: bool,
}

/// The result of [`Engine::analyze`] or [`Engine::regions`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnalysisReport {
    pub revision: u64,
    pub page: usize,
    pub dpi: f64,
    /// Canvas, pixels.
    pub width: u32,
    pub height: u32,
    pub algorithm: String,
    pub parameters: String,
    /// Assessment version and profile.
    pub assessment: String,
    /// Barriers as canonical geometry: [x0, y0, x1, y1] in page points at
    /// full precision, sorted, without duplicates.
    pub barriers: Vec<[f64; 4]>,
    pub regions: Vec<RegionReport>,
    pub proposals: Vec<ProposalReport>,
}

/// A preview image (task 2.9) with the resolution it represents.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    /// The analysis revision shown; for a painted page, the project
    /// revision.
    pub revision: u64,
    pub image: Rgb8,
    pub dpi: f64,
}

impl Preview {
    /// PNG bytes (deterministic), for returning without touching the disk.
    pub fn png(&self) -> Result<Vec<u8>> {
        planpaint_store_fs::encode_png(ExportImage::Rgb(&self.image), self.dpi).map_err(store_err)
    }

    /// Writes `exports/<stem>.png`, replacing an existing export of that
    /// name, and returns its path.
    pub fn export(&self, dir: &Path, stem: &str) -> Result<PathBuf> {
        self.export_as(dir, stem, ExportFormat::Png)
    }

    /// Writes `exports/<stem>.<png|tiff>`, replacing an existing export of
    /// that name, and returns its path.
    pub fn export_as(&self, dir: &Path, stem: &str, format: ExportFormat) -> Result<PathBuf> {
        job::stage(Stage::Exporting)?;
        planpaint_store_fs::export_image(dir, stem, ExportImage::Rgb(&self.image), self.dpi, format)
            .map_err(store_err)
    }

    /// The image encoded in `format` (deterministic), without touching the
    /// disk.
    pub fn encode(&self, format: ExportFormat) -> Result<Vec<u8>> {
        planpaint_store_fs::encode_image(ExportImage::Rgb(&self.image), self.dpi, format)
            .map_err(store_err)
    }
}

/// The result of [`Engine::analyze`]: the report and the annotated overview.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub report: AnalysisReport,
    pub overview: Preview,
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
            None if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_some() => Worker::start(),
            None => match find_pdfium_dll() {
                Some(p) => Worker::start_with_path(p),
                None => Worker::start(),
            },
        }
        .map_err(pdf_err)?;
        Ok(Self { worker })
    }

    /// Runs `f` with the document open, closing it afterwards in every case.
    fn with_doc<T>(&self, bytes: Vec<u8>, f: impl FnOnce(DocId) -> Result<T>) -> Result<T> {
        /// Closes the document even if `f` panics (a job's event callback
        /// may; Codex G0 review).
        struct Open<'w>(&'w Worker, Option<DocId>);
        impl Drop for Open<'_> {
            fn drop(&mut self) {
                if let Some(doc) = self.1.take() {
                    let _ = self.0.close(doc);
                }
            }
        }
        let doc = self.worker.open(bytes).map_err(pdf_err)?;
        let mut guard = Open(&self.worker, Some(doc));
        let out = f(doc);
        guard.1 = None;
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
        job::stage(Stage::Rendering)?;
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
                job::cancelled,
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

    /// Analyses one page (task 2.10): renders it at `dpi` (a whole number),
    /// draws `barriers`, segments, assesses the regions and draws the
    /// overview, and only then stores the analysis (an identical earlier
    /// analysis keeps its revision). Nothing is written if any step fails.
    /// The canvas may have at most `MAX_ANALYSIS_PIXELS` pixels.
    pub fn analyze(
        &self,
        dir: &Path,
        page: usize,
        dpi: u32,
        barriers: &[[f64; 4]],
        source: BarrierSource,
        budget_bytes: u64,
    ) -> Result<Analysis> {
        self.analyze_with(dir, page, dpi, barriers, source, None, budget_bytes)
    }

    /// [`Self::analyze`] with a smaller (or larger) minimum region area in
    /// pt², so small shapes such as stair treads and chairs become regions
    /// an agent can paint. `None` keeps the default profile.
    #[allow(clippy::too_many_arguments)]
    pub fn analyze_with(
        &self,
        dir: &Path,
        page: usize,
        dpi: u32,
        barriers: &[[f64; 4]],
        source: BarrierSource,
        min_area_pt2: Option<u32>,
        budget_bytes: u64,
    ) -> Result<Analysis> {
        let dpi_f = f64::from(dpi);
        let seg_profile = match min_area_pt2 {
            None => planpaint_vision::Profile::DEFAULT,
            Some(a) if (MIN_AREA_PT2_RANGE).contains(&a) => planpaint_vision::Profile {
                min_area_pt2: a,
                ..planpaint_vision::Profile::DEFAULT
            },
            Some(_) => {
                return Err(err(
                    ErrorKind::Input,
                    format!(
                        "min_area_pt2 must be {} to {}",
                        MIN_AREA_PT2_RANGE.start(),
                        MIN_AREA_PT2_RANGE.end()
                    ),
                ));
            }
        };
        let seg_params = seg_profile.params(dpi_f).map_err(vision_err)?;
        let profile =
            RenderProfile::new(dpi_f, Layout::Whole).map_err(|e| err(ErrorKind::Input, e))?;
        let barriers = barriers
            .iter()
            .map(|b| Barrier::new(Point::new(b[0], b[1]), Point::new(b[2], b[3]), source))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| err(ErrorKind::Input, e))?;
        job::stage(Stage::Rendering)?;
        let (project, bytes) = open_with_source(dir)?;
        let sha = project.source.sha256;
        let (mut image, render, evidence) = self.with_doc(bytes, |doc| {
            let renderer = PdfiumRenderer::new(&self.worker, doc);
            let count = renderer.page_count().map_err(pdf_err)?;
            if page >= count {
                return Err(Error {
                    page_out_of_range: Some((page, count)),
                    ..err(ErrorKind::Input, format!("page {page} out of range"))
                });
            }
            let geometry = renderer.geometry(page).map_err(pdf_err)?;
            let render = RenderIdentity::new(renderer.renderer_id(), sha, page, geometry, profile)
                .map_err(|e| err(ErrorKind::Input, e))?;
            // Refuse oversized canvases before rendering (Codex 2E review).
            let grid = render.canvas();
            let pixels = u64::from(grid.width) * u64::from(grid.height);
            if pixels > planpaint_store_fs::MAX_ANALYSIS_PIXELS {
                return Err(err(
                    ErrorKind::Input,
                    format!(
                        "a {} x {} canvas exceeds {} pixels; use a lower dpi",
                        grid.width,
                        grid.height,
                        planpaint_store_fs::MAX_ANALYSIS_PIXELS
                    ),
                ));
            }
            let mut cache = FsRenderCache::new(dir);
            let image = render_page(
                &renderer,
                &mut cache,
                sha,
                page,
                profile,
                budget_bytes,
                job::cancelled,
            )
            .map_err(render_err)?;
            let evidence = self.worker.evidence(doc, page).map_err(pdf_err)?;
            Ok((image, render, evidence))
        })?;
        let words = evidence.words();
        let grid = render.canvas();
        if (image.width(), image.height()) != (grid.width, grid.height) {
            return Err(err(
                ErrorKind::Engine,
                "render size differs from its canvas",
            ));
        }
        // Task Q5.2: drawn door swings close their doorways. They are derived
        // from the PDF and the algorithm version, so they are not part of the
        // identity's barriers.
        job::stage(Stage::Segmenting)?;
        let mut cut = barriers.clone();
        cut.extend(door_barriers(&evidence)?);
        let seg = planpaint_vision::segment_with_barriers(&mut image, &grid, &cut, seg_params)
            .map_err(vision_err)?;
        // Assess and draw before publishing, so a failure leaves no revision
        // behind (Codex 2E review).
        job::stage(Stage::Assessing)?;
        let assessment = assess(&seg.labels, &seg.regions, &grid, &words)?;
        let mut overview = make_overview(0, &image, &seg.labels, &seg.regions, &assessment, &grid)?;
        let identity = AnalysisIdentity::new(
            render,
            planpaint_vision::ALGORITHM_VERSION.into(),
            seg_profile.canonical(),
            barriers,
        );
        job::stage(Stage::Saving)?;
        let revision = planpaint_store_fs::save_analysis(dir, &identity, &seg.labels, &seg.regions)
            .map_err(store_err)?;
        overview.revision = revision;
        let report = report(
            revision,
            page,
            &grid,
            identity.algorithm(),
            identity.parameters(),
            identity.barriers(),
            &seg.regions,
            &assessment,
        );
        Ok(Analysis { report, overview })
    }

    /// Reports the regions of a stored analysis (the latest if `revision` is
    /// `None`), assessed again with the page's words.
    pub fn regions(&self, dir: &Path, revision: Option<u64>) -> Result<AnalysisReport> {
        let stored = load_stored(dir, revision)?;
        let grid = stored_grid(&stored);
        let words = self.stored_words(dir, &stored)?;
        let assessment = assess(&stored.labels, &stored.regions, &grid, &words)?;
        Ok(report(
            stored.revision,
            stored.page,
            &grid,
            &stored.algorithm,
            &stored.parameters,
            &stored.barriers,
            &stored.regions,
            &assessment,
        ))
    }

    /// The annotated overview of a stored analysis (the latest if `revision`
    /// is `None`), as [`Self::analyze`] draws it. Writes nothing.
    pub fn overview(
        &self,
        dir: &Path,
        revision: Option<u64>,
        budget_bytes: u64,
    ) -> Result<Preview> {
        let stored = load_stored(dir, revision)?;
        let grid = stored_grid(&stored);
        let image = self.stored_image(dir, &stored, &grid, budget_bytes)?;
        let words = self.stored_words(dir, &stored)?;
        let assessment = assess(&stored.labels, &stored.regions, &grid, &words)?;
        make_overview(
            stored.revision,
            &image,
            &stored.labels,
            &stored.regions,
            &assessment,
            &grid,
        )
    }

    /// One region with its descendants, highlighted (task 2.9). Writes
    /// nothing.
    pub fn region_preview(
        &self,
        dir: &Path,
        revision: Option<u64>,
        region: u32,
        budget_bytes: u64,
    ) -> Result<Preview> {
        let stored = load_stored(dir, revision)?;
        let grid = stored_grid(&stored);
        // Check the id before rendering.
        if stored.regions.get(region).is_none_or(|r| r.area == 0) {
            return Err(vision_err(VisionError::UnknownRegion(region)));
        }
        let image = self.stored_image(dir, &stored, &grid, budget_bytes)?;
        let out = preview::region_preview(
            &image,
            &stored.labels,
            &stored.regions,
            region,
            REGION_PREVIEW_MARGIN,
            preview::REGION_MAX_SIDE,
        )
        .map_err(vision_err)?;
        Ok(Preview {
            revision: stored.revision,
            image: out,
            dpi: stored.dpi,
        })
    }

    /// A close-up of `bbox_pt` (`[x0, y0, x1, y1]`, page points) of a stored
    /// analysis: every region inside it, children and fragments included,
    /// tinted with its id (see [`preview::detail`]). Returns the preview and
    /// the box actually shown, in page points. Writes nothing.
    pub fn detail_view(
        &self,
        dir: &Path,
        revision: Option<u64>,
        bbox_pt: [f64; 4],
        budget_bytes: u64,
    ) -> Result<(Preview, [f64; 4])> {
        let [a, b, c, d] = bbox_pt;
        if !bbox_pt.iter().all(|v| v.is_finite()) || c <= a || d <= b {
            return Err(err(
                ErrorKind::Input,
                "bbox must be [x0, y0, x1, y1] in page points with x1 > x0 and y1 > y0",
            ));
        }
        let stored = load_stored(dir, revision)?;
        let grid = stored_grid(&stored);
        let k = grid.dpi / 72.0;
        let px = |v: f64, max: u32| (v * k).max(0.0).min(f64::from(max));
        let rect = [
            px(a, grid.width).floor() as u32,
            px(b, grid.height).floor() as u32,
            px(c, grid.width).ceil() as u32,
            px(d, grid.height).ceil() as u32,
        ];
        if rect[2] <= rect[0] || rect[3] <= rect[1] {
            return Err(err(ErrorKind::Input, "bbox lies outside the page"));
        }
        let image = self.stored_image(dir, &stored, &grid, budget_bytes)?;
        let words = self.stored_words(dir, &stored)?;
        let assessment = assess(&stored.labels, &stored.regions, &grid, &words)?;
        let out = preview::detail(
            &image,
            &stored.labels,
            &stored.regions,
            &assessment,
            &grid,
            rect,
            preview::OVERVIEW_MAX_SIDE,
        )
        .map_err(vision_err)?;
        let dpi = grid.dpi * f64::from(out.width()) / f64::from(rect[2] - rect[0]);
        let shown = rect.map(|v| cpt(f64::from(v) / k));
        Ok((
            Preview {
                revision: stored.revision,
                image: out,
                dpi,
            },
            shown,
        ))
    }

    fn stored_words(
        &self,
        dir: &Path,
        stored: &planpaint_store_fs::StoredAnalysis,
    ) -> Result<Vec<Word>> {
        let (_, bytes) = open_with_source(dir)?;
        Ok(self
            .with_doc(bytes, |doc| {
                self.worker.evidence(doc, stored.page).map_err(pdf_err)
            })?
            .words())
    }

    /// The page as the stored analysis saw it: rendered at its dpi, with its
    /// barriers drawn.
    fn stored_image(
        &self,
        dir: &Path,
        stored: &planpaint_store_fs::StoredAnalysis,
        grid: &RasterGrid,
        budget_bytes: u64,
    ) -> Result<Gray8> {
        if stored.dpi.fract() != 0.0 {
            return Err(err(
                ErrorKind::Input,
                "the analysis dpi is not a whole number",
            ));
        }
        let profile =
            RenderProfile::new(stored.dpi, Layout::Whole).map_err(|e| err(ErrorKind::Input, e))?;
        let mut image = self.render(dir, stored.page, profile, budget_bytes)?;
        if (image.width(), image.height()) != (grid.width, grid.height) {
            return Err(err(
                ErrorKind::Project,
                "the render differs from the stored analysis canvas",
            ));
        }
        planpaint_vision::apply_barriers(&mut image, grid, &stored.barriers).map_err(vision_err)?;
        // Door barriers exist from `segment/5` on (task Q5.2); a later
        // version that changes them must keep this replay for older ones.
        let doors = stored
            .algorithm
            .strip_prefix("planpaint-vision/segment/")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 5);
        if doors {
            let (_, bytes) = open_with_source(dir)?;
            let evidence = self.with_doc(bytes, |doc| {
                self.worker.evidence(doc, stored.page).map_err(pdf_err)
            })?;
            planpaint_vision::apply_barriers(&mut image, grid, &door_barriers(&evidence)?)
                .map_err(vision_err)?;
        }
        Ok(image)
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
        job::stage(Stage::Exporting)?;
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
        RenderError::Cancelled => err(ErrorKind::Cancelled, "the job was cancelled"),
        other => err(ErrorKind::Pdf, other),
    }
}

/// Opens a project's manifest without PDFium and without verifying its
/// source (for listings; [`Engine::inspect`] verifies).
pub fn open_project(dir: &Path) -> Result<Project> {
    planpaint_store_fs::read_manifest(dir).map_err(store_err)
}

/// Fails if the project tree holds a link (symlink, junction): for callers
/// confined to a root, such as the MCP server (ADR 0006).
pub fn check_project_links(dir: &Path) -> Result<()> {
    planpaint_store_fs::check_no_links(dir).map_err(store_err)
}

/// Whether `path` itself is a link (symlink, junction); unreadable paths
/// count as links.
pub fn is_link(path: &Path) -> bool {
    planpaint_store_fs::is_link(path)
}

fn make_overview(
    revision: u64,
    image: &Gray8,
    labels: &planpaint_raster::LabelMap,
    regions: &planpaint_domain::Regions,
    assessment: &Assessment,
    grid: &RasterGrid,
) -> Result<Preview> {
    let out = preview::overview(
        image,
        labels,
        regions,
        assessment,
        grid,
        preview::OVERVIEW_MAX_SIDE,
    )
    .map_err(vision_err)?;
    let dpi = grid.dpi * f64::from(out.width()) / f64::from(grid.width);
    Ok(Preview {
        revision,
        image: out,
        dpi,
    })
}

fn assess(
    labels: &planpaint_raster::LabelMap,
    regions: &planpaint_domain::Regions,
    grid: &RasterGrid,
    words: &[Word],
) -> Result<Assessment> {
    confidence::assess(labels, regions, grid, words, &ConfidenceProfile::DEFAULT)
        .map_err(vision_err)
}

fn load_stored(dir: &Path, revision: Option<u64>) -> Result<planpaint_store_fs::StoredAnalysis> {
    let revision = match revision {
        Some(r) => r,
        None => planpaint_store_fs::list_analyses(dir)
            .map_err(store_err)?
            .last()
            .map(|s| s.revision)
            .ok_or_else(|| {
                err(
                    ErrorKind::Input,
                    "the project has no analyses; run analyze first",
                )
            })?,
    };
    planpaint_store_fs::load_analysis(dir, revision).map_err(store_err)
}

fn stored_grid(s: &planpaint_store_fs::StoredAnalysis) -> RasterGrid {
    RasterGrid {
        dpi: s.dpi,
        width: s.labels.width(),
        height: s.labels.height(),
    }
}

/// Rounds to 0.01 (pt or pt²).
/// Accepted minimum region areas for [`Engine::analyze_with`], pt².
pub const MIN_AREA_PT2_RANGE: std::ops::RangeInclusive<u32> = 4..=10_000;

fn cpt(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[allow(clippy::too_many_arguments)]
fn report(
    revision: u64,
    page: usize,
    grid: &RasterGrid,
    algorithm: &str,
    parameters: &str,
    barriers: &[Barrier],
    regions: &planpaint_domain::Regions,
    a: &Assessment,
) -> AnalysisReport {
    let to_page = grid.raster_to_page();
    let bbox = |b: [u32; 4]| {
        let p = |x: u32, y: u32| to_page.apply(Point::<Raster>::new(f64::from(x), f64::from(y)));
        let (p0, p1) = (p(b[0], b[1]), p(b[2], b[3]));
        [
            p0.x.min(p1.x),
            p0.y.min(p1.y),
            p0.x.max(p1.x),
            p0.y.max(p1.y),
        ]
        .map(cpt)
    };
    let regions_out = a
        .regions
        .iter()
        .map(|f| {
            let r = regions.get(f.region).expect("assessed regions exist");
            RegionReport {
                id: f.region,
                state: match f.state {
                    confidence::RegionState::Candidate => RegionState::Candidate,
                    confidence::RegionState::Fragment => RegionState::Fragment,
                    confidence::RegionState::Merged => RegionState::Merged,
                    confidence::RegionState::Ink => RegionState::Ink,
                },
                kind: match f.kind {
                    confidence::RegionKind::Room => RegionKind::Room,
                    confidence::RegionKind::Stair => RegionKind::Stair,
                    confidence::RegionKind::Furniture => RegionKind::Furniture,
                    confidence::RegionKind::Strip => RegionKind::Strip,
                    confidence::RegionKind::Wall => RegionKind::Wall,
                    confidence::RegionKind::Symbol => RegionKind::Symbol,
                },
                parent: r.parent,
                area_pt2: cpt(f.area_pt2),
                bbox_pt: bbox(r.bbox),
                anchor_pt: [cpt(f.anchor.x), cpt(f.anchor.y)],
                inscribed_pt: cpt(f.inscribed_pt),
                bbox_fill: (f.bbox_fill * 1000.0).round() / 1000.0,
                descendants: f.descendants,
                words: f.words.clone(),
                proposals: f.proposals,
            }
        })
        .collect();
    let proposals = a
        .proposals
        .iter()
        .map(|p| ProposalReport {
            region: p.region,
            // Full precision: a rounded barrier could rasterize differently
            // when passed back (Codex 2E review).
            barrier: [p.from.x, p.from.y, p.to.x, p.to.y],
            width_pt: cpt(p.width_pt),
            sides_pt2: p.sides_pt2.map(cpt),
            open: p.open,
        })
        .collect();
    AnalysisReport {
        revision,
        page,
        dpi: grid.dpi,
        width: grid.width,
        height: grid.height,
        algorithm: algorithm.into(),
        parameters: parameters.into(),
        assessment: format!(
            "{}:{}",
            confidence::CONFIDENCE_VERSION,
            ConfidenceProfile::DEFAULT.canonical()
        ),
        // Canonical geometry (direction-independent, sorted, deduplicated,
        // full precision): equal identities report equal barriers.
        barriers: planpaint_domain::barrier_geometry(barriers),
        regions: regions_out,
        proposals,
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

/// Searches well-known locations for `pdfium.dll`:
/// 1. Next to the running executable.
/// 2. `%LOCALAPPDATA%\planpaint-dev\pdfium\<version>\bin\pdfium.dll`.
fn find_pdfium_dll() -> Option<PathBuf> {
    let next_to_exe = std::env::current_exe().ok()?.with_file_name("pdfium.dll");
    if next_to_exe.is_file() {
        return Some(next_to_exe);
    }
    #[cfg(windows)]
    {
        let app_local = std::env::var_os("LOCALAPPDATA")?;
        let pdfium_dir = PathBuf::from(app_local)
            .join("planpaint-dev")
            .join("pdfium");
        let mut best: Option<PathBuf> = None;
        for entry in std::fs::read_dir(&pdfium_dir).ok()?.flatten() {
            let candidate = entry.path().join("bin").join("pdfium.dll");
            if candidate.is_file() {
                best = Some(candidate);
            }
        }
        best
    }
    #[cfg(not(windows))]
    None
}
