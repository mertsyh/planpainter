//! Materials and pattern settings (task 3.5, D-023, D-028).
//!
//! A material names a texture (a content-addressed project asset), the real
//! size of one texture tile, where the texture came from, and default
//! pattern settings comparable to an image editor's pattern overlay. Paints
//! may override the settings per region (task 3.6).

use crate::{Opacity, Rgb, Sha256};
use std::fmt;

/// Largest tile side, in metres.
pub const MAX_TILE_M: f64 = 1000.0;
/// Smallest tile side, in metres (1 mm).
pub const MIN_TILE_M: f64 = 0.001;
/// Scale percentage range.
pub const MIN_SCALE_PERCENT: f64 = 1.0;
pub const MAX_SCALE_PERCENT: f64 = 10_000.0;
/// Largest offset component, in metres.
pub const MAX_OFFSET_M: f64 = 100_000.0;
/// Most texture pixels (the store's import limit).
pub const MAX_TEXTURE_PIXELS: u64 = 25_000_000;
/// Longest origin URL and license text.
pub const MAX_URL_LEN: usize = 2048;
pub const MAX_LICENSE_LEN: usize = 200;

/// Who supplied a texture (D-028).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// Shipped with PlanPaint (task 3.7).
    Bundled,
    /// A file the user gave.
    User,
    /// A file an agent found and fetched itself.
    Agent,
}

impl SourceKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::User => "user",
            Self::Agent => "agent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "bundled" => Some(Self::Bundled),
            "user" => Some(Self::User),
            "agent" => Some(Self::Agent),
            _ => None,
        }
    }
}

/// Provenance of a texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialSource {
    pub kind: SourceKind,
    /// Where the file came from, if known (`http://` or `https://`).
    pub origin_url: Option<String>,
    /// The license as stated, or `unknown`.
    pub license: String,
}

/// Where a pattern's origin is pinned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// The page origin: neighbouring regions continue one pattern.
    Page,
    /// The top-left corner of each painted area's bounding box.
    Region,
    /// A chosen page point, canonical points.
    Point([f64; 2]),
}

/// How a pattern combines with the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    /// Texture × page (lines stay visible): the default.
    Multiply,
    /// The texture replaces the page inside the area; ink is drawn again on
    /// top so lines stay visible (task 3.6).
    Normal,
}

impl BlendMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Multiply => "multiply",
            Self::Normal => "normal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "multiply" => Some(Self::Multiply),
            "normal" => Some(Self::Normal),
            _ => None,
        }
    }
}

/// Pattern settings (D-028).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternSettings {
    /// On top of the physical tile size: 200 makes tiles twice as large.
    pub scale_percent: f64,
    /// Counter-clockwise on the page, degrees.
    pub rotation_degrees: f64,
    /// Shift of the pattern, metres.
    pub offset_m: [f64; 2],
    pub anchor: Anchor,
    pub opacity: Opacity,
    pub blend: BlendMode,
    /// Multiplied into the texture.
    pub tint: Option<Rgb>,
    /// For any random variation; equal seeds give equal output.
    pub seed: u64,
    /// Target tone (task Q3): the texture's mean colour is moved to this
    /// sRGB colour at composition while its local variation (grain,
    /// veining) is kept, scaled down only where it would clip.
    pub tone: Option<Rgb>,
    /// Grain along the long side (task Q3): the texture's width axis is
    /// turned to the long axis of the painted area; `rotation_degrees` is
    /// added on top.
    pub grain: bool,
}

impl Default for PatternSettings {
    fn default() -> Self {
        Self {
            scale_percent: 100.0,
            rotation_degrees: 0.0,
            offset_m: [0.0, 0.0],
            anchor: Anchor::Page,
            opacity: Opacity::FULL,
            blend: BlendMode::Multiply,
            tint: None,
            seed: 0,
            tone: None,
            grain: false,
        }
    }
}

/// A material: a validated definition.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Lower-case letters, digits and `-`, 1 to 64 characters.
    pub id: String,
    /// Free short label such as `wood` or `tile` (same characters as `id`).
    pub category: String,
    /// SHA-256 of the normalized texture (`assets/<sha>.png`).
    pub texture: Sha256,
    /// Texture size in pixels, as stored.
    pub texture_px: [u32; 2],
    /// Real width and height of one tile, metres.
    pub tile_size_m: [f64; 2],
    pub source: MaterialSource,
    pub defaults: PatternSettings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialError {
    Id,
    Category,
    TileSize,
    Url,
    License,
    Settings(&'static str),
}

impl fmt::Display for MaterialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id => f.write_str("material ids are 1 to 64 lower-case letters, digits or '-'"),
            Self::Category => {
                f.write_str("categories are 1 to 64 lower-case letters, digits or '-'")
            }
            Self::TileSize => f.write_str("tile sides must be between 1 mm and 1 km"),
            Self::Url => {
                f.write_str("origin URLs start with http:// or https://, at most 2048 characters")
            }
            Self::License => f.write_str("the license is 1 to 200 printable characters"),
            Self::Settings(m) => write!(f, "pattern settings: {m}"),
        }
    }
}

impl std::error::Error for MaterialError {}

/// Whether `s` is a slug: 1 to 64 of `a-z`, `0-9`, `-`.
pub fn is_slug(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl PatternSettings {
    pub fn validate(&self) -> Result<(), MaterialError> {
        let s = |m| Err(MaterialError::Settings(m));
        if !(self.scale_percent.is_finite()
            && (MIN_SCALE_PERCENT..=MAX_SCALE_PERCENT).contains(&self.scale_percent))
        {
            return s("scale must be 1 % to 10 000 %");
        }
        if !(self.rotation_degrees.is_finite() && self.rotation_degrees.abs() <= 360.0) {
            return s("rotation must be within ±360 degrees");
        }
        if !self
            .offset_m
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_OFFSET_M)
        {
            return s("offsets must be finite and at most 100 km");
        }
        if let Anchor::Point(p) = self.anchor
            && !p.iter().all(|v| v.is_finite() && v.abs() <= 1.0e7)
        {
            return s("the anchor point must be a finite page point");
        }
        Ok(())
    }
}

impl MaterialSource {
    pub fn validate(&self) -> Result<(), MaterialError> {
        if let Some(u) = &self.origin_url
            && (u.len() > MAX_URL_LEN
                || !(u.starts_with("https://") || u.starts_with("http://"))
                || u.chars().any(char::is_control))
        {
            return Err(MaterialError::Url);
        }
        let l = &self.license;
        if l.is_empty() || l.len() > MAX_LICENSE_LEN || l.chars().any(char::is_control) {
            return Err(MaterialError::License);
        }
        Ok(())
    }
}

impl Material {
    pub fn validate(&self) -> Result<(), MaterialError> {
        if !is_slug(&self.id) {
            return Err(MaterialError::Id);
        }
        if !is_slug(&self.category) {
            return Err(MaterialError::Category);
        }
        if !self
            .tile_size_m
            .iter()
            .all(|v| v.is_finite() && (MIN_TILE_M..=MAX_TILE_M).contains(v))
        {
            return Err(MaterialError::TileSize);
        }
        if self.texture_px.contains(&0)
            || u64::from(self.texture_px[0]) * u64::from(self.texture_px[1]) > MAX_TEXTURE_PIXELS
        {
            return Err(MaterialError::Settings(
                "texture size must be positive and at most 25 M pixels",
            ));
        }
        self.source.validate()?;
        self.defaults.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oak() -> Material {
        Material {
            id: "light-oak".into(),
            category: "wood".into(),
            texture: Sha256([7; 32]),
            texture_px: [512, 128],
            tile_size_m: [1.2, 0.2],
            source: MaterialSource {
                kind: SourceKind::Agent,
                origin_url: Some("https://example.com/oak.png".into()),
                license: "unknown".into(),
            },
            defaults: PatternSettings::default(),
        }
    }

    #[test]
    fn valid_material() {
        oak().validate().unwrap();
        assert!(is_slug("a") && is_slug("tile-60x60"));
        for bad in ["", "Oak", "oak_1", "ök", &"x".repeat(65)] {
            assert!(!is_slug(bad), "{bad}");
        }
    }

    #[test]
    fn invalid_materials() {
        type Case = (Box<dyn Fn(&mut Material)>, MaterialError);
        let cases: Vec<Case> = vec![
            (Box::new(|m| m.id = "Oak".into()), MaterialError::Id),
            (
                Box::new(|m| m.category = String::new()),
                MaterialError::Category,
            ),
            (
                Box::new(|m| m.tile_size_m = [0.0, 1.0]),
                MaterialError::TileSize,
            ),
            (
                Box::new(|m| m.tile_size_m = [f64::NAN, 1.0]),
                MaterialError::TileSize,
            ),
            (
                Box::new(|m| m.source.origin_url = Some("file:///c:/x".into())),
                MaterialError::Url,
            ),
            (
                Box::new(|m| m.source.license = String::new()),
                MaterialError::License,
            ),
            (
                Box::new(|m| m.source.license = "a\nb".into()),
                MaterialError::License,
            ),
        ];
        for (i, (f, want)) in cases.into_iter().enumerate() {
            let mut m = oak();
            f(&mut m);
            assert_eq!(m.validate(), Err(want), "case {i}");
        }
        for f in [
            |p: &mut PatternSettings| p.scale_percent = 0.5,
            |p: &mut PatternSettings| p.rotation_degrees = 400.0,
            |p: &mut PatternSettings| p.offset_m = [f64::INFINITY, 0.0],
            |p: &mut PatternSettings| p.anchor = Anchor::Point([f64::NAN, 0.0]),
        ] {
            let mut m = oak();
            f(&mut m.defaults);
            assert!(matches!(m.validate(), Err(MaterialError::Settings(_))));
        }
    }
}
