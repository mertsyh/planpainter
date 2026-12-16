//! Development-only test kit for PlanPaint (Phase 0, task 0.3).
//!
//! Generates synthetic architectural plan PDFs from code, together with exact ground
//! truth (room polygons, label maps) in canonical page space. Fixtures are generated
//! at test time, so they are reproducible and free of licensing questions.
//!
//! This crate is not part of the engine. Its coordinate code is a prototype of D-017
//! and will move into the engine crates once the convention is confirmed (task 0.5).

pub mod fixtures;
pub mod geometry;
pub mod metrics;
pub mod page;
pub mod pdf;
pub mod raster;
pub mod scene;
pub mod truth;

use std::fmt;
use std::path::{Path, PathBuf};

pub use fixtures::{FixtureSpec, catalog};
pub use raster::LabelMap;
pub use truth::GroundTruth;

#[derive(Debug)]
pub enum TestkitError {
    InvalidScene {
        fixture: String,
        reason: String,
    },
    Raster(String),
    Png(png::EncodingError),
    Json(serde_json::Error),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for TestkitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScene { fixture, reason } => {
                write!(f, "fixture {fixture:?} has an invalid scene: {reason}")
            }
            Self::Raster(reason) => write!(f, "cannot rasterize ground truth: {reason}"),
            Self::Png(e) => write!(f, "PNG encoding failed: {e}"),
            Self::Json(e) => write!(f, "JSON serialization failed: {e}"),
            Self::Io { path, source } => write!(f, "cannot write {}: {source}", path.display()),
        }
    }
}

impl std::error::Error for TestkitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Png(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A generated fixture held in memory.
#[derive(Clone, Debug)]
pub struct GeneratedFixture {
    pub name: String,
    pub pdf: Vec<u8>,
    pub truth: GroundTruth,
    pub label_maps: Vec<LabelMap>,
}

/// Generate one fixture with ground-truth label maps at the given resolutions.
pub fn generate(spec: &FixtureSpec, dpis: &[u32]) -> Result<GeneratedFixture, TestkitError> {
    spec.scene
        .validate()
        .map_err(|reason| TestkitError::InvalidScene {
            fixture: spec.name.to_string(),
            reason,
        })?;
    let label_maps = dpis
        .iter()
        .map(|&dpi| raster::rasterize(&spec.scene, dpi))
        .collect::<Result<Vec<_>, _>>()
        .map_err(TestkitError::Raster)?;
    Ok(GeneratedFixture {
        name: spec.name.to_string(),
        pdf: pdf::write_pdf(&spec.scene),
        truth: truth::build(spec, &label_maps),
        label_maps,
    })
}

/// Write a generated fixture into `dir`. Returns the written paths.
pub fn write_fixture(dir: &Path, fixture: &GeneratedFixture) -> Result<Vec<PathBuf>, TestkitError> {
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![
        (
            dir.join(format!("{}.pdf", fixture.name)),
            fixture.pdf.clone(),
        ),
        (
            dir.join(format!("{}.truth.json", fixture.name)),
            serde_json::to_vec_pretty(&fixture.truth).map_err(TestkitError::Json)?,
        ),
    ];
    for map in &fixture.label_maps {
        files.push((
            dir.join(truth::label_map_file(&fixture.name, map.dpi)),
            map.to_png16().map_err(TestkitError::Png)?,
        ));
        files.push((
            dir.join(truth::preview_file(&fixture.name, map.dpi)),
            map.to_preview_png().map_err(TestkitError::Png)?,
        ));
    }
    std::fs::create_dir_all(dir).map_err(|source| TestkitError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut written = Vec::with_capacity(files.len());
    for (path, bytes) in files {
        std::fs::write(&path, bytes).map_err(|source| TestkitError::Io {
            path: path.clone(),
            source,
        })?;
        written.push(path);
    }
    Ok(written)
}
