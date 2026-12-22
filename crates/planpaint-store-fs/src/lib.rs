//! Directory project format (ADR 0003), schema version 1.
//!
//! ADR 0005 permits `planpaint-application`, `planpaint-domain` and
//! `planpaint-raster` as internal dependencies.
//!
//! ```text
//! <project>/
//!   project.json          manifest, written last and atomically
//!   source/original.pdf   managed, immutable copy of the imported PDF
//!   history.jsonl         append-only operation log (task 3.1)
//!   project.lock          present while a writer holds the project
//!   analyses/<n>.json     immutable analysis records (task 2.4)
//!   assets/               content-addressed analysis assets
//!   cache/renders/        deletable Gray8 page renders
//!   exports/              generated deliverables
//! ```
//!
//! History writes (task 3.1) take the single-writer `project.lock` and check
//! `expected_revision` (D-024).

mod analysis;
mod cache;
mod export;
mod history;
mod manifest;
mod texture;
mod tiff;

pub use analysis::{
    AnalysisSummary, MAX_ANALYSIS_PIXELS, StoredAnalysis, list_analyses, load_analysis,
    load_analysis_budget, save_analysis,
};
pub use cache::{FsRenderCache, cache_key};
pub use export::{
    ExportFormat, ExportImage, encode_image, encode_png, encode_tiff, export_bytes, export_image,
    export_png,
};
pub use history::{
    LOCK, MAX_HISTORY_BYTES, ProjectLock, append, append_many, load_history, load_history_at, redo,
    redo_as, remove_stale_lock, stale_lock_pid, undo, undo_as,
};
pub use texture::{
    MAX_TEXTURE_FILE_BYTES, MAX_TEXTURE_PIXELS, MIN_TEXTURE_SIDE, TextureAsset, decode_texture,
    import_texture, load_texture, texture_size,
};

use manifest::{Manifest, SCHEMA_VERSION, SOURCE_PATH};
use planpaint_domain::{Project, Sha256, SourceDocument};
use sha2::{Digest, Sha256 as Sha256Hasher};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MANIFEST: &str = "project.json";
/// Largest source PDF a project may hold (the PDFium adapter's input cap).
pub const MAX_SOURCE_BYTES: u64 = 512 << 20;
const MAX_MANIFEST_BYTES: u64 = 1 << 20;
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
    /// `history.jsonl` or the history head is malformed or inconsistent.
    InvalidHistory(String),
    /// Another writer holds `project.lock` (D-024).
    Locked(PathBuf),
    /// The project changed since the caller read it (`expected_revision`).
    Conflict {
        expected: u64,
        actual: u64,
    },
    NothingToUndo,
    NothingToRedo,
    /// An agent tried to undo or redo an operation the user recorded
    /// (Codex 4A review: that could lift protection or restore approvals).
    NotTheAgents(String),
    /// A texture file is unsupported, too large, malformed or damaged.
    InvalidTexture(String),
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
            Self::InvalidHistory(m) => write!(f, "invalid history: {m}"),
            Self::InvalidTexture(m) => write!(f, "invalid texture: {m}"),
            Self::Locked(p) => write!(
                f,
                "{} exists: another writer is working on this project (delete it only if none is)",
                p.display()
            ),
            Self::Conflict { expected, actual } => write!(
                f,
                "the project is at revision {actual}, not the expected {expected}; read it again"
            ),
            Self::NothingToUndo => f.write_str("nothing to undo"),
            Self::NotTheAgents(op) => write!(
                f,
                "{op} was recorded by the user; an agent may undo or redo only its own operations"
            ),
            Self::NothingToRedo => f.write_str("nothing to redo"),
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
    write_manifest(dir, &Manifest::from_project(&project))?;
    Ok(project)
}

/// Reads the project manifest only: no source verification, at most 1 MiB
/// read (for listings; Codex 2E review).
pub fn read_manifest(dir: &Path) -> Result<Project> {
    read_manifest_dto(dir)?.into_project()
}

/// The manifest DTO, bounded like [`read_manifest`].
pub(crate) fn read_manifest_dto(dir: &Path) -> Result<Manifest> {
    let path = dir.join(MANIFEST);
    let bytes = match fs::metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotAProject(dir.to_path_buf()));
        }
        _ => read_bounded(&path, MAX_MANIFEST_BYTES)
            .map_err(|e| Error::InvalidManifest(e.to_string()))?,
    };
    Manifest::parse(&bytes)
}

/// Publishes the manifest atomically (written last, ADR 0003).
pub(crate) fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<()> {
    let json =
        serde_json::to_vec_pretty(manifest).map_err(|e| Error::InvalidManifest(e.to_string()))?;
    // Never write a manifest the reader would refuse (Codex 3A review).
    if json.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(Error::InvalidManifest(format!(
            "manifest would exceed {MAX_MANIFEST_BYTES} bytes"
        )));
    }
    write_atomic(&dir.join(MANIFEST), &json)
}

/// Most entries [`check_no_links`] walks before giving up.
const MAX_TREE_ENTRIES: usize = 100_000;

/// Fails if the project tree holds a symlink, junction or other link, so a
/// caller confined to a root (the MCP server, ADR 0006) cannot be led out of
/// it through a nested path (Codex 2E review). Checked at open time only: a
/// link created while a tool runs is not caught.
pub fn check_no_links(dir: &Path) -> Result<()> {
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0usize;
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).map_err(io(&d))? {
            let entry = entry.map_err(io(&d))?;
            let path = entry.path();
            seen += 1;
            if seen > MAX_TREE_ENTRIES {
                return Err(Error::InvalidManifest(format!(
                    "project tree has more than {MAX_TREE_ENTRIES} entries"
                )));
            }
            let meta = fs::symlink_metadata(&path).map_err(io(&path))?;
            if meta_is_link(&meta) {
                return Err(Error::InvalidManifest(format!(
                    "{} is a link; projects may not contain links",
                    path.display()
                )));
            }
            if meta.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

/// Whether `path` itself is a link (symlink, junction or other reparse
/// point); unreadable paths count as links (fail closed).
pub fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).map_or(true, |m| meta_is_link(&m))
}

// symlink_metadata does not follow links; on Windows any reparse point
// (junctions included) is refused.
fn meta_is_link(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || is_reparse_point(meta)
}

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

/// Reads at most `max` bytes; a larger file is rejected before reading it.
pub(crate) fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let file = fs::File::open(path).map_err(io(path))?;
    let len = file.metadata().map_err(io(path))?.len();
    if len > max {
        return Err(Error::InvalidAnalysis(format!(
            "{} is {len} bytes, more than {max}",
            path.display()
        )));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(len as usize)
        .map_err(|_| Error::InvalidAnalysis(format!("{}: out of memory", path.display())))?;
    io::Read::read_to_end(&mut io::Read::take(file, max + 1), &mut out).map_err(io(path))?;
    if out.len() as u64 > max {
        return Err(Error::InvalidAnalysis(format!(
            "{} grew while reading",
            path.display()
        )));
    }
    Ok(out)
}

/// Opens the project in `dir` and verifies the managed source copy. The
/// source size is checked against the manifest before it is read.
pub fn open(dir: &Path) -> Result<Project> {
    let project = read_manifest(dir)?;
    let src = dir.join(SOURCE_PATH);
    let len = fs::metadata(&src).map_err(io(&src))?.len();
    let expected = project.source.byte_len;
    if len != expected || expected > MAX_SOURCE_BYTES {
        return Err(Error::SourceMismatch {
            expected: format!("{} ({expected} bytes)", project.source.sha256.to_hex()),
            actual: format!("a file of {len} bytes"),
        });
    }
    let pdf = read_bounded(&src, expected).map_err(|_| Error::SourceMismatch {
        expected: project.source.sha256.to_hex(),
        actual: "a file that changed while reading".into(),
    })?;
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
