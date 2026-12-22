//! Materials and texture import (task 3.5, D-028).
//!
//! The engine never downloads. A texture is a file the caller already has:
//! the user's own image, or one an agent fetched itself. Its provenance
//! follows the actor (`user` or `agent`) and records the origin URL and the
//! license as stated (`unknown` when not given).

use crate::paint::history_err;
use crate::{ErrorKind, Result, err, store_err};
use planpaint_domain::{
    Actor, Anchor, Material, MaterialSource, OperationKind, PatternSettings, Sha256, SourceKind,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

pub use planpaint_domain::BlendMode;

/// A material to define.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialRequest {
    /// Lower-case letters, digits and `-` (1 to 64).
    pub id: String,
    /// Same characters, for example `wood`, `tile`, `stone`.
    pub category: String,
    /// Real width and height of one texture tile, metres.
    pub tile_size_m: [f64; 2],
    pub origin_url: Option<String>,
    /// As stated; `None` records `unknown`.
    pub license: Option<String>,
    pub defaults: PatternSettings,
}

/// Pattern settings in reports.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsReport {
    pub scale_percent: f64,
    pub rotation_degrees: f64,
    pub offset_m: [f64; 2],
    /// `page`, `region` or `point`.
    pub anchor: &'static str,
    pub anchor_point: Option<[f64; 2]>,
    pub opacity: f64,
    pub blend_mode: &'static str,
    pub tint: Option<String>,
    pub seed: u64,
}

impl SettingsReport {
    pub fn of(s: &PatternSettings) -> Self {
        let (anchor, anchor_point) = match s.anchor {
            Anchor::Page => ("page", None),
            Anchor::Region => ("region", None),
            Anchor::Point(p) => ("point", Some(p)),
        };
        Self {
            scale_percent: s.scale_percent,
            rotation_degrees: s.rotation_degrees,
            offset_m: s.offset_m,
            anchor,
            anchor_point,
            opacity: s.opacity.get(),
            blend_mode: s.blend.name(),
            tint: s.tint.map(|t| t.to_hex()),
            seed: s.seed,
        }
    }
}

/// An active material definition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MaterialReport {
    /// The operation that defined it.
    pub op: String,
    /// Project revision after the definition; only on the write's report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    pub id: String,
    pub category: String,
    pub texture_sha256: String,
    pub texture_px: [u32; 2],
    pub tile_size_m: [f64; 2],
    /// `bundled`, `user` or `agent`.
    pub source: &'static str,
    pub origin_url: Option<String>,
    pub license: String,
    pub defaults: SettingsReport,
}

fn report(op: String, m: &Material) -> MaterialReport {
    MaterialReport {
        op,
        revision: None,
        id: m.id.clone(),
        category: m.category.clone(),
        texture_sha256: m.texture.to_hex(),
        texture_px: m.texture_px,
        tile_size_m: m.tile_size_m,
        source: m.source.kind.name(),
        origin_url: m.source.origin_url.clone(),
        license: m.source.license.clone(),
        defaults: SettingsReport::of(&m.defaults),
    }
}

/// Reads at most the texture size limit, so a huge file is refused unread.
fn read_texture_file(path: &Path) -> Result<Vec<u8>> {
    let max = planpaint_store_fs::MAX_TEXTURE_FILE_BYTES;
    let file = std::fs::File::open(path)
        .map_err(|e| err(ErrorKind::Io, format!("{}: {e}", path.display())))?;
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| err(ErrorKind::Io, format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > max {
        return Err(err(
            ErrorKind::Input,
            format!("{}: textures are at most {max} bytes", path.display()),
        ));
    }
    Ok(bytes)
}

/// Imports `texture` (PNG or JPEG) into the project and records the
/// material. The fields are checked before anything is written.
pub fn define_material(
    dir: &Path,
    actor: Actor,
    texture: &Path,
    request: MaterialRequest,
    expected_revision: Option<u64>,
) -> Result<MaterialReport> {
    let mut material = Material {
        id: request.id,
        category: request.category,
        texture: Sha256([0; 32]),
        texture_px: [1, 1],
        tile_size_m: request.tile_size_m,
        source: MaterialSource {
            kind: match actor {
                Actor::User => SourceKind::User,
                Actor::Agent => SourceKind::Agent,
            },
            origin_url: request.origin_url,
            license: request.license.unwrap_or_else(|| "unknown".into()),
        },
        defaults: request.defaults,
    };
    material.validate().map_err(|e| err(ErrorKind::Input, e))?;
    // A stale request is refused before the texture is written (Codex 4A
    // review); the append checks the revision again under the lock.
    crate::paint::current_revision(dir, expected_revision)?;
    let bytes = read_texture_file(texture)?;
    let asset = planpaint_store_fs::import_texture(dir, &bytes).map_err(store_err)?;
    material.texture = asset.sha256;
    material.texture_px = [asset.width, asset.height];
    let (op, revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::DefineMaterial(Box::new(material.clone())),
        expected_revision,
    )
    .map_err(history_err)?;
    Ok(MaterialReport {
        revision: Some(revision),
        ..report(op.to_string(), &material)
    })
}

/// Imports every PNG/JPEG from `folder` as a material whose id is derived
/// from the file name. Already-defined ids are skipped. Returns one report
/// per imported material plus a count of skipped files.
pub fn import_texture_folder(
    dir: &Path,
    actor: Actor,
    folder: &Path,
    category: &str,
    tile_size_m: [f64; 2],
) -> Result<(Vec<MaterialReport>, usize)> {
    let entries: Vec<_> = std::fs::read_dir(folder)
        .map_err(|e| err(ErrorKind::Io, format!("{}: {e}", folder.display())))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .map(|e| e.to_ascii_lowercase())
                .is_some_and(|e| e == "png" || e == "jpg" || e == "jpeg")
        })
        .collect();
    let existing: std::collections::HashSet<String> =
        materials(dir)?.into_iter().map(|m| m.id).collect();
    let mut imported = Vec::new();
    let mut skipped = 0usize;
    for path in &entries {
        let id = material_id_from_path(path);
        if id.is_empty() || existing.contains(&id) {
            skipped += 1;
            continue;
        }
        let request = MaterialRequest {
            id,
            category: category.into(),
            tile_size_m,
            origin_url: None,
            license: None,
            defaults: PatternSettings::default(),
        };
        match define_material(dir, actor, path, request, None) {
            Ok(r) => imported.push(r),
            Err(_) => skipped += 1,
        }
    }
    Ok((imported, skipped))
}

/// Material id from a file path: lower-case, letters/digits/hyphens.
pub fn material_id_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = match stem.split_once('_') {
        Some((asset, rest)) if rest.to_ascii_lowercase().contains("color") => asset.to_string(),
        _ => stem,
    };
    let id: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed: String = id.trim_matches('-').chars().take(60).collect();
    trimmed
}

/// The active materials, newest definition per id, sorted by id.
pub fn materials(dir: &Path) -> Result<Vec<MaterialReport>> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let mut out = BTreeMap::new();
    for op in history.active() {
        if let OperationKind::DefineMaterial(m) = &op.kind {
            out.insert(m.id.clone(), report(op.id.to_string(), m));
        }
    }
    Ok(out.into_values().collect())
}
