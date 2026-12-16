//! Directory project format (ADR 0003), schema version 1.
//!
//! ADR 0005 permits `planpaint-application`, `planpaint-domain` and
//! `planpaint-raster` as internal dependencies.
//!
//! ```text
//! <project>/
//!   project.json          manifest, written last and atomically
//!   source/original.pdf   managed, immutable copy of the imported PDF
//!   history.jsonl         append-only operation log (empty until history lands)
//!   analyses/<n>.json     immutable analysis records (task 2.4)
//!   assets/               content-addressed analysis assets
//!   cache/renders/        deletable Gray8 page renders
//!   exports/              generated deliverables
//! ```
//!
//! Pending: single-writer lock and expected_revision checks (D-024),
//! history.

mod analysis;
mod cache;
mod export;
mod manifest;

pub use analysis::{
    AnalysisSummary, MAX_ANALYSIS_PIXELS, StoredAnalysis, list_analyses, load_analysis,
    save_analysis,
};
pub use cache::{FsRenderCache, cache_key};
pub use export::{ExportImage, encode_png, export_png};

use manifest::{Manifest, SCHEMA_VERSION, SOURCE_PATH};
use planpaint_domain::{Project, Sha256, SourceDocument};
use sha2::{Digest, Sha256 as Sha256Hasher};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MANIFEST: &str = "project.json";
pub const HISTORY: &str = "history.jsonl";
const DIRS: [&str; 4] = ["source", "assets", "cache", "exports"];

#[derive(Debug)]
pub enum Error {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    /// `create` requires a missing or empty directory.
    NotEmpty(PathBuf),
    NotAProject(PathBuf),
    InvalidManifest(String),
    /// Written by a newer engine; never guess at its meaning.
    UnsupportedVersion(u64),
    SourceMismatch {
        expected: String,
        actual: String,
    },
    InvalidExport(String),
    InvalidCacheImage,
    /// A stored analysis record or asset is malformed, corrupt or inconsistent.
    InvalidAnalysis(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::NotEmpty(p) => write!(f, "{} exists and is not empty", p.display()),
            Self::NotAProject(p) => write!(f, "{} has no {MANIFEST}", p.display()),
            Self::InvalidManifest(m) => write!(f, "invalid {MANIFEST}: {m}"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "{MANIFEST} schema version {v} is newer than supported ({SCHEMA_VERSION})"
            ),
            Self::SourceMismatch { expected, actual } => {
                write!(f, "source PDF changed: expected {expected}, found {actual}")
            }
            Self::InvalidExport(m) => write!(f, "invalid export: {m}"),
            Self::InvalidAnalysis(m) => write!(f, "invalid analysis: {m}"),
            Self::InvalidCacheImage => {
                write!(f, "cached image dimensions disagree with render identity")
            }
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn digest(bytes: &[u8]) -> Sha256 {
    Sha256(Sha256Hasher::digest(bytes).into())
}

/// Write multiple slices without concatenating them into another buffer.
/// Exclusive temporary files prevent concurrent writers sharing a sibling.
fn write_parts_atomic(path: &Path, parts: &[&[u8]]) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let (tmp, mut file) = loop {
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), sequence));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io(&tmp)(e)),
        }
    };

    let result = (|| {
        for part in parts {
            file.write_all(part).map_err(io(&tmp))?;
        }
        file.sync_all().map_err(io(&tmp))?;
        drop(file);
        fs::rename(&tmp, path).map_err(io(path))
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Publish bytes through a temporary sibling and atomic rename.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    write_parts_atomic(path, &[bytes])
}

/// Creates a new project in `dir` (missing or empty) from the PDF bytes.
pub fn create(dir: &Path, name: &str, pdf: &[u8], original_name: &str) -> Result<Project> {
    if dir.exists() {
        let mut entries = fs::read_dir(dir).map_err(io(dir))?;
        if entries.next().is_some() {
            return Err(Error::NotEmpty(dir.to_path_buf()));
        }
    }
    for d in DIRS {
        let p = dir.join(d);
        fs::create_dir_all(&p).map_err(io(&p))?;
    }
    let src = dir.join(SOURCE_PATH);
    write_atomic(&src, pdf)?;
    let hist = dir.join(HISTORY);
    fs::File::create(&hist).map_err(io(&hist))?;

    let project = Project {
        name: name.to_string(),
        revision: 0,
        source: SourceDocument {
            sha256: digest(pdf),
            byte_len: pdf.len() as u64,
            original_name: original_name.to_string(),
        },
    };
    let manifest = Manifest::from_project(&project);
    let json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| Error::InvalidManifest(e.to_string()))?;
    write_atomic(&dir.join(MANIFEST), &json)?;
    Ok(project)
}

/// Opens the project in `dir` and verifies the managed source copy.
pub fn open(dir: &Path) -> Result<Project> {
    let path = dir.join(MANIFEST);
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotAProject(dir.to_path_buf()));
        }
        Err(e) => return Err(io(&path)(e)),
    };
    let manifest = Manifest::parse(&bytes)?;
    let project = manifest.into_project()?;

    let src = dir.join(SOURCE_PATH);
    let pdf = fs::read(&src).map_err(io(&src))?;
    let actual = digest(&pdf);
    if actual != project.source.sha256 || pdf.len() as u64 != project.source.byte_len {
        return Err(Error::SourceMismatch {
            expected: project.source.sha256.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(project)
}

/// Path of the managed source PDF inside a project directory.
pub fn source_path(dir: &Path) -> PathBuf {
    dir.join(SOURCE_PATH)
}
