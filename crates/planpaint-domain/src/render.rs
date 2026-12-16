//! Validated render settings and deterministic render identity (ADR 0003).

use crate::{GeometryError, PageGeometry, RasterGrid, Sha256, Window};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Whole,
    /// Square cores, clipped at canvas edges, origin (0, 0), no halo.
    Tiled {
        core: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    InvalidDpi,
    ZeroCore,
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDpi => write!(f, "DPI must be finite and positive"),
            Self::ZeroCore => write!(f, "tile core must be positive"),
        }
    }
}

impl std::error::Error for ProfileError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderProfile {
    dpi: f64,
    layout: Layout,
}

impl RenderProfile {
    pub fn new(dpi: f64, layout: Layout) -> Result<Self, ProfileError> {
        if !dpi.is_finite() || dpi <= 0.0 {
            return Err(ProfileError::InvalidDpi);
        }
        if matches!(layout, Layout::Tiled { core: 0 }) {
            return Err(ProfileError::ZeroCore);
        }
        Ok(Self { dpi, layout })
    }

    pub fn dpi(self) -> f64 {
        self.dpi
    }

    pub fn layout(self) -> Layout {
        self.layout
    }
}

/// Complete identity of a decoded page render. The canvas is derived from
/// the geometry and profile, so callers cannot supply inconsistent sizes.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderIdentity {
    renderer: String,
    source: Sha256,
    page: usize,
    geometry: PageGeometry,
    profile: RenderProfile,
    canvas: RasterGrid,
}

impl RenderIdentity {
    pub fn new(
        renderer: String,
        source: Sha256,
        page: usize,
        geometry: PageGeometry,
        profile: RenderProfile,
    ) -> Result<Self, GeometryError> {
        let canvas = RasterGrid::for_page(&geometry, profile.dpi())?;
        Ok(Self {
            renderer,
            source,
            page,
            geometry,
            profile,
            canvas,
        })
    }

    pub fn canvas(&self) -> RasterGrid {
        self.canvas
    }

    pub fn profile(&self) -> RenderProfile {
        self.profile
    }

    /// Canonical encoding v1. The cache filename stem is the lowercase
    /// hexadecimal SHA-256 of these bytes.
    ///
    /// In order, without padding:
    /// - Literal PREFIX below, including both NUL bytes.
    /// - Renderer UTF-8 byte length (u64), then its bytes.
    /// - Raw source SHA-256 (32 bytes), zero-based page (u64).
    /// - MediaBox and effective CropBox, each left/bottom/right/top (f64).
    /// - Clockwise quarter turns (u8), UserUnit and DPI (f64).
    /// - Canvas width and height (u32).
    /// - Displayed-to-raster matrix [a,b,c,d,e,f] at origin (six f64).
    /// - Layout tag (u8) and square core (u32): whole (0,0), tiled (1,core).
    ///
    /// Numeric fields use little endian. Floating-point fields use IEEE 754
    /// binary64 with negative zero canonicalized to positive zero.
    /// Tile translations derive from the grid and integer tile origin.
    /// Bump the version when fixed render semantics or encoding change.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        const PREFIX: &[u8] =
            b"planpaint/render/1\0white|flags=0|ocg=default|gray8|origin=0,0|halo=0\0";

        fn number(out: &mut Vec<u8>, value: f64) {
            let value = if value == 0.0 { 0.0 } else { value };
            out.extend_from_slice(&value.to_le_bytes());
        }

        let mut out = Vec::with_capacity(272 + self.renderer.len());
        out.extend_from_slice(PREFIX);
        out.extend_from_slice(&(self.renderer.len() as u64).to_le_bytes());
        out.extend_from_slice(self.renderer.as_bytes());
        out.extend_from_slice(&self.source.0);
        out.extend_from_slice(&(self.page as u64).to_le_bytes());

        let g = self.geometry;
        for rect in [g.media_box, g.crop_box] {
            for value in [rect.left, rect.bottom, rect.right, rect.top] {
                number(&mut out, value);
            }
        }
        out.push(g.rotation.quarter_turns());
        number(&mut out, g.user_unit);
        number(&mut out, self.profile.dpi());

        let grid = self.canvas;
        out.extend_from_slice(&grid.width.to_le_bytes());
        out.extend_from_slice(&grid.height.to_le_bytes());

        let whole = Window {
            x0: 0,
            y0: 0,
            width: grid.width,
            height: grid.height,
        };
        for value in whole.displayed_to_tile_matrix(&g, &grid) {
            number(&mut out, value);
        }

        let (tag, core) = match self.profile.layout() {
            Layout::Whole => (0, 0),
            Layout::Tiled { core } => (1, core),
        };
        out.push(tag);
        out.extend_from_slice(&core.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rotation, UserRect};

    #[test]
    fn rejects_invalid_profiles() {
        for dpi in [0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(
                RenderProfile::new(dpi, Layout::Whole),
                Err(ProfileError::InvalidDpi)
            );
        }
        assert_eq!(
            RenderProfile::new(72.0, Layout::Tiled { core: 0 }),
            Err(ProfileError::ZeroCore)
        );
    }

    #[test]
    fn identity_distinguishes_render_inputs() {
        let rect = UserRect::from_corners([0.0, 0.0, 300.0, 200.0]).unwrap();
        let g = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
        let profile = RenderProfile::new(72.0, Layout::Whole).unwrap();
        let base = RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, g, profile).unwrap();
        let bytes = base.canonical_bytes();
        assert_eq!(bytes, base.clone().canonical_bytes());

        let mut other = base.clone();
        other.renderer.push('2');
        assert_ne!(bytes, other.canonical_bytes());

        other = base.clone();
        other.source.0[0] = 1;
        assert_ne!(bytes, other.canonical_bytes());

        other = base.clone();
        other.page = 1;
        assert_ne!(bytes, other.canonical_bytes());

        other = base.clone();
        other.geometry.rotation = Rotation::R180;
        assert_ne!(bytes, other.canonical_bytes());

        let tiled = |core| {
            let p = RenderProfile::new(72.0, Layout::Tiled { core }).unwrap();
            RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, g, p)
                .unwrap()
                .canonical_bytes()
        };
        assert_ne!(bytes, tiled(256));
        assert_ne!(tiled(256), tiled(512));

        // Different DPI can round to exactly the same canvas.
        let p = RenderProfile::new(72.001, Layout::Whole).unwrap();
        let other = RenderIdentity::new("fake".into(), Sha256([0; 32]), 0, g, p).unwrap();
        assert_eq!(base.canvas.width, other.canvas.width);
        assert_eq!(base.canvas.height, other.canvas.height);
        assert_ne!(bytes, other.canonical_bytes());
    }
}
