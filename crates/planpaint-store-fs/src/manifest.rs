//! `project.json` DTOs, schema version 1. Internal Rust types are not the file
//! contract; these DTOs are.

use crate::{Error, Result};
use planpaint_domain::{Project, Sha256, SourceDocument};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FORMAT: &str = "planpaint-project";
pub const SCHEMA_VERSION: u64 = 1;
/// Fixed in v1: the source is always the managed copy at this relative path.
pub const SOURCE_PATH: &str = "source/original.pdf";

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub schema_version: u64,
    pub name: String,
    pub project_revision: u64,
    pub source: SourceDto,
    /// Operation id of the history head; `null` until history exists.
    pub history_head: Option<String>,
    /// Namespaced (`vendor.key`) data that this engine preserves but ignores.
    #[serde(default)]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SourceDto {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub original_name: String,
}

/// Just enough to read the version before committing to a schema, so newer
/// files fail with `UnsupportedVersion` rather than an unknown-field error.
#[derive(Deserialize)]
struct Header {
    format: String,
    schema_version: u64,
}

impl Manifest {
    pub fn from_project(p: &Project) -> Self {
        Self {
            format: FORMAT.into(),
            schema_version: SCHEMA_VERSION,
            name: p.name.clone(),
            project_revision: p.revision,
            source: SourceDto {
                path: SOURCE_PATH.into(),
                sha256: p.source.sha256.to_hex(),
                bytes: p.source.byte_len,
                original_name: p.source.original_name.clone(),
            },
            history_head: None,
            extensions: BTreeMap::new(),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let bad = |e: serde_json::Error| Error::InvalidManifest(e.to_string());
        let header: Header = serde_json::from_slice(bytes).map_err(bad)?;
        if header.format != FORMAT {
            return Err(Error::InvalidManifest(format!(
                "format is {:?}, expected {FORMAT:?}",
                header.format
            )));
        }
        match header.schema_version {
            SCHEMA_VERSION => {}
            v if v > SCHEMA_VERSION => return Err(Error::UnsupportedVersion(v)),
            v => {
                return Err(Error::InvalidManifest(format!(
                    "unknown schema version {v}"
                )));
            }
        }
        let m: Self = serde_json::from_slice(bytes).map_err(bad)?;
        if let Some(k) = m.extensions.keys().find(|k| !is_namespaced(k)) {
            return Err(Error::InvalidManifest(format!(
                "extension key {k:?} is not namespaced (vendor.key)"
            )));
        }
        Ok(m)
    }

    pub fn into_project(self) -> Result<Project> {
        if self.source.path != SOURCE_PATH {
            return Err(Error::InvalidManifest(format!(
                "source.path must be {SOURCE_PATH:?}"
            )));
        }
        let sha256 = Sha256::from_hex(&self.source.sha256)
            .ok_or_else(|| Error::InvalidManifest("source.sha256 is not 64 hex digits".into()))?;
        Ok(Project {
            name: self.name,
            revision: self.project_revision,
            source: SourceDocument {
                sha256,
                byte_len: self.source.bytes,
                original_name: self.source.original_name,
            },
        })
    }
}

fn is_namespaced(key: &str) -> bool {
    let mut parts = key.splitn(2, '.');
    matches!((parts.next(), parts.next()), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty())
}
