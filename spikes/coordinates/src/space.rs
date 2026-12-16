//! Typed coordinate spaces. A point or transform carries its space as a type
//! parameter, so mixing spaces is a compile error:
//!
//! ```compile_fail
//! use spike_coordinates::space::{Page, Point, Raster};
//! let p: Point<Page> = Point::new(1.0, 2.0);
//! let r: Point<Raster> = p; // error: Page is not Raster
//! ```
//!
//! ```compile_fail
//! use spike_coordinates::space::{Affine, Page, PdfUser, Point, Raster};
//! let t: Affine<Page, PdfUser> = Affine::identity();
//! let r: Point<Raster> = Point::new(0.0, 0.0);
//! t.apply(r); // error: transform expects a Page point
//! ```

use std::fmt;
use std::marker::PhantomData;

/// Canonical page space (D-017): displayed page after `/Rotate`, CropBox-relative,
/// origin top-left, y down, units = PDF points × UserUnit.
pub enum Page {}
/// Continuous raster space of a full-page render: pixel (i, j) covers [i, i+1) × [j, j+1),
/// its centre is (i + 0.5, j + 0.5).
pub enum Raster {}
/// Raster space of one render window (tile): raster space shifted by the window origin.
pub enum Tile {}
/// PDF user space of the page (y up, units of 1/72 inch × UserUnit as written).
pub enum PdfUser {}

pub trait Space {
    const NAME: &'static str;
}
impl Space for Page {
    const NAME: &'static str = "page";
}
impl Space for Raster {
    const NAME: &'static str = "raster";
}
impl Space for Tile {
    const NAME: &'static str = "tile";
}
impl Space for PdfUser {
    const NAME: &'static str = "pdf-user";
}

pub struct Point<S> {
    pub x: f64,
    pub y: f64,
    _space: PhantomData<S>,
}

impl<S> Point<S> {
    pub const fn new(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            _space: PhantomData,
        }
    }
    pub fn distance(self, o: Self) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
}

impl<S> Clone for Point<S> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<S> Copy for Point<S> {}
impl<S> PartialEq for Point<S> {
    fn eq(&self, o: &Self) -> bool {
        self.x == o.x && self.y == o.y
    }
}
impl<S: Space> fmt::Debug for Point<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Point<{}>({}, {})", S::NAME, self.x, self.y)
    }
}

/// Affine map `From → To` in PDF `cm` order: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
pub struct Affine<From, To> {
    pub m: [f64; 6],
    _spaces: PhantomData<fn(From) -> To>,
}

impl<A, B> Clone for Affine<A, B> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<A, B> Copy for Affine<A, B> {}
impl<A: Space, B: Space> fmt::Debug for Affine<A, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Affine<{} → {}>{:?}", A::NAME, B::NAME, self.m)
    }
}

impl<A, B> Affine<A, B> {
    pub const fn new(m: [f64; 6]) -> Self {
        Self {
            m,
            _spaces: PhantomData,
        }
    }
    pub const fn identity() -> Self {
        Self::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
    }
    pub const fn scale_translate(sx: f64, sy: f64, tx: f64, ty: f64) -> Self {
        Self::new([sx, 0.0, 0.0, sy, tx, ty])
    }

    pub fn apply(&self, p: Point<A>) -> Point<B> {
        let [a, b, c, d, e, f] = self.m;
        Point::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }

    /// `self` first, then `next`.
    pub fn then<C>(&self, next: &Affine<B, C>) -> Affine<A, C> {
        let [a1, b1, c1, d1, e1, f1] = self.m;
        let [a2, b2, c2, d2, e2, f2] = next.m;
        Affine::new([
            a2 * a1 + c2 * b1,
            b2 * a1 + d2 * b1,
            a2 * c1 + c2 * d1,
            b2 * c1 + d2 * d1,
            a2 * e1 + c2 * f1 + e2,
            b2 * e1 + d2 * f1 + f2,
        ])
    }

    pub fn determinant(&self) -> f64 {
        self.m[0] * self.m[3] - self.m[1] * self.m[2]
    }

    pub fn inverse(&self) -> Option<Affine<B, A>> {
        let det = self.determinant();
        // Only an exactly singular or non-finite matrix is rejected: page transforms
        // legitimately have tiny determinants (UserUnit 1e-7 gives 1e-14).
        if !det.is_finite() || det == 0.0 {
            return None;
        }
        let [a, b, c, d, e, f] = self.m;
        Some(Affine::new([
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ]))
    }
}
