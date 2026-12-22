//! Manual shapes (ADR 0008): rectangles and polygons the user draws, kept in
//! the history and painted or protected like regions.

use crate::paint::{OpReport, current_revision, history_err};
use crate::{ErrorKind, Result, err};
use planpaint_domain::{Actor, History, ManualShape, OperationKind, ShapeGeometry};
use planpaint_raster::CropMask;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// A shape as it stands after replaying the active history.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShapeInfo {
    pub id: u32,
    /// 0-based.
    pub page: usize,
    pub name: String,
    pub z_order: i32,
    /// `"rect"` or `"polygon"`.
    pub kind: &'static str,
    /// The outline in page points; a rectangle's four corners.
    pub points: Vec<[f64; 2]>,
    pub bbox_pt: [f64; 4],
    pub area_pt2: f64,
    /// Who created it, `user` or `agent`: only a user may move or delete a
    /// user's shape.
    #[serde(serialize_with = "actor_name")]
    pub created_by: Actor,
}

fn actor_name<S: serde::Serializer>(a: &Actor, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(match a {
        Actor::User => "user",
        Actor::Agent => "agent",
    })
}

impl ShapeInfo {
    fn of(s: &ManualShape, created_by: Actor) -> Self {
        Self {
            id: s.id,
            page: s.page as usize,
            name: s.name.clone(),
            z_order: s.z_order,
            kind: match s.geometry {
                ShapeGeometry::Rect { .. } => "rect",
                ShapeGeometry::Polygon { .. } => "polygon",
            },
            points: s.geometry.ring(),
            bbox_pt: s.geometry.bbox(),
            area_pt2: s.geometry.area(),
            created_by,
        }
    }
}

/// The current shapes of `history`, by id, with who created each.
pub(crate) fn current(history: &History) -> BTreeMap<u32, (ManualShape, Actor)> {
    let mut out: BTreeMap<u32, (ManualShape, Actor)> = BTreeMap::new();
    for op in history.active() {
        match &op.kind {
            OperationKind::CreateShape(s) => {
                out.insert(s.id, ((**s).clone(), op.actor));
            }
            OperationKind::TransformShape {
                id,
                geometry,
                name,
                z_order,
            } => {
                if let Some((s, _)) = out.get_mut(id) {
                    s.geometry = geometry.clone();
                    if let Some(n) = name {
                        s.name = n.clone();
                    }
                    if let Some(z) = z_order {
                        s.z_order = *z;
                    }
                }
            }
            OperationKind::DeleteShape { id } => {
                out.remove(id);
            }
            _ => {}
        }
    }
    out
}

/// Shapes under active protection.
fn protected(history: &History) -> std::collections::BTreeSet<u32> {
    let mut out = std::collections::BTreeSet::new();
    for op in history.active() {
        if let OperationKind::Protect { shapes, on, .. } = &op.kind {
            for id in shapes {
                if *on {
                    out.insert(*id);
                } else {
                    out.remove(id);
                }
            }
        }
    }
    out
}

/// The shapes of the project (on `page`, if given), by id.
pub fn shapes(dir: &Path, page: Option<usize>) -> Result<Vec<ShapeInfo>> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    Ok(current(&history)
        .values()
        .filter(|(s, _)| page.is_none_or(|p| s.page as usize == p))
        .map(|(s, a)| ShapeInfo::of(s, *a))
        .collect())
}

/// The pixels of `shapes` on a grid of `dpi` over a page of `size_pt`
/// (their union, clipped to the page); `None` when no pixel centre lies
/// inside.
pub(crate) fn mask(
    shapes: &[&ManualShape],
    dpi: f64,
    size_pt: (f64, f64),
) -> Result<Option<CropMask>> {
    let k = dpi / 72.0;
    let edge = |v: f64| (v * k).ceil().clamp(1.0, 200_000.0) as u32;
    let (w, h) = (edge(size_pt.0), edge(size_pt.1));
    let rings: Vec<Vec<[f64; 2]>> = shapes
        .iter()
        .map(|s| {
            s.geometry
                .ring()
                .iter()
                .map(|p| [p[0] * k, p[1] * k])
                .collect()
        })
        .collect();
    let refs: Vec<&[[f64; 2]]> = rings.iter().map(Vec::as_slice).collect();
    planpaint_raster::polygon::rings_mask(&refs, w, h).map_err(|e| err(ErrorKind::Engine, e))
}

fn report(op: String, project_revision: u64, area_pt2: f64) -> OpReport {
    OpReport {
        op,
        project_revision,
        analysis_revision: 0,
        pixels: 0,
        area_pt2,
    }
}

/// Records a new shape on `page` (0-based). Its id is one more than any
/// shape id in the history, undone ones included, so ids are never reused.
pub fn create_shape(
    dir: &Path,
    actor: Actor,
    page: usize,
    name: &str,
    z_order: i32,
    geometry: ShapeGeometry,
    expected_revision: Option<u64>,
) -> Result<(ShapeInfo, OpReport)> {
    let revision = current_revision(dir, expected_revision)?;
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let id = history
        .operations()
        .iter()
        .filter_map(|o| match &o.kind {
            OperationKind::CreateShape(s) => Some(s.id),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| err(ErrorKind::Project, "too many shapes"))?;
    let page = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "bad page"))?;
    let shape = ManualShape {
        id,
        page,
        name: name.trim().to_string(),
        z_order,
        geometry,
    };
    shape.validate().map_err(|e| err(ErrorKind::Input, e))?;
    let info = ShapeInfo::of(&shape, actor);
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::CreateShape(Box::new(shape)),
        Some(revision),
    )
    .map_err(history_err)?;
    let area = info.area_pt2;
    Ok((info, report(op.to_string(), project_revision, area)))
}

/// The current shape `id`, refusing an agent that would change a user's
/// shape (ADR 0008).
fn editable(dir: &Path, actor: Actor, id: u32) -> Result<ManualShape> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let (shape, creator) = current(&history)
        .remove(&id)
        .ok_or_else(|| err(ErrorKind::Input, format!("shape {id} does not exist")))?;
    if actor == Actor::Agent && creator == Actor::User {
        return Err(err(
            ErrorKind::Approval,
            format!("shape {id} was drawn by the user; only the user may change it"),
        ));
    }
    if actor == Actor::Agent && protected(&history).contains(&id) {
        return Err(err(
            ErrorKind::Approval,
            format!("shape {id} is protected; only the user may change it"),
        ));
    }
    Ok(shape)
}

/// Replaces shape `id`'s geometry, and its name or z order when given.
/// Its paints follow the new outline.
pub fn transform_shape(
    dir: &Path,
    actor: Actor,
    id: u32,
    geometry: ShapeGeometry,
    name: Option<&str>,
    z_order: Option<i32>,
    expected_revision: Option<u64>,
) -> Result<(ShapeInfo, OpReport)> {
    let revision = current_revision(dir, expected_revision)?;
    let mut shape = editable(dir, actor, id)?;
    shape.geometry = geometry.clone();
    if let Some(n) = name {
        shape.name = n.trim().to_string();
    }
    if let Some(z) = z_order {
        shape.z_order = z;
    }
    shape.validate().map_err(|e| err(ErrorKind::Input, e))?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::TransformShape {
            id,
            geometry,
            name: name.map(|n| n.trim().to_string()),
            z_order,
        },
        Some(revision),
    )
    .map_err(history_err)?;
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let creator = current(&history).get(&id).map_or(actor, |(_, a)| *a);
    let info = ShapeInfo::of(&shape, creator);
    let area = info.area_pt2;
    Ok((info, report(op.to_string(), project_revision, area)))
}

/// Removes shape `id`; its paints stop showing (undo brings both back).
pub fn delete_shape(
    dir: &Path,
    actor: Actor,
    id: u32,
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    let revision = current_revision(dir, expected_revision)?;
    let shape = editable(dir, actor, id)?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::DeleteShape { id },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(report(
        op.to_string(),
        project_revision,
        shape.geometry.area(),
    ))
}

/// Checks that every id names a current shape, all on one page, and
/// returns that page with the sorted ids and their summed area.
pub(crate) fn resolve(dir: &Path, ids: &[u32]) -> Result<(u32, Vec<u32>, f64)> {
    if ids.is_empty() {
        return Err(err(ErrorKind::Input, "name at least one shape"));
    }
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let now = current(&history);
    let mut sorted: Vec<u32> = ids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut page = None;
    let mut area = 0.0;
    for id in &sorted {
        let (s, _) = now
            .get(id)
            .ok_or_else(|| err(ErrorKind::Input, format!("shape {id} does not exist")))?;
        if page.is_some_and(|p| p != s.page) {
            return Err(err(
                ErrorKind::Input,
                "shapes of one paint must be on one page",
            ));
        }
        page = Some(s.page);
        area += s.geometry.area();
    }
    Ok((page.unwrap_or(0), sorted, area))
}
