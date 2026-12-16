//! Deletable page render cache (ADR 0003).
//!
//! Each file contains exactly:
//!   PPG8 | width:u32 LE | height:u32 LE | packed top-down Gray8 bytes
//!
//! File names are derived exclusively from canonical render identities.

use crate::{Error, Result, digest, io, write_parts_atomic};
use planpaint_application::RenderCache;
use planpaint_domain::RenderIdentity;
use planpaint_raster::Gray8;
use std::fs::{self, File};
use std::io::{self as stdio, Read};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"PPG8";
const HEADER_LEN: u64 = 12;

/// Lowercase SHA-256 of the versioned domain encoding.
pub fn cache_key(identity: &RenderIdentity) -> String {
    digest(&identity.canonical_bytes()).to_hex()
}

#[derive(Clone, Debug)]
pub struct FsRenderCache {
    dir: PathBuf,
}

impl FsRenderCache {
    /// The caller supplies the root of an already opened project.
    /// The cache directory may be deleted and is recreated on demand.
    pub fn new(project_root: &Path) -> Self {
        Self {
            dir: project_root.join("cache").join("renders"),
        }
    }

    fn path(&self, key: &RenderIdentity) -> PathBuf {
        self.dir.join(format!("{}.gray8", cache_key(key)))
    }
}

/// Check the identity and exact file length before allocating pixel storage.
/// A malformed header cannot dictate the size of an allocation.
fn decode(mut file: File, key: &RenderIdentity) -> stdio::Result<Option<Gray8>> {
    let grid = key.canvas();
    let Some(count) = grid.width.checked_mul(grid.height) else {
        return Ok(None);
    };

    if file.metadata()?.len() != HEADER_LEN + u64::from(count) {
        return Ok(None);
    }

    let mut header = [0u8; 12];
    file.read_exact(&mut header)?;

    if &header[..4] != MAGIC
        || header[4..8] != grid.width.to_le_bytes()
        || header[8..12] != grid.height.to_le_bytes()
    {
        return Ok(None);
    }

    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count as usize)
        .map_err(stdio::Error::other)?;
    bytes.resize(count as usize, 0);
    file.read_exact(&mut bytes)?;

    // Also detect a file that grew after the metadata check.
    if file.read(&mut [0u8; 1])? != 0 {
        return Ok(None);
    }

    Gray8::new(grid.width, grid.height, bytes)
        .map(Some)
        .map_err(stdio::Error::other)
}

impl RenderCache for FsRenderCache {
    type Error = Error;

    fn get(&self, key: &RenderIdentity) -> Result<Option<Gray8>> {
        let path = self.path(key);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == stdio::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(&path)(e)),
        };

        match decode(file, key) {
            Ok(Some(image)) => return Ok(Some(image)),
            Ok(None) => {}
            Err(e) if e.kind() == stdio::ErrorKind::UnexpectedEof => {}
            Err(e) => return Err(io(&path)(e)),
        }

        // The decoder has dropped the file handle before removal.
        // A concurrent cache deletion is harmless.
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == stdio::ErrorKind::NotFound => {}
            Err(e) => return Err(io(&path)(e)),
        }
        Ok(None)
    }

    fn put(&mut self, key: &RenderIdentity, image: &Gray8) -> Result<()> {
        let grid = key.canvas();
        if (image.width(), image.height()) != (grid.width, grid.height) {
            return Err(Error::InvalidCacheImage);
        }

        fs::create_dir_all(&self.dir).map_err(io(&self.dir))?;

        let width = image.width().to_le_bytes();
        let height = image.height().to_le_bytes();

        write_parts_atomic(&self.path(key), &[MAGIC, &width, &height, image.data()])
    }
}
