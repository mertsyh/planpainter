//! Directory project format (ADR 0003), schema version 1.
//!
//! ADR 0005 permits `planpaint-application`, `planpaint-domain` and
//! `planpaint-raster` as internal dependencies.
//!
//! ```text
//! <project>/
//!   project.json      manifest; written last and atomically, so its presence
//!                     marks a complete project
//!   source/original.pdf   managed, immutable copy of the imported PDF
//!   history.jsonl     append-only operation log (empty until history lands)
//!   assets/           content-addressed analysis assets (later tasks)
//!   cache/            deletable derived data (renders, previews)
//!   exports/          generated deliverables
//! ```
//!
//! Not yet implemented here (recorded in docs/TASKS.md): the single-writer lock
//! and `expected_revision` checks (D-024), the history log, and analysis assets.

mod export;
mod manifest;

pub use export::{ExportImage, encode_png, export_png};

use manifest::{Manifest, SCHEMA_VERSION, SOURCE_PATH};
use planpaint_domain::{Project, Sha256, SourceDocument};
use sha2::{Digest, Sha256 as Sha256Hasher};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

/// Writes `bytes` to `path` via a temporary sibling and a rename, so readers see
/// either the old or the new file, never a partial one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp).map_err(io(&tmp))?;
    f.write_all(bytes).map_err(io(&tmp))?;
    f.sync_all().map_err(io(&tmp))?;
    drop(f);
    fs::rename(&tmp, path).map_err(io(path))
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
