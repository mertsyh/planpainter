//! Page geometry: the PDF page attributes that define canonical page space, and the
//! transforms page ↔ PDF user space and page ↔ raster ↔ tile.

use crate::space::{Affine, Page, PdfUser, Point, Raster, Tile};
use std::fmt;

/// Normalized rectangle in PDF user space (`left < right`, `bottom < top`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UserRect {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

impl UserRect {
    /// From a PDF rectangle array in any corner order (ISO 32000-1 §7.9.5).
    pub fn from_corners(a: [f64; 4]) -> Result<Self, GeometryError> {
        if a.iter().any(|v| !v.is_finite()) {
            return Err(GeometryError::InvalidBox(a));
        }
        let r = Self {
            left: a[0].min(a[2]),
            bottom: a[1].min(a[3]),
            right: a[0].max(a[2]),
            top: a[1].max(a[3]),
        };
        if r.width() <= 0.0 || r.height() <= 0.0 {
            return Err(GeometryError::InvalidBox(a));
        }
        Ok(r)
    }
    pub fn width(&self) -> f64 {
        self.right - self.left
    }
    pub fn height(&self) -> f64 {
        self.top - self.bottom
    }
    pub fn intersect(&self, o: &Self) -> Option<Self> {
        let r = Self {
            left: self.left.max(o.left),
            bottom: self.bottom.max(o.bottom),
            right: self.right.min(o.right),
            top: self.top.min(o.top),
        };
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    }
}

/// Clockwise display rotation, as `/Rotate` (ISO 32000-1 Table 30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    /// Any multiple of 90, including negative values and values ≥ 360.
    pub fn from_degrees(deg: i64) -> Result<Self, GeometryError> {
        if deg % 90 != 0 {
            return Err(GeometryError::InvalidRotate(deg));
        }
        Ok(match deg.rem_euclid(360) {
            0 => Self::R0,
            90 => Self::R90,
            180 => Self::R180,
            _ => Self::R270,
        })
    }
    pub fn quarter_turns(self) -> u8 {
        match self {
            Self::R0 => 0,
            Self::R90 => 1,
            Self::R180 => 2,
            Self::R270 => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum GeometryError {
    InvalidBox([f64; 4]),
    MissingMediaBox,
    CropOutsideMedia,
    InvalidRotate(i64),
    InvalidUserUnit(f64),
    InvalidDpi(f64),
    Pdf(String),
}

impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBox(a) => write!(f, "invalid page box {a:?}"),
            Self::MissingMediaBox => write!(f, "page has no MediaBox (own or inherited)"),
            Self::CropOutsideMedia => write!(f, "CropBox does not overlap the MediaBox"),
            Self::InvalidRotate(d) => write!(f, "/Rotate {d} is not a multiple of 90"),
            Self::InvalidUserUnit(u) => write!(f, "/UserUnit {u} is not finite and positive"),
            Self::InvalidDpi(d) => write!(f, "DPI {d} is not finite and positive"),
            Self::Pdf(e) => write!(f, "PDF: {e}"),
        }
    }
}

impl std::error::Error for GeometryError {}

/// Everything that defines canonical page space for one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    pub media_box: UserRect,
    /// Effective CropBox: the CropBox (or MediaBox if absent) intersected with the MediaBox.
    pub crop_box: UserRect,
    pub rotation: Rotation,
    pub user_unit: f64,
}

impl PageGeometry {
    pub fn new(
        media_box: UserRect,
        crop_box: Option<UserRect>,
        rotation: Rotation,
        user_unit: f64,
    ) -> Result<Self, GeometryError> {
        if !(user_unit.is_finite() && user_unit > 0.0) {
            return Err(GeometryError::InvalidUserUnit(user_unit));
        }
        let crop_box = crop_box
            .unwrap_or(media_box)
            .intersect(&media_box)
            .ok_or(GeometryError::CropOutsideMedia)?;
        Ok(Self {
            media_box,
            crop_box,
            rotation,
            user_unit,
        })
    }

    /// Displayed size in canonical units (points × UserUnit).
    pub fn page_size(&self) -> (f64, f64) {
        let (w, h) = (self.crop_box.width(), self.crop_box.height());
        let u = self.user_unit;
        if self.rotation.quarter_turns().is_multiple_of(2) {
            (w * u, h * u)
        } else {
            (h * u, w * u)
        }
    }

    /// PDF user space → canonical page space.
    ///
    /// Derived by composition, independently of any lookup table:
    /// 1. flip to unrotated y-down space at the CropBox top-left, scaled by UserUnit;
    /// 2. apply one clockwise quarter turn per 90° of `/Rotate`. A clockwise turn of a
    ///    y-down image of height `h` maps (x, y) → (h − y, x).
    pub fn user_to_page(&self) -> Affine<PdfUser, Page> {
        let c = self.crop_box;
        let u = self.user_unit;
        let mut t: Affine<PdfUser, Page> = Affine::scale_translate(u, -u, -u * c.left, u * c.top);
        let (mut w, mut h) = (c.width() * u, c.height() * u);
        for _ in 0..self.rotation.quarter_turns() {
            let quarter: Affine<Page, Page> = Affine::new([0.0, 1.0, -1.0, 0.0, h, 0.0]);
            t = t.then(&quarter);
            (w, h) = (h, w);
        }
        let _ = w;
        t
    }

    pub fn page_to_user(&self) -> Affine<Page, PdfUser> {
        self.user_to_page()
            .inverse()
            .expect("validated geometry has a non-singular transform")
    }
}

/// A full-page raster at a given resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterGrid {
    pub dpi: f64,
    pub width: u32,
    pub height: u32,
}

impl RasterGrid {
    /// Canvas size = round(page size × dpi / 72). The canvas may extend or fall short of
    /// the page edge by < 0.5 px; the scale is never adjusted to fit (0.4 R3).
    pub fn for_page(g: &PageGeometry, dpi: f64) -> Result<Self, GeometryError> {
        if !(dpi.is_finite() && dpi > 0.0) {
            return Err(GeometryError::InvalidDpi(dpi));
        }
        let (w, h) = g.page_size();
        let s = dpi / 72.0;
        let px = |v: f64| -> Result<u32, GeometryError> {
            let n = (v * s).round();
            if n >= 1.0 && n <= f64::from(u32::MAX) {
                Ok(n as u32)
            } else {
                Err(GeometryError::InvalidDpi(dpi))
            }
        };
        Ok(Self {
            dpi,
            width: px(w)?,
            height: px(h)?,
        })
    }

    pub fn scale(&self) -> f64 {
        self.dpi / 72.0
    }

    pub fn page_to_raster(&self) -> Affine<Page, Raster> {
        let s = self.scale();
        Affine::scale_translate(s, s, 0.0, 0.0)
    }

    pub fn raster_to_page(&self) -> Affine<Raster, Page> {
        let k = 72.0 / self.dpi;
        Affine::scale_translate(k, k, 0.0, 0.0)
    }

    /// Page-space position of the centre of pixel (i, j).
    pub fn pixel_centre(&self, i: u32, j: u32) -> Point<Page> {
        self.raster_to_page()
            .apply(Point::new(f64::from(i) + 0.5, f64::from(j) + 0.5))
    }

    /// The pixel whose half-open square contains `p`, if it lies on the canvas.
    pub fn pixel_at(&self, p: Point<Page>) -> Option<(u32, u32)> {
        let r = self.page_to_raster().apply(p);
        let (i, j) = (r.x.floor(), r.y.floor());
        (i >= 0.0 && j >= 0.0 && i < f64::from(self.width) && j < f64::from(self.height))
            .then_some((i as u32, j as u32))
    }
}

/// A render window (tile) on a raster grid. Tiles share the grid's single global
/// transform; only the integer origin differs (CX-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub x0: u32,
    pub y0: u32,
    pub width: u32,
    pub height: u32,
}

impl Window {
    pub fn raster_to_tile(&self) -> Affine<Raster, Tile> {
        Affine::scale_translate(1.0, 1.0, -f64::from(self.x0), -f64::from(self.y0))
    }

    /// Windows of at most `core`×`core` pixels covering the grid, row-major.
    pub fn grid(grid: &RasterGrid, core: u32) -> Vec<Window> {
        let core = core.max(1);
        let mut out = Vec::new();
        for y0 in (0..grid.height).step_by(core as usize) {
            for x0 in (0..grid.width).step_by(core as usize) {
                out.push(Window {
                    x0,
                    y0,
                    width: core.min(grid.width - x0),
                    height: core.min(grid.height - y0),
                });
            }
        }
        out
    }

    /// Matrix from a renderer's *displayed* page space to this window's pixels:
    /// points, y down, origin at the displayed top-left, **UserUnit not applied**
    /// (PDFium ignores `/UserUnit`, spike 0.4 R2). The PDF adapter passes it to
    /// `FPDF_RenderPageBitmapWithMatrix`; k = UserUnit · dpi / 72.
    pub fn displayed_to_tile_matrix(&self, g: &PageGeometry, grid: &RasterGrid) -> [f64; 6] {
        let k = g.user_unit * grid.scale();
        [k, 0.0, 0.0, k, -f64::from(self.x0), -f64::from(self.y0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_normalizes() {
        assert_eq!(Rotation::from_degrees(-90), Ok(Rotation::R270));
        assert_eq!(Rotation::from_degrees(450), Ok(Rotation::R90));
        assert_eq!(Rotation::from_degrees(-360), Ok(Rotation::R0));
        assert_eq!(
            Rotation::from_degrees(45),
            Err(GeometryError::InvalidRotate(45))
        );
    }

    #[test]
    fn boxes_normalize_and_intersect() {
        let r = UserRect::from_corners([100.0, 50.0, 0.0, 0.0]).unwrap();
        assert_eq!((r.left, r.bottom, r.right, r.top), (0.0, 0.0, 100.0, 50.0));
        assert!(UserRect::from_corners([0.0, 0.0, 0.0, 10.0]).is_err());
        let m = UserRect::from_corners([0.0, 0.0, 100.0, 100.0]).unwrap();
        let c = UserRect::from_corners([50.0, -20.0, 150.0, 60.0]).unwrap();
        let g = PageGeometry::new(m, Some(c), Rotation::R0, 1.0).unwrap();
        assert_eq!(
            g.crop_box,
            UserRect::from_corners([50.0, 0.0, 100.0, 60.0]).unwrap()
        );
        let far = UserRect::from_corners([200.0, 200.0, 300.0, 300.0]).unwrap();
        assert_eq!(
            PageGeometry::new(m, Some(far), Rotation::R0, 1.0),
            Err(GeometryError::CropOutsideMedia)
        );
        assert!(PageGeometry::new(m, None, Rotation::R0, 0.0).is_err());
    }

    #[test]
    fn displayed_corners_follow_clockwise_rotate() {
        let m = UserRect::from_corners([10.0, 20.0, 110.0, 70.0]).unwrap();
        // Expected PDF corner at the displayed top-left for each rotation.
        let cases = [
            (Rotation::R0, (10.0, 70.0)),
            (Rotation::R90, (10.0, 20.0)),
            (Rotation::R180, (110.0, 20.0)),
            (Rotation::R270, (110.0, 70.0)),
        ];
        for (rot, (x, y)) in cases {
            let g = PageGeometry::new(m, None, rot, 1.0).unwrap();
            let p = g.page_to_user().apply(Point::new(0.0, 0.0));
            assert!(
                (p.x - x).abs() < 1e-12 && (p.y - y).abs() < 1e-12,
                "{rot:?}: {p:?}"
            );
            let (w, h) = g.page_size();
            let far = g.page_to_user().apply(Point::new(w, h));
            assert!(
                (far.x - (120.0 - x)).abs() < 1e-12 && (far.y - (90.0 - y)).abs() < 1e-12,
                "{rot:?}: {far:?}"
            );
        }
    }

    #[test]
    fn pixel_centres_and_lookup() {
        let m = UserRect::from_corners([0.0, 0.0, 72.0, 36.0]).unwrap();
        let g = PageGeometry::new(m, None, Rotation::R0, 1.0).unwrap();
        let grid = RasterGrid::for_page(&g, 144.0).unwrap();
        assert_eq!((grid.width, grid.height), (144, 72));
        let c = grid.pixel_centre(0, 0);
        assert_eq!((c.x, c.y), (0.25, 0.25));
        assert_eq!(grid.pixel_at(Point::new(0.4999, 0.0)), Some((0, 0)));
        assert_eq!(grid.pixel_at(Point::new(0.5, 0.0)), Some((1, 0)));
        assert_eq!(grid.pixel_at(Point::new(72.0, 0.0)), None);
        assert_eq!(grid.pixel_at(Point::new(-0.01, 0.0)), None);
    }

    #[test]
    fn windows_cover_grid_exactly_once() {
        let grid = RasterGrid {
            dpi: 72.0,
            width: 1001,
            height: 517,
        };
        let mut hits = vec![0u8; (grid.width * grid.height) as usize];
        for w in Window::grid(&grid, 256) {
            for y in w.y0..w.y0 + w.height {
                for x in w.x0..w.x0 + w.width {
                    hits[(y * grid.width + x) as usize] += 1;
                }
            }
        }
        assert!(hits.iter().all(|&h| h == 1));
    }
}
