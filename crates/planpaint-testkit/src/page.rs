//! Page setup and the transform between canonical page space and PDF user space.
//!
//! Drawing styles affect PDF appearance only. Ground truth uses canonical geometry.

use crate::geometry::PagePoint;

/// Page rotation as written to `/Rotate` (clockwise, in degrees).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];

    pub fn degrees(self) -> u32 {
        match self {
            Rotation::R0 => 0,
            Rotation::R90 => 90,
            Rotation::R180 => 180,
            Rotation::R270 => 270,
        }
    }

    /// True for 90 and 270 degrees, where displayed width and height swap.
    pub fn is_quarter_turn(self) -> bool {
        matches!(self, Rotation::R90 | Rotation::R270)
    }
}

/// Visibility of the optional-content group (CAD layer) that holds furniture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerVisibility {
    Visible,
    Hidden,
}

/// PDF stroke appearance in canonical page space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen {
    /// DeviceRGB components in the inclusive range 0..=1.
    pub rgb: [f64; 3],
    /// Stroke width in canonical points.
    pub width_pt: f64,
}

impl Pen {
    pub const fn new(rgb: [f64; 3], width_pt: f64) -> Self {
        Self { rgb, width_pt }
    }

    fn validate(self) -> Result<(), String> {
        if !self.rgb.iter().all(|v| (0.0..=1.0).contains(v)) {
            return Err("pen RGB components must be finite and in 0..=1".into());
        }
        // The PDF writer rounds to four decimal places. Avoid emitting 0 w,
        // which has device-dependent hairline semantics.
        if !self.width_pt.is_finite() || self.width_pt < 0.0001 {
            return Err("pen width must be finite and at least 0.0001 pt".into());
        }
        Ok(())
    }
}

/// A point in PDF user space (unrotated page, origin bottom-left, y-up, user units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UserPoint {
    pub x: f64,
    pub y: f64,
}

/// A rectangle in PDF user space, as written to `/MediaBox` or `/CropBox`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl PdfBox {
    pub fn to_array(self) -> [f64; 4] {
        [self.x0, self.y0, self.x1, self.y1]
    }
}

/// 2D affine transform in PDF `cm` order: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    pub fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    pub fn inverse(&self) -> Option<Affine> {
        let det = self.determinant();
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let a = self.d / det;
        let b = -self.b / det;
        let c = -self.c / det;
        let d = self.a / det;
        Some(Affine {
            a,
            b,
            c,
            d,
            e: -(a * self.e + c * self.f),
            f: -(b * self.e + d * self.f),
        })
    }
}

/// How a synthetic page is written to PDF. The drawing itself is always defined in
/// canonical page space, so every variant of a scene has the same ground truth.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSetup {
    /// Displayed page width in canonical units (points × UserUnit).
    pub width_pt: f64,
    /// Displayed page height in canonical units (points × UserUnit).
    pub height_pt: f64,
    pub rotation: Rotation,
    /// PDF `/UserUnit` (1.0 = default, omitted from the file).
    pub user_unit: f64,
    /// Margin (user units) by which the MediaBox extends beyond the CropBox.
    /// 0.0 means CropBox = MediaBox. A non-zero margin also offsets the CropBox origin.
    pub crop_margin: f64,
    /// Draw an opaque white rectangle over the whole page before the drawing,
    /// as many CAD exports do.
    pub white_background: bool,
    /// Put furniture into an optional-content group with this default visibility.
    pub furniture_layer: Option<LayerVisibility>,
    /// Empty preserves solid black wall fills. Otherwise stroke wall polygons
    /// using these pens cyclically in scene order, leaving their interiors empty.
    pub wall_pens: Vec<Pen>,
    /// Override the stroke of hatches, furniture and door swings.
    /// None preserves their original black strokes and individual widths.
    pub line_pen: Option<Pen>,
}

impl PageSetup {
    /// ISO A3 landscape, no rotation, no crop margin, UserUnit 1.
    pub fn a3_landscape() -> Self {
        Self {
            width_pt: mm_to_pt(420.0),
            height_pt: mm_to_pt(297.0),
            rotation: Rotation::R0,
            user_unit: 1.0,
            crop_margin: 0.0,
            white_background: false,
            furniture_layer: None,
            wall_pens: Vec::new(),
            line_pen: None,
        }
    }

    /// Size of the unrotated CropBox in user units.
    fn unrotated_size_user(&self) -> (f64, f64) {
        let w = self.width_pt / self.user_unit;
        let h = self.height_pt / self.user_unit;
        if self.rotation.is_quarter_turn() {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// CropBox in user space. Its origin is deliberately not (0, 0) when a margin is set.
    pub fn crop_box(&self) -> PdfBox {
        let m = self.crop_margin;
        let (w, h) = self.unrotated_size_user();
        PdfBox {
            x0: m,
            y0: 2.0 * m,
            x1: m + w,
            y1: 2.0 * m + h,
        }
    }

    /// MediaBox in user space (asymmetric margins: m left/right, 2m bottom, m top).
    pub fn media_box(&self) -> PdfBox {
        let m = self.crop_margin;
        let (w, h) = self.unrotated_size_user();
        PdfBox {
            x0: 0.0,
            y0: 0.0,
            x1: w + 2.0 * m,
            y1: h + 3.0 * m,
        }
    }

    /// Transform from canonical page space to PDF user space.
    ///
    /// Derivation: `/Rotate` turns the page clockwise for display, so the displayed
    /// top-left corner is the CropBox corner at (x0,y1) for 0°, (x0,y0) for 90°,
    /// (x1,y0) for 180°, and (x1,y1) for 270°.
    pub fn canonical_to_user(&self) -> Affine {
        let k = 1.0 / self.user_unit;
        let cb = self.crop_box();
        match self.rotation {
            Rotation::R0 => Affine {
                a: k,
                b: 0.0,
                c: 0.0,
                d: -k,
                e: cb.x0,
                f: cb.y1,
            },
            Rotation::R90 => Affine {
                a: 0.0,
                b: k,
                c: k,
                d: 0.0,
                e: cb.x0,
                f: cb.y0,
            },
            Rotation::R180 => Affine {
                a: -k,
                b: 0.0,
                c: 0.0,
                d: k,
                e: cb.x1,
                f: cb.y0,
            },
            Rotation::R270 => Affine {
                a: 0.0,
                b: -k,
                c: -k,
                d: 0.0,
                e: cb.x1,
                f: cb.y1,
            },
        }
    }

    pub fn to_user(&self, p: PagePoint) -> UserPoint {
        let (x, y) = self.canonical_to_user().apply(p.x, p.y);
        UserPoint { x, y }
    }

    pub fn to_page(&self, p: UserPoint) -> PagePoint {
        let inv = self
            .canonical_to_user()
            .inverse()
            .expect("validated page setup has an invertible transform");
        let (x, y) = inv.apply(p.x, p.y);
        PagePoint::new(x, y)
    }

    pub fn validate(&self) -> Result<(), String> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if !positive(self.width_pt) || !positive(self.height_pt) {
            return Err("page width and height must be finite and positive".into());
        }
        if !positive(self.user_unit) {
            return Err("UserUnit must be finite and positive".into());
        }
        if !self.crop_margin.is_finite() || self.crop_margin < 0.0 {
            return Err("crop margin must be finite and non-negative".into());
        }
        for pen in self.wall_pens.iter().chain(self.line_pen.iter()) {
            pen.validate()?;
        }
        Ok(())
    }
}

/// Millimetres to PDF points.
pub fn mm_to_pt(mm: f64) -> f64 {
    mm * 72.0 / 25.4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setups() -> Vec<PageSetup> {
        let mut out = Vec::new();
        for rotation in Rotation::ALL {
            for user_unit in [1.0, 2.0] {
                for crop_margin in [0.0, 36.0] {
                    out.push(PageSetup {
                        rotation,
                        user_unit,
                        crop_margin,
                        ..PageSetup::a3_landscape()
                    });
                }
            }
        }
        out
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn canonical_page_maps_exactly_onto_crop_box() {
        for s in setups() {
            let cb = s.crop_box();
            let corners = [
                PagePoint::new(0.0, 0.0),
                PagePoint::new(s.width_pt, 0.0),
                PagePoint::new(s.width_pt, s.height_pt),
                PagePoint::new(0.0, s.height_pt),
            ];
            for c in corners {
                let u = s.to_user(c);
                let on_x = close(u.x, cb.x0) || close(u.x, cb.x1);
                let on_y = close(u.y, cb.y0) || close(u.y, cb.y1);
                assert!(
                    on_x && on_y,
                    "{s:?}: corner {c:?} -> {u:?} not a CropBox corner"
                );
            }
        }
    }

    #[test]
    fn displayed_top_left_matches_clockwise_rotate_convention() {
        for s in setups() {
            let cb = s.crop_box();
            let expected = match s.rotation {
                Rotation::R0 => (cb.x0, cb.y1),
                Rotation::R90 => (cb.x0, cb.y0),
                Rotation::R180 => (cb.x1, cb.y0),
                Rotation::R270 => (cb.x1, cb.y1),
            };
            let u = s.to_user(PagePoint::new(0.0, 0.0));
            assert!(close(u.x, expected.0) && close(u.y, expected.1), "{s:?}");
        }
    }

    #[test]
    fn transform_round_trips_and_flips_orientation() {
        for s in setups() {
            let m = s.canonical_to_user();
            // y-down canonical space to y-up user space is always a reflection.
            assert!(m.determinant() < 0.0, "{s:?}");
            for p in [PagePoint::new(12.5, 300.25), PagePoint::new(1000.0, 7.0)] {
                let back = s.to_page(s.to_user(p));
                assert!(
                    close(back.x, p.x) && close(back.y, p.y),
                    "{s:?}: {p:?} -> {back:?}"
                );
            }
        }
    }

    #[test]
    fn user_unit_scales_user_space_not_canonical_space() {
        let s1 = PageSetup::a3_landscape();
        let s2 = PageSetup {
            user_unit: 2.0,
            ..PageSetup::a3_landscape()
        };
        let w1 = s1.crop_box().x1 - s1.crop_box().x0;
        let w2 = s2.crop_box().x1 - s2.crop_box().x0;
        assert!(close(w1, 2.0 * w2));
    }

    #[test]
    fn quarter_turn_swaps_unrotated_box() {
        let s = PageSetup {
            rotation: Rotation::R90,
            ..PageSetup::a3_landscape()
        };
        let cb = s.crop_box();
        assert!(close(cb.x1 - cb.x0, s.height_pt));
        assert!(close(cb.y1 - cb.y0, s.width_pt));
    }
}
