//! Page rendering with explicit layout, cancellation and a derived cache.

use planpaint_domain::{
    GeometryError, Layout, PageGeometry, RenderIdentity, RenderProfile, Sha256, Window,
};
use planpaint_raster::{Gray8, RasterError};
use std::fmt;

/// A single open document. All page indices are zero-based.
pub trait PageRenderer {
    type Error: std::error::Error + 'static;

    /// Include renderer build, binding version and platform.
    fn renderer_id(&self) -> String;

    fn page_count(&self) -> Result<usize, Self::Error>;

    fn geometry(&self, page: usize) -> Result<PageGeometry, Self::Error>;

    fn render_window(&self, page: usize, dpi: f64, window: Window) -> Result<Gray8, Self::Error>;

    /// Peak simultaneous pixel buffers for one render_window call.
    /// The default is a renderer producing Gray8 directly.
    fn window_bytes_per_pixel(&self) -> u32 {
        1
    }
}

/// Derived data. Implementations must verify decoded dimensions against
/// the identity and treat structurally corrupt entries as misses.
pub trait RenderCache {
    type Error: std::error::Error + 'static;

    fn get(&self, key: &RenderIdentity) -> Result<Option<Gray8>, Self::Error>;

    fn put(&mut self, key: &RenderIdentity, image: &Gray8) -> Result<(), Self::Error>;
}

#[derive(Debug)]
pub enum RenderError<R, C> {
    Renderer(R),
    Cache(C),
    Geometry(GeometryError),
    Raster(RasterError),
    PageOutOfRange {
        page: usize,
        count: usize,
    },
    BudgetExceeded {
        layout: Layout,
        required: u64,
        budget: u64,
    },
    Cancelled,
}

impl<R: fmt::Display, C: fmt::Display> fmt::Display for RenderError<R, C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Renderer(e) => write!(f, "page renderer failed: {e}"),
            Self::Cache(e) => write!(f, "render cache failed: {e}"),
            Self::Geometry(e) => write!(f, "invalid render geometry: {e}"),
            Self::Raster(e) => write!(f, "raster operation failed: {e}"),
            Self::PageOutOfRange { page, count } => {
                write!(f, "page index {page} out of range for {count} pages")
            }
            Self::BudgetExceeded {
                layout,
                required,
                budget,
            } => write!(
                f,
                "{layout:?} needs {required} bytes per render window, \
                 budget is {budget} bytes. Select a smaller tiled core or raise the budget."
            ),
            Self::Cancelled => write!(f, "page rendering cancelled"),
        }
    }
}

impl<R, C> std::error::Error for RenderError<R, C>
where
    R: std::error::Error + 'static,
    C: std::error::Error + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Renderer(e) => Some(e),
            Self::Cache(e) => Some(e),
            Self::Geometry(e) => Some(e),
            Self::Raster(e) => Some(e),
            _ => None,
        }
    }
}

/// Render a complete Gray8 page, or return the matching cached page.
///
/// `source_sha` must identify the bytes opened by `renderer`.
///
/// The budget covers one in-flight renderer window. Tiled rendering also
/// owns the final width × height byte destination. Renderer document state
/// and internal library allocations are outside this budget.
///
/// A cache hit needs no render window. Cancellation is cooperative and is
/// checked before dispatch, after native calls and before publication.
pub fn render_page<R: PageRenderer, C: RenderCache>(
    renderer: &R,
    cache: &mut C,
    source_sha: Sha256,
    page: usize,
    profile: RenderProfile,
    memory_budget_bytes: u64,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Gray8, RenderError<R::Error, C::Error>> {
    let mut check = || {
        if cancelled() {
            Err(RenderError::Cancelled)
        } else {
            Ok(())
        }
    };

    check()?;
    let count = renderer.page_count().map_err(RenderError::Renderer)?;
    if page >= count {
        return Err(RenderError::PageOutOfRange { page, count });
    }

    check()?;
    let geometry = renderer.geometry(page).map_err(RenderError::Renderer)?;
    let key = RenderIdentity::new(renderer.renderer_id(), source_sha, page, geometry, profile)
        .map_err(RenderError::Geometry)?;

    let grid = key.canvas();

    // Gray8 supports at most u32::MAX pixels, including stitched outputs.
    let pixels = u64::from(grid.width) * u64::from(grid.height);
    if pixels > u64::from(u32::MAX) {
        return Err(RenderError::Raster(RasterError::SizeOverflow));
    }

    check()?;
    if let Some(image) = cache.get(&key).map_err(RenderError::Cache)? {
        check()?;
        if (image.width(), image.height()) == (grid.width, grid.height) {
            return Ok(image);
        }
    }

    let (width, height) = match profile.layout() {
        Layout::Whole => (grid.width, grid.height),
        Layout::Tiled { core } => (core.min(grid.width), core.min(grid.height)),
    };
    let required =
        u64::from(width) * u64::from(height) * u64::from(renderer.window_bytes_per_pixel().max(1));

    if required > memory_budget_bytes {
        return Err(RenderError::BudgetExceeded {
            layout: profile.layout(),
            required,
            budget: memory_budget_bytes,
        });
    }

    check()?;

    let image = match profile.layout() {
        Layout::Whole => {
            let window = Window {
                x0: 0,
                y0: 0,
                width: grid.width,
                height: grid.height,
            };
            let image = renderer
                .render_window(page, profile.dpi(), window)
                .map_err(RenderError::Renderer)?;
            check()?;
            if (image.width(), image.height()) != (grid.width, grid.height) {
                return Err(RenderError::Raster(RasterError::TileSizeMismatch));
            }
            image
        }
        Layout::Tiled { core } => {
            let mut output =
                Gray8::filled(grid.width, grid.height, 255).map_err(RenderError::Raster)?;

            // Generate windows lazily. Window::grid allocates a Vec of
            // every window, which can exceed the budget for small cores.
            for y0 in (0..grid.height).step_by(core as usize) {
                for x0 in (0..grid.width).step_by(core as usize) {
                    check()?;
                    let window = Window {
                        x0,
                        y0,
                        width: core.min(grid.width - x0),
                        height: core.min(grid.height - y0),
                    };
                    let tile = renderer
                        .render_window(page, profile.dpi(), window)
                        .map_err(RenderError::Renderer)?;
                    check()?;
                    output
                        .paste_window(window, &tile)
                        .map_err(RenderError::Raster)?;
                }
            }
            output
        }
    };

    check()?;
    cache.put(&key, &image).map_err(RenderError::Cache)?;
    Ok(image)
}
