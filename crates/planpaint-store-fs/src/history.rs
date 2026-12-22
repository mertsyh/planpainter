//! `history.jsonl` (task 3.1, ADR 0003): one operation per line, append-only,
//! with the head in `project.json`.
//!
//! Writes take `project.lock` (single writer, D-024), check the caller's
//! `expected_revision`, append and sync the record, then publish the manifest
//! with the new head and revision. A crash between the two leaves a record
//! that is not active; the next append keeps it, and a redo from its parent
//! can reach it. An unterminated last line (a crash mid-append) is ignored
//! when reading and cut off before the next append.

use crate::manifest::Manifest;
use crate::{
    Error, HISTORY, MANIFEST, Result, io, read_bounded, read_manifest_dto, write_manifest,
};
use planpaint_domain::{
    Actor, Anchor, BlendMode, ChildPolicy, DrawingScale, History, ManualShape, Material,
    MaterialSource, OpId, Opacity, Operation, OperationKind, PatternSettings, Point, RatioSource,
    RegionRef, Rgb, Sha256, ShapeGeometry, SourceKind,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Lock file name.
pub const LOCK: &str = "project.lock";
/// Largest history file read.
pub const MAX_HISTORY_BYTES: u64 = 64 << 20;
/// Line schema version.
const LINE_VERSION: u64 = 1;

/// Holds `project.lock` until dropped.
#[derive(Debug)]
pub struct ProjectLock {
    path: PathBuf,
}

impl ProjectLock {
    /// Takes the lock, or fails with [`Error::Locked`] if another writer has
    /// it. A lock left by a crashed process must be removed by hand.
    pub fn acquire(dir: &Path) -> Result<Self> {
        if !dir.join(MANIFEST).is_file() {
            return Err(Error::NotAProject(dir.to_path_buf()));
        }
        let path = dir.join(LOCK);
        match fs::File::create_new(&path) {
            Ok(mut f) => {
                let _ = writeln!(f, "pid {}", std::process::id());
                Ok(Self { path })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Locked(path)),
            Err(e) => Err(io(&path)(e)),
        }
    }
}

/// Reads the PID from an existing lock file and checks whether that process
/// is still running. Returns `Some(pid)` when the lock is stale (the
/// process is gone); `None` when it is held or there is no lock.
pub fn stale_lock_pid(dir: &Path) -> Option<u32> {
    let path = dir.join(LOCK);
    let text = fs::read_to_string(&path).ok()?;
    let pid: u32 = text
        .strip_prefix("pid ")?
        .trim()
        .parse()
        .ok()?;
    if process_alive(pid) {
        None
    } else {
        Some(pid)
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("cmd")
        .args(["/C", &format!("tasklist /FI \"PID eq {pid}\" /NH")])
        .output()
        .is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout).contains(&pid.to_string())
        })
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

/// Removes the lock file. The caller must have confirmed this is safe.
pub fn remove_stale_lock(dir: &Path) -> Result<()> {
    let path = dir.join(LOCK);
    fs::remove_file(&path).map_err(io(&path))
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    v: u64,
    id: String,
    parent: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    actor: String,
    engine: String,
    time_unix_ms: u64,
    targets: Vec<TargetDto>,
    parameters: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetDto {
    analysis_revision: u64,
    region: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PaintSolidParams {
    color: String,
    opacity: f64,
    children: ChildrenDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shapes: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProtectParams {
    children: ChildrenDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shapes: Vec<u32>,
}

/// A shape outline (ADR 0008): `{"rect": [x0, y0, x1, y1]}` or
/// `{"polygon": [[x, y], ...]}`, page points.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum GeometryDto {
    Rect([f64; 4]),
    Polygon(Vec<[f64; 2]>),
}

impl GeometryDto {
    fn of(g: &ShapeGeometry) -> Self {
        match g {
            ShapeGeometry::Rect { x0, y0, x1, y1 } => Self::Rect([*x0, *y0, *x1, *y1]),
            ShapeGeometry::Polygon { points } => Self::Polygon(points.clone()),
        }
    }

    fn geometry(self) -> ShapeGeometry {
        match self {
            Self::Rect([x0, y0, x1, y1]) => ShapeGeometry::Rect { x0, y0, x1, y1 },
            Self::Polygon(points) => ShapeGeometry::Polygon { points },
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateShapeParams {
    shape: u32,
    page: u32,
    name: String,
    z_order: i32,
    geometry: GeometryDto,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransformShapeParams {
    shape: u32,
    geometry: GeometryDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    z_order: Option<i32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteShapeParams {
    shape: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BarrierParams {
    page: u32,
    from: [f64; 2],
    to: [f64; 2],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearBarriersParams {
    page: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PaintMaterialParams {
    material: String,
    children: ChildrenDto,
    settings: SettingsDto,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shapes: Vec<u32>,
}

fn children_dto(c: &ChildPolicy) -> ChildrenDto {
    match c {
        ChildPolicy::Include => ChildrenDto::Include,
        ChildPolicy::Exclude => ChildrenDto::Exclude,
        ChildPolicy::Select(ids) => ChildrenDto::Select(ids.clone()),
    }
}

fn children_of(c: ChildrenDto) -> ChildPolicy {
    match c {
        ChildrenDto::Include => ChildPolicy::Include,
        ChildrenDto::Exclude => ChildPolicy::Exclude,
        ChildrenDto::Select(ids) => ChildPolicy::Select(ids),
    }
}

/// `set_scale` parameters: a ratio (`denominator` with `declared`,
/// `detected` or `manual`) or a calibration (`from`, `to`, `length_m`
/// with `calibrated`).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScaleParams {
    page: u32,
    source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    denominator: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    length_m: Option<f64>,
}

/// `define_material` parameters (FILE_FORMATS.md §5).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialParams {
    material_id: String,
    category: String,
    texture_sha256: String,
    texture_px: [u32; 2],
    tile_size_m: [f64; 2],
    source: SourceDto,
    defaults: SettingsDto,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceDto {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin_url: Option<String>,
    license: String,
}

/// Pattern settings as stored (also used by paint operations in 3.6).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingsDto {
    scale_percent: f64,
    rotation_degrees: f64,
    offset_m: [f64; 2],
    anchor: AnchorDto,
    opacity: f64,
    blend_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tint: Option<String>,
    seed: u64,
    /// Task Q3; written only when set, so older records read unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tone: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    grain: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AnchorDto {
    Page,
    Region,
    Point([f64; 2]),
}

impl SettingsDto {
    pub(crate) fn from_settings(s: &PatternSettings) -> Self {
        Self {
            scale_percent: s.scale_percent,
            rotation_degrees: s.rotation_degrees,
            offset_m: s.offset_m,
            anchor: match s.anchor {
                Anchor::Page => AnchorDto::Page,
                Anchor::Region => AnchorDto::Region,
                Anchor::Point(p) => AnchorDto::Point(p),
            },
            opacity: s.opacity.get(),
            blend_mode: s.blend.name().into(),
            tint: s.tint.map(Rgb::to_hex),
            seed: s.seed,
            tone: s.tone.map(Rgb::to_hex),
            grain: s.grain,
        }
    }

    pub(crate) fn to_settings(&self) -> Result<PatternSettings> {
        let s = PatternSettings {
            scale_percent: self.scale_percent,
            rotation_degrees: self.rotation_degrees,
            offset_m: self.offset_m,
            anchor: match self.anchor {
                AnchorDto::Page => Anchor::Page,
                AnchorDto::Region => Anchor::Region,
                AnchorDto::Point(p) => Anchor::Point(p),
            },
            opacity: Opacity::new(self.opacity)
                .ok_or_else(|| bad(format!("bad opacity {}", self.opacity)))?,
            blend: BlendMode::parse(&self.blend_mode)
                .ok_or_else(|| bad(format!("bad blend mode {:?}", self.blend_mode)))?,
            tint: match &self.tint {
                None => None,
                Some(t) => Some(Rgb::from_hex(t).ok_or_else(|| bad(format!("bad tint {t:?}")))?),
            },
            seed: self.seed,
            tone: match &self.tone {
                None => None,
                Some(t) => Some(Rgb::from_hex(t).ok_or_else(|| bad(format!("bad tone {t:?}")))?),
            },
            grain: self.grain,
        };
        s.validate().map_err(|e| bad(e.to_string()))?;
        Ok(s)
    }
}

fn material_params(m: &Material) -> MaterialParams {
    MaterialParams {
        material_id: m.id.clone(),
        category: m.category.clone(),
        texture_sha256: m.texture.to_hex(),
        texture_px: m.texture_px,
        tile_size_m: m.tile_size_m,
        source: SourceDto {
            kind: m.source.kind.name().into(),
            origin_url: m.source.origin_url.clone(),
            license: m.source.license.clone(),
        },
        defaults: SettingsDto::from_settings(&m.defaults),
    }
}

fn parse_material(p: MaterialParams) -> Result<OperationKind> {
    let m = Material {
        id: p.material_id,
        category: p.category,
        texture: Sha256::from_hex(&p.texture_sha256)
            .ok_or_else(|| bad("texture_sha256 is not 64 hex digits"))?,
        texture_px: p.texture_px,
        tile_size_m: p.tile_size_m,
        source: MaterialSource {
            kind: SourceKind::parse(&p.source.kind)
                .ok_or_else(|| bad(format!("bad source kind {:?}", p.source.kind)))?,
            origin_url: p.source.origin_url,
            license: p.source.license,
        },
        defaults: p.defaults.to_settings()?,
    };
    m.validate().map_err(|e| bad(e.to_string()))?;
    Ok(OperationKind::DefineMaterial(Box::new(m)))
}

fn scale_params(page: u32, scale: &DrawingScale) -> ScaleParams {
    match *scale {
        DrawingScale::Ratio {
            denominator,
            source,
        } => ScaleParams {
            page,
            source: source.name().into(),
            denominator: Some(denominator),
            from: None,
            to: None,
            length_m: None,
        },
        DrawingScale::Calibrated { from, to, length_m } => ScaleParams {
            page,
            source: "calibrated".into(),
            denominator: None,
            from: Some([from.x, from.y]),
            to: Some([to.x, to.y]),
            length_m: Some(length_m),
        },
    }
}

fn parse_scale(p: ScaleParams) -> Result<OperationKind> {
    let scale = match (p.source.as_str(), p.denominator, p.from, p.to, p.length_m) {
        ("calibrated", None, Some(f), Some(t), Some(l)) => {
            DrawingScale::calibrated(Point::new(f[0], f[1]), Point::new(t[0], t[1]), l)
        }
        (s, Some(d), None, None, None) => {
            let source =
                RatioSource::parse(s).ok_or_else(|| bad(format!("bad scale source {s:?}")))?;
            DrawingScale::ratio(d, source)
        }
        _ => return Err(bad("set_scale needs a denominator or a calibration")),
    }
    .map_err(|e| bad(e.to_string()))?;
    Ok(OperationKind::SetScale {
        page: p.page,
        scale,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ChildrenDto {
    Include,
    Exclude,
    Select(Vec<u32>),
}

fn bad(m: impl Into<String>) -> Error {
    Error::InvalidHistory(m.into())
}

fn to_line(op: &Operation) -> Result<String> {
    let (targets, parameters) = match &op.kind {
        OperationKind::PaintSolid {
            targets,
            shapes,
            children,
            color,
            opacity,
        } => (
            targets,
            serde_json::to_value(PaintSolidParams {
                color: color.to_hex(),
                opacity: opacity.get(),
                children: match children {
                    ChildPolicy::Include => ChildrenDto::Include,
                    ChildPolicy::Exclude => ChildrenDto::Exclude,
                    ChildPolicy::Select(ids) => ChildrenDto::Select(ids.clone()),
                },
                shapes: shapes.clone(),
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::ApproveRegions { targets } => (targets, serde_json::json!({})),
        OperationKind::Protect {
            targets,
            shapes,
            children,
            ..
        } => (
            targets,
            serde_json::to_value(ProtectParams {
                children: match children {
                    ChildPolicy::Include => ChildrenDto::Include,
                    ChildPolicy::Exclude => ChildrenDto::Exclude,
                    ChildPolicy::Select(ids) => ChildrenDto::Select(ids.clone()),
                },
                shapes: shapes.clone(),
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::PaintMaterial {
            targets,
            shapes,
            children,
            material,
            settings,
        } => (
            targets,
            serde_json::to_value(PaintMaterialParams {
                material: material.clone(),
                children: children_dto(children),
                settings: SettingsDto::from_settings(settings),
                shapes: shapes.clone(),
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::DefineMaterial(m) => (
            &Vec::new(),
            serde_json::to_value(material_params(m)).map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::SetScale { page, scale } => (
            &Vec::new(),
            serde_json::to_value(scale_params(*page, scale)).map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::CreateShape(shape) => (
            &Vec::new(),
            serde_json::to_value(CreateShapeParams {
                shape: shape.id,
                page: shape.page,
                name: shape.name.clone(),
                z_order: shape.z_order,
                geometry: GeometryDto::of(&shape.geometry),
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::TransformShape {
            id,
            geometry,
            name,
            z_order,
        } => (
            &Vec::new(),
            serde_json::to_value(TransformShapeParams {
                shape: *id,
                geometry: GeometryDto::of(geometry),
                name: name.clone(),
                z_order: *z_order,
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::DeleteShape { id } => (
            &Vec::new(),
            serde_json::to_value(DeleteShapeParams { shape: *id })
                .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::AddBarrier { page, from, to }
        | OperationKind::RemoveBarrier { page, from, to } => (
            &Vec::new(),
            serde_json::to_value(BarrierParams {
                page: *page,
                from: *from,
                to: *to,
            })
            .map_err(|e| bad(e.to_string()))?,
        ),
        OperationKind::ClearBarriers { page } => (
            &Vec::new(),
            serde_json::to_value(ClearBarriersParams { page: *page })
                .map_err(|e| bad(e.to_string()))?,
        ),
    };
    let line = Line {
        v: LINE_VERSION,
        id: op.id.to_string(),
        parent: op.parent.map(|p| p.to_string()),
        kind: op.kind.type_name().into(),
        actor: match op.actor {
            Actor::User => "user",
            Actor::Agent => "agent",
        }
        .into(),
        engine: op.engine.clone(),
        time_unix_ms: op.time_unix_ms,
        targets: targets
            .iter()
            .map(|t| TargetDto {
                analysis_revision: t.analysis_revision,
                region: t.region,
            })
            .collect(),
        parameters,
    };
    let mut s = serde_json::to_string(&line).map_err(|e| bad(e.to_string()))?;
    s.push('\n');
    Ok(s)
}

fn from_line(text: &str) -> Result<Operation> {
    let line: Line = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
    if line.v != LINE_VERSION {
        return Err(bad(format!("unsupported line version {}", line.v)));
    }
    let id = OpId::parse(&line.id).ok_or_else(|| bad(format!("bad id {:?}", line.id)))?;
    let parent = match &line.parent {
        None => None,
        Some(p) => Some(OpId::parse(p).ok_or_else(|| bad(format!("bad parent {p:?}")))?),
    };
    let actor = match line.actor.as_str() {
        "user" => Actor::User,
        "agent" => Actor::Agent,
        a => return Err(bad(format!("unknown actor {a:?}"))),
    };
    let targets = line
        .targets
        .iter()
        .map(|t| RegionRef {
            analysis_revision: t.analysis_revision,
            region: t.region,
        })
        .collect();
    let kind = match line.kind.as_str() {
        "paint_solid" => {
            let p: PaintSolidParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            OperationKind::PaintSolid {
                targets,
                shapes: p.shapes,
                children: match p.children {
                    ChildrenDto::Include => ChildPolicy::Include,
                    ChildrenDto::Exclude => ChildPolicy::Exclude,
                    ChildrenDto::Select(ids) => ChildPolicy::Select(ids),
                },
                color: Rgb::from_hex(&p.color)
                    .ok_or_else(|| bad(format!("bad colour {:?}", p.color)))?,
                opacity: Opacity::new(p.opacity)
                    .ok_or_else(|| bad(format!("bad opacity {}", p.opacity)))?,
            }
        }
        kind @ ("protect" | "unprotect") => {
            let p: ProtectParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            OperationKind::Protect {
                targets,
                shapes: p.shapes,
                children: children_of(p.children),
                on: kind == "protect",
            }
        }
        "approve_regions" => {
            let _: NoParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            OperationKind::ApproveRegions { targets }
        }
        "paint_material" => {
            let p: PaintMaterialParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            OperationKind::PaintMaterial {
                targets,
                shapes: p.shapes,
                children: children_of(p.children),
                material: p.material,
                settings: p.settings.to_settings()?,
            }
        }
        "define_material" => {
            if !targets.is_empty() {
                return Err(bad("define_material names no regions"));
            }
            let p: MaterialParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            parse_material(p)?
        }
        "set_scale" => {
            if !targets.is_empty() {
                return Err(bad("set_scale names no regions"));
            }
            let p: ScaleParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            parse_scale(p)?
        }
        kind @ ("create_shape" | "transform_shape" | "delete_shape") => {
            if !targets.is_empty() {
                return Err(bad(format!("{kind} names no regions")));
            }
            let params = line.parameters;
            let parse_err = |e: serde_json::Error| bad(e.to_string());
            match kind {
                "create_shape" => {
                    let p: CreateShapeParams = serde_json::from_value(params).map_err(parse_err)?;
                    OperationKind::CreateShape(Box::new(ManualShape {
                        id: p.shape,
                        page: p.page,
                        name: p.name,
                        z_order: p.z_order,
                        geometry: p.geometry.geometry(),
                    }))
                }
                "transform_shape" => {
                    let p: TransformShapeParams =
                        serde_json::from_value(params).map_err(parse_err)?;
                    OperationKind::TransformShape {
                        id: p.shape,
                        geometry: p.geometry.geometry(),
                        name: p.name,
                        z_order: p.z_order,
                    }
                }
                _ => {
                    let p: DeleteShapeParams = serde_json::from_value(params).map_err(parse_err)?;
                    OperationKind::DeleteShape { id: p.shape }
                }
            }
        }
        kind @ ("add_barrier" | "remove_barrier") => {
            if !targets.is_empty() {
                return Err(bad(format!("{kind} names no regions")));
            }
            let p: BarrierParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            if kind == "add_barrier" {
                OperationKind::AddBarrier {
                    page: p.page,
                    from: p.from,
                    to: p.to,
                }
            } else {
                OperationKind::RemoveBarrier {
                    page: p.page,
                    from: p.from,
                    to: p.to,
                }
            }
        }
        "clear_barriers" => {
            if !targets.is_empty() {
                return Err(bad("clear_barriers names no regions"));
            }
            let p: ClearBarriersParams =
                serde_json::from_value(line.parameters).map_err(|e| bad(e.to_string()))?;
            OperationKind::ClearBarriers { page: p.page }
        }
        // Never guess at a type written by a newer engine.
        t => return Err(bad(format!("unknown operation type {t:?}"))),
    };
    Ok(Operation {
        id,
        parent,
        actor,
        engine: line.engine,
        time_unix_ms: line.time_unix_ms,
        kind,
    })
}

/// Reads the history and its head. Returns the length of the complete lines,
/// so an append can cut an unterminated tail.
fn read(dir: &Path, manifest: &Manifest) -> Result<(History, u64)> {
    let path = dir.join(HISTORY);
    let bytes = read_bounded(&path, MAX_HISTORY_BYTES).map_err(|e| match e {
        Error::Io { .. } => e,
        other => bad(other.to_string()),
    })?;
    let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let text = std::str::from_utf8(&bytes[..complete]).map_err(|e| bad(e.to_string()))?;
    let ops = text
        .lines()
        .enumerate()
        .map(|(i, l)| from_line(l).map_err(|e| bad(format!("line {}: {e}", i + 1))))
        .collect::<Result<Vec<_>>>()?;
    let head = match &manifest.history_head {
        None => None,
        Some(h) => Some(OpId::parse(h).ok_or_else(|| bad(format!("bad head {h:?}")))?),
    };
    let history = History::new(ops, head).map_err(|e| bad(e.to_string()))?;
    Ok((history, complete as u64))
}

/// Loads the history with its head (no lock: a reader sees the last
/// published manifest and every complete record).
pub fn load_history(dir: &Path) -> Result<History> {
    Ok(load_history_at(dir)?.0)
}

/// The history with the project revision of the same manifest read, so a
/// caller can derive state and report the revision it belongs to.
pub fn load_history_at(dir: &Path) -> Result<(History, u64)> {
    let manifest = read_manifest_dto(dir)?;
    let revision = manifest.project_revision;
    Ok((read(dir, &manifest)?.0, revision))
}

fn check_revision(manifest: &Manifest, expected: Option<u64>) -> Result<()> {
    match expected {
        Some(e) if e != manifest.project_revision => Err(Error::Conflict {
            expected: e,
            actual: manifest.project_revision,
        }),
        _ => Ok(()),
    }
}

fn publish(dir: &Path, mut manifest: Manifest, head: Option<OpId>) -> Result<u64> {
    manifest.project_revision = manifest
        .project_revision
        .checked_add(1)
        .ok_or_else(|| bad("project revision overflow"))?;
    manifest.history_head = head.map(|h| h.to_string());
    write_manifest(dir, &manifest)?;
    Ok(manifest.project_revision)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Appends an operation as a child of the head and makes it the head.
/// Returns its id and the new project revision.
pub fn append(
    dir: &Path,
    actor: Actor,
    kind: OperationKind,
    expected_revision: Option<u64>,
) -> Result<(OpId, u64)> {
    let (ids, revision) = append_many(dir, actor, vec![kind], expected_revision)?;
    Ok((ids[0], revision))
}

/// Appends operations as a chain from the head (each the parent of the
/// next) and makes the last one the head, all or nothing: every operation
/// is validated first, the lines are written and synced together, and the
/// manifest is published once, so the batch costs one project revision
/// (task 4.2). Returns their ids and the new project revision.
pub fn append_many(
    dir: &Path,
    actor: Actor,
    kinds: Vec<OperationKind>,
    expected_revision: Option<u64>,
) -> Result<(Vec<OpId>, u64)> {
    if kinds.is_empty() {
        return Err(bad("nothing to append"));
    }
    for kind in &kinds {
        kind.validate().map_err(|e| bad(e.to_string()))?;
    }
    let _lock = ProjectLock::acquire(dir)?;
    let manifest = read_manifest_dto(dir)?;
    check_revision(&manifest, expected_revision)?;
    let (history, complete) = read(dir, &manifest)?;
    let (mut id, mut parent) = (history.next_id(), history.head());
    let engine = format!("planpaint/{}", env!("CARGO_PKG_VERSION"));
    let time = now_ms();
    let mut ids = Vec::with_capacity(kinds.len());
    let mut lines = String::new();
    let mut ops = Vec::with_capacity(kinds.len());
    for kind in kinds {
        let op = Operation {
            id,
            parent,
            actor,
            engine: engine.clone(),
            time_unix_ms: time,
            kind,
        };
        op.check_actor().map_err(|e| bad(e.to_string()))?;
        lines.push_str(&to_line(&op)?);
        ids.push(id);
        parent = Some(id);
        id = OpId(id.0 + 1);
        ops.push(op);
    }
    // Shape ids and owners against the log as it is under the lock (Codex
    // G4 review).
    history.check_shapes(&ops).map_err(|e| bad(e.to_string()))?;
    // Refuse a commit the reader would refuse afterwards (Codex 3A review).
    if complete + lines.len() as u64 > MAX_HISTORY_BYTES {
        return Err(bad(format!(
            "history would exceed {MAX_HISTORY_BYTES} bytes"
        )));
    }
    let path = dir.join(HISTORY);
    // Never truncate or append through a link (Codex 3A review).
    if crate::is_link(&path) || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(bad("history.jsonl is not a regular file"));
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .map_err(io(&path))?;
    file.set_len(complete).map_err(io(&path))?;
    file.seek(SeekFrom::End(0)).map_err(io(&path))?;
    // If the write or the publish fails, cut the lines again so no part of
    // a failed batch stays reachable by redo (Codex 4A review). A crash in
    // between still leaves them as inactive records (task 3.1 limitation).
    let written = file
        .write_all(lines.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(io(&path));
    let published = written.and_then(|()| publish(dir, manifest, parent));
    match published {
        Ok(revision) => Ok((ids, revision)),
        Err(e) => {
            let _ = file.set_len(complete).and_then(|()| file.sync_all());
            Err(e)
        }
    }
}

/// Moves the head to its parent. Returns the new head and project revision.
pub fn undo(dir: &Path, expected_revision: Option<u64>) -> Result<(Option<OpId>, u64)> {
    undo_as(dir, Actor::User, expected_revision)
}

/// [`undo`] for `actor`: an agent may undo only an operation an agent
/// recorded, checked under the lock (Codex 4A review).
pub fn undo_as(
    dir: &Path,
    actor: Actor,
    expected_revision: Option<u64>,
) -> Result<(Option<OpId>, u64)> {
    let _lock = ProjectLock::acquire(dir)?;
    let manifest = read_manifest_dto(dir)?;
    check_revision(&manifest, expected_revision)?;
    let (history, _) = read(dir, &manifest)?;
    let target = history.undo_target().ok_or(Error::NothingToUndo)?;
    let undone = history.head().and_then(|h| history.get(h));
    if actor == Actor::Agent
        && let Some(op) = undone.filter(|op| op.actor != Actor::Agent)
    {
        return Err(Error::NotTheAgents(op.id.to_string()));
    }
    Ok((target, publish(dir, manifest, target)?))
}

/// Moves the head to its newest child. Returns the new head and revision.
pub fn redo(dir: &Path, expected_revision: Option<u64>) -> Result<(OpId, u64)> {
    redo_as(dir, Actor::User, expected_revision)
}

/// [`redo`] for `actor`: an agent may redo only an operation an agent
/// recorded.
pub fn redo_as(dir: &Path, actor: Actor, expected_revision: Option<u64>) -> Result<(OpId, u64)> {
    let _lock = ProjectLock::acquire(dir)?;
    let manifest = read_manifest_dto(dir)?;
    check_revision(&manifest, expected_revision)?;
    let (history, _) = read(dir, &manifest)?;
    let head = history.redo_target().ok_or(Error::NothingToRedo)?;
    if actor == Actor::Agent && history.get(head).is_some_and(|op| op.actor != Actor::Agent) {
        return Err(Error::NotTheAgents(head.to_string()));
    }
    Ok((head, publish(dir, manifest, Some(head))?))
}
