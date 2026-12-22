//! Painting, approvals and history (tasks 3.1, 3.2 and 3.6; ADR 0003, D-024).
//!
//! Paint policy (D-024, amended by the maintainer on 2026-12-18): the agent
//! decides what each region is and may paint any region (candidate,
//! fragment, merged, closed by its own barrier). Protection is the only
//! hard limit: protected pixels are never painted. Approvals are still
//! recorded for the user's own bookkeeping but no longer gate agent paints.

use crate::{Engine, Error, ErrorKind, Result, err, load_stored, store_err, vision_err};
use planpaint_domain::{
    Actor, Anchor, BlendMode, ChildPolicy, History, ManualShape, Material, Opacity, OperationKind,
    PatternSettings, RegionRef, Rgb, Sha256,
};
use planpaint_raster::CropMask;
use planpaint_raster::compose::{Paint, Pattern, PatternBlend, Tone};
use planpaint_store_fs::StoredAnalysis;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A solid colour paint request.
#[derive(Debug, Clone, PartialEq)]
pub struct SolidPaint {
    /// Analysis whose region ids are named; the latest if `None`.
    pub analysis_revision: Option<u64>,
    /// Region ids (any order, duplicates removed).
    pub regions: Vec<u32>,
    pub children: ChildPolicy,
    pub color: Rgb,
    pub opacity: Opacity,
}

/// A material paint request (task 3.6).
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialPaint {
    /// Analysis whose region ids are named; the latest if `None`.
    pub analysis_revision: Option<u64>,
    /// Region ids (any order, duplicates removed).
    pub regions: Vec<u32>,
    pub children: ChildPolicy,
    /// An active material id.
    pub material: String,
    /// This paint's pattern settings; the material's defaults if `None`.
    pub settings: Option<PatternSettings>,
}

/// What an active paint puts on its area.
#[derive(Debug, Clone, PartialEq)]
pub enum PaintFill {
    Solid {
        color: Rgb,
        opacity: Opacity,
    },
    Material {
        material: String,
        settings: PatternSettings,
    },
}

/// The outcome of a recorded operation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpReport {
    /// `op-NNNNNN`.
    pub op: String,
    /// Project revision after the operation.
    pub project_revision: u64,
    pub analysis_revision: u64,
    /// Effective paint area in analysis pixels (0 for approvals).
    pub pixels: u64,
    /// The same area in square points.
    pub area_pt2: f64,
}

/// One active paint with its effective area, from replaying the history.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectivePaint {
    pub op: String,
    pub actor: Actor,
    pub analysis_revision: u64,
    pub page: usize,
    /// Analysis resolution the mask is drawn at.
    pub dpi: f64,
    pub fill: PaintFill,
    /// Covered pixels on the analysis canvas; ink is never covered.
    pub mask: CropMask,
}

fn sorted(ids: &[u32]) -> Vec<u32> {
    let set: BTreeSet<u32> = ids.iter().copied().collect();
    set.into_iter().collect()
}

fn pt2(pixels: u64, dpi: f64) -> f64 {
    let k = 72.0 / dpi;
    crate::cpt(pixels as f64 * k * k)
}

pub(crate) fn history_err(e: planpaint_store_fs::Error) -> Error {
    match e {
        planpaint_store_fs::Error::Conflict { .. } | planpaint_store_fs::Error::Locked(_) => {
            err(ErrorKind::Conflict, e)
        }
        planpaint_store_fs::Error::NothingToUndo | planpaint_store_fs::Error::NothingToRedo => {
            err(ErrorKind::Input, e)
        }
        planpaint_store_fs::Error::NotTheAgents(_) => err(ErrorKind::Approval, e),
        other => store_err(other),
    }
}

/// Checks the expected revision before any work, and returns the revision
/// the write must still find (so a check made outside the lock stays valid).
pub(crate) fn current_revision(dir: &Path, expected: Option<u64>) -> Result<u64> {
    let actual = planpaint_store_fs::read_manifest(dir)
        .map_err(store_err)?
        .revision;
    match expected {
        Some(e) if e != actual => Err(history_err(planpaint_store_fs::Error::Conflict {
            expected: e,
            actual,
        })),
        _ => Ok(actual),
    }
}

/// One item of [`Engine::paint_batch`].
#[derive(Debug, Clone, PartialEq)]
pub enum PaintRequest {
    Solid(SolidPaint),
    Material(MaterialPaint),
    /// Paints manual shapes (ADR 0008).
    Shape(ShapePaint),
}

/// A paint of manual shapes (ADR 0008): it follows the shapes' current
/// outlines and composes above region paints, by z order.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapePaint {
    /// Shape ids on one page (any order, duplicates removed).
    pub shapes: Vec<u32>,
    pub fill: ShapeFill,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeFill {
    Solid {
        color: Rgb,
        opacity: Opacity,
    },
    Material {
        material: String,
        /// The material's defaults if `None`.
        settings: Option<PatternSettings>,
    },
}

/// Most paints in one batch.
pub const MAX_BATCH: usize = 100;

/// A checked paint, not yet recorded.
struct Planned {
    kind: OperationKind,
    analysis_revision: u64,
    pixels: u64,
    area_pt2: f64,
}

impl Engine {
    /// Records a solid colour paint after checking its targets. The project must still be at `expected_revision`
    /// when given; either way it must not change while the paint is checked.
    pub fn paint_solid(
        &self,
        dir: &Path,
        actor: Actor,
        paint: SolidPaint,
        expected_revision: Option<u64>,
    ) -> Result<OpReport> {
        let mut r = self.paint_batch(
            dir,
            actor,
            vec![PaintRequest::Solid(paint)],
            expected_revision,
        )?;
        Ok(r.remove(0))
    }

    /// Records a material paint (task 3.6). The material must be defined and
    /// the page must have a drawing scale, since tiles have a real size.
    pub fn paint_material(
        &self,
        dir: &Path,
        actor: Actor,
        paint: MaterialPaint,
        expected_revision: Option<u64>,
    ) -> Result<OpReport> {
        let mut r = self.paint_batch(
            dir,
            actor,
            vec![PaintRequest::Material(paint)],
            expected_revision,
        )?;
        Ok(r.remove(0))
    }

    /// Records several paints, all or nothing (task 4.2): every item is
    /// checked (targets, material and scale) against one
    /// project revision, then all are appended as consecutive operations in
    /// one write that costs one revision. Each stays its own operation for
    /// undo. An error names the 1-based item that failed.
    pub fn paint_batch(
        &self,
        dir: &Path,
        actor: Actor,
        paints: Vec<PaintRequest>,
        expected_revision: Option<u64>,
    ) -> Result<Vec<OpReport>> {
        self.record_paints(dir, actor, paints, expected_revision, MAX_BATCH)
    }

    /// [`Self::paint_batch`] with another size limit.
    pub(crate) fn record_paints(
        &self,
        dir: &Path,
        actor: Actor,
        paints: Vec<PaintRequest>,
        expected_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<OpReport>> {
        if paints.is_empty() || paints.len() > limit {
            return Err(err(
                ErrorKind::Input,
                format!("a batch holds 1 to {limit} paints"),
            ));
        }
        // The revision first: everything read below (defaults, scale,
        // analyses, approvals) belongs to the state the paints are appended
        // to (Codex 3B review), and the append refuses any other.
        let revision = current_revision(dir, expected_revision)?;
        let single = paints.len() == 1;
        // "The latest analysis" is resolved once, so a concurrent analysis
        // cannot bind two items to different analyses (Codex 4A review).
        let latest = planpaint_store_fs::list_analyses(dir)
            .map_err(store_err)?
            .iter()
            .map(|s| s.revision)
            .max();
        let mut paints = paints;
        for p in &mut paints {
            let slot = match p {
                PaintRequest::Solid(s) => &mut s.analysis_revision,
                PaintRequest::Material(m) => &mut m.analysis_revision,
                PaintRequest::Shape(_) => continue,
            };
            if slot.is_none() {
                *slot = latest;
            }
        }
        let mut planned = Vec::with_capacity(paints.len());
        for (i, p) in paints.into_iter().enumerate() {
            let checked = match p {
                PaintRequest::Solid(p) => self.plan_solid(dir, p),
                PaintRequest::Material(p) => self.plan_material(dir, p),
                PaintRequest::Shape(p) => plan_shape(dir, p),
            };
            planned.push(checked.map_err(|mut e| {
                if !single {
                    e.message = format!("paint {}: {}", i + 1, e.message);
                }
                e
            })?);
        }
        let kinds = planned.iter().map(|p| p.kind.clone()).collect();
        let (ids, project_revision) =
            planpaint_store_fs::append_many(dir, actor, kinds, Some(revision))
                .map_err(history_err)?;
        Ok(ids
            .into_iter()
            .zip(planned)
            .map(|(id, p)| OpReport {
                op: id.to_string(),
                project_revision,
                analysis_revision: p.analysis_revision,
                pixels: p.pixels,
                area_pt2: p.area_pt2,
            })
            .collect())
    }

    fn plan_solid(&self, dir: &Path, paint: SolidPaint) -> Result<Planned> {
        let (color, opacity) = (paint.color, paint.opacity);
        self.plan_paint(
            dir,
            paint.analysis_revision,
            &paint.regions,
            paint.children,
            |_, targets, children| {
                Ok(OperationKind::PaintSolid {
                    shapes: vec![],
                    targets,
                    children,
                    color,
                    opacity,
                })
            },
        )
    }

    fn plan_material(&self, dir: &Path, paint: MaterialPaint) -> Result<Planned> {
        let material = active_material(dir, &paint.material)?;
        let settings = paint.settings.unwrap_or(material.defaults);
        settings.validate().map_err(|e| err(ErrorKind::Input, e))?;
        let id = paint.material;
        self.plan_paint(
            dir,
            paint.analysis_revision,
            &paint.regions,
            paint.children,
            |stored, targets, children| {
                if crate::page_scale(dir, stored.page)?.is_none() {
                    return Err(err(
                        ErrorKind::Input,
                        format!(
                            "page {} has no drawing scale; set it before painting materials",
                            stored.page + 1
                        ),
                    ));
                }
                Ok(OperationKind::PaintMaterial {
                    shapes: vec![],
                    targets,
                    children,
                    material: id,
                    settings,
                })
            },
        )
    }

    /// Checks targets and builds the operation `make` returns, without
    /// recording it.
    fn plan_paint(
        &self,
        dir: &Path,
        analysis_revision: Option<u64>,
        regions: &[u32],
        children: ChildPolicy,
        make: impl FnOnce(&StoredAnalysis, Vec<RegionRef>, ChildPolicy) -> Result<OperationKind>,
    ) -> Result<Planned> {
        if regions.is_empty() {
            return Err(err(ErrorKind::Input, "name at least one region"));
        }
        let stored = load_stored(dir, analysis_revision)?;
        let ids = sorted(regions);
        let mask =
            planpaint_vision::paint::paint_mask(&stored.labels, &stored.regions, &ids, &children)
                .map_err(vision_err)?;
        let targets = ids
            .iter()
            .map(|&region| RegionRef {
                analysis_revision: stored.revision,
                region,
            })
            .collect();
        let kind = make(&stored, targets, children)?;
        let pixels = mask.area();
        Ok(Planned {
            kind,
            analysis_revision: stored.revision,
            pixels,
            area_pt2: pt2(pixels, stored.dpi),
        })
    }
}

/// Checks a shape paint and builds its operation, without recording it.
fn plan_shape(dir: &Path, paint: ShapePaint) -> Result<Planned> {
    let (page, shapes, area_pt2) = crate::shape::resolve(dir, &paint.shapes)?;
    let kind = match paint.fill {
        ShapeFill::Solid { color, opacity } => OperationKind::PaintSolid {
            targets: Vec::new(),
            shapes,
            children: ChildPolicy::Exclude,
            color,
            opacity,
        },
        ShapeFill::Material { material, settings } => {
            let m = active_material(dir, &material)?;
            let settings = settings.unwrap_or(m.defaults);
            settings.validate().map_err(|e| err(ErrorKind::Input, e))?;
            if crate::page_scale(dir, page as usize)?.is_none() {
                return Err(err(
                    ErrorKind::Input,
                    format!(
                        "page {} has no drawing scale; set it before painting materials",
                        page + 1
                    ),
                ));
            }
            OperationKind::PaintMaterial {
                targets: Vec::new(),
                shapes,
                children: ChildPolicy::Exclude,
                material,
                settings,
            }
        }
    };
    Ok(Planned {
        kind,
        analysis_revision: 0,
        pixels: 0,
        area_pt2,
    })
}

/// Protects manual shapes from paint, or lifts that protection (users
/// only), like [`protect`] for regions (ADR 0008).
pub fn protect_shapes(
    dir: &Path,
    actor: Actor,
    shapes: &[u32],
    on: bool,
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    if actor == Actor::Agent && !on {
        return Err(err(
            ErrorKind::Approval,
            "only the user may lift protection",
        ));
    }
    let revision = current_revision(dir, expected_revision)?;
    let (_, shapes, area_pt2) = crate::shape::resolve(dir, shapes)?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::Protect {
            targets: Vec::new(),
            shapes,
            children: ChildPolicy::Exclude,
            on,
        },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(OpReport {
        op: op.to_string(),
        project_revision,
        analysis_revision: 0,
        pixels: 0,
        area_pt2,
    })
}

/// The active definition of material `id`.
pub(crate) fn active_material(dir: &Path, id: &str) -> Result<Material> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    history
        .active()
        .into_iter()
        .rev()
        .find_map(|op| match &op.kind {
            OperationKind::DefineMaterial(m) if m.id == id => Some((**m).clone()),
            _ => None,
        })
        .ok_or_else(|| err(ErrorKind::Input, format!("material {id:?} is not defined")))
}

/// A protect or unprotect request (task 4.4).
#[derive(Debug, Clone, PartialEq)]
pub struct Protection {
    /// Analysis whose region ids are named; the latest if `None`.
    pub analysis_revision: Option<u64>,
    /// Region ids (any order, duplicates removed).
    pub regions: Vec<u32>,
    pub children: ChildPolicy,
    /// `true` protects, `false` lifts protection (users only).
    pub on: bool,
}

/// Protects regions from paint, or lifts protection (task 4.4). Protected
/// pixels are never painted, by earlier or later paints, until a user lifts
/// the protection. An agent may protect any region (it only restricts
/// painting), but may not lift protection.
pub fn protect(
    dir: &Path,
    actor: Actor,
    request: Protection,
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    if actor == Actor::Agent && !request.on {
        return Err(err(
            ErrorKind::Approval,
            "only the user may lift protection",
        ));
    }
    let revision = current_revision(dir, expected_revision)?;
    let stored = load_stored(dir, request.analysis_revision)?;
    let ids = sorted(&request.regions);
    let mask = planpaint_vision::paint::paint_mask(
        &stored.labels,
        &stored.regions,
        &ids,
        &request.children,
    )
    .map_err(vision_err)?;
    let targets = ids
        .iter()
        .map(|&region| RegionRef {
            analysis_revision: stored.revision,
            region,
        })
        .collect();
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::Protect {
            shapes: vec![],
            targets,
            children: request.children,
            on: request.on,
        },
        Some(revision),
    )
    .map_err(history_err)?;
    let pixels = mask.area();
    Ok(OpReport {
        op: op.to_string(),
        project_revision,
        analysis_revision: stored.revision,
        pixels,
        area_pt2: pt2(pixels, stored.dpi),
    })
}

/// The default pattern settings of active material `id`, for interfaces
/// that override some of them (task 3.11).
pub fn material_defaults(dir: &Path, id: &str) -> Result<PatternSettings> {
    Ok(active_material(dir, id)?.defaults)
}

/// Records the user's approval of regions (D-024). Since the 2026-12-18
/// amendment approvals no longer gate agent paints; they remain a record of
/// the user's intent. There is no agent variant: user interfaces call this only on a person's
/// explicit request, and the MCP server never exposes it.
pub fn approve_regions(
    dir: &Path,
    analysis_revision: Option<u64>,
    regions: &[u32],
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    let revision = current_revision(dir, expected_revision)?;
    let stored = load_stored(dir, analysis_revision)?;
    let ids = sorted(regions);
    if ids.is_empty() {
        return Err(err(ErrorKind::Input, "name at least one region"));
    }
    for &id in &ids {
        if stored
            .regions
            .get(id)
            .is_none_or(|r| !r.kept || r.area == 0)
        {
            return Err(vision_err(planpaint_vision::VisionError::UnknownRegion(id)));
        }
    }
    let targets = ids
        .iter()
        .map(|&region| RegionRef {
            analysis_revision: stored.revision,
            region,
        })
        .collect();
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        Actor::User,
        OperationKind::ApproveRegions { targets },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(OpReport {
        op: op.to_string(),
        project_revision,
        analysis_revision: stored.revision,
        pixels: 0,
        area_pt2: 0.0,
    })
}

/// Undoes the active operation. Returns the new head (`None` when nothing
/// is active) and the project revision.
pub fn undo(dir: &Path, expected_revision: Option<u64>) -> Result<(Option<String>, u64)> {
    undo_as(dir, Actor::User, expected_revision)
}

/// [`undo`] for `actor`: an agent may undo only its own operations, so it
/// cannot lift a user's protection or withdraw a user's paint or approval
/// (Codex 4A review).
pub fn undo_as(
    dir: &Path,
    actor: Actor,
    expected_revision: Option<u64>,
) -> Result<(Option<String>, u64)> {
    let (head, rev) =
        planpaint_store_fs::undo_as(dir, actor, expected_revision).map_err(history_err)?;
    Ok((head.map(|h| h.to_string()), rev))
}

/// Redoes the newest undone operation. Returns the new head and revision.
pub fn redo(dir: &Path, expected_revision: Option<u64>) -> Result<(String, u64)> {
    redo_as(dir, Actor::User, expected_revision)
}

/// [`redo`] for `actor`: an agent may redo only its own operations, so it
/// cannot restore an undone user approval, paint or unprotect.
pub fn redo_as(dir: &Path, actor: Actor, expected_revision: Option<u64>) -> Result<(String, u64)> {
    let (head, rev) =
        planpaint_store_fs::redo_as(dir, actor, expected_revision).map_err(history_err)?;
    Ok((head.to_string(), rev))
}

/// Replays the active history: every active paint, oldest first, with its
/// effective area. Later paints cover earlier ones where they overlap.
/// Holds every mask at once; [`Engine::painted`] streams instead.
pub fn effective_paints(dir: &Path) -> Result<Vec<EffectivePaint>> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let mut out = Vec::new();
    let grid = ShapeGrid {
        dpi: SHAPE_REPORT_DPI,
        size_pt: None,
    };
    replay(dir, &history, None, grid, None, |p| {
        out.push(p);
        Ok(())
    })?;
    Ok(out)
}

/// The grid shape paints are reported on outside a composition.
const SHAPE_REPORT_DPI: f64 = 150.0;

/// The grid shapes are drawn on: its dpi and, when known, the page size
/// in points (otherwise taken from an analysis of the page).
#[derive(Clone, Copy)]
pub(crate) struct ShapeGrid {
    pub dpi: f64,
    pub size_pt: Option<(f64, f64)>,
}

/// Where a replayed operation's mask lies. Shape operations have no
/// analysis (`revision` 0) and are drawn on the grid the caller asked for.
pub(crate) struct Area {
    pub revision: u64,
    pub page: usize,
    pub dpi: f64,
}

/// Calls `f` for each active paint (on `page`, if given): region paints
/// oldest first, then shape paints by z order and age (ADR 0008), drawn at
/// `grid`. Analyses on other pages are never loaded, and one analysis
/// is kept at a time, so memory stays at one label map plus one mask (Codex
/// 3A review).
pub(crate) fn replay(
    dir: &Path,
    history: &History,
    page: Option<usize>,
    grid: ShapeGrid,
    budget_bytes: Option<u64>,
    mut f: impl FnMut(EffectivePaint) -> Result<()>,
) -> Result<()> {
    replay_ops(
        dir,
        history,
        page,
        grid,
        true,
        budget_bytes,
        |op, area, mask| {
            let fill = match &op.kind {
                OperationKind::PaintSolid { color, opacity, .. } => PaintFill::Solid {
                    color: *color,
                    opacity: *opacity,
                },
                OperationKind::PaintMaterial {
                    material, settings, ..
                } => PaintFill::Material {
                    material: material.clone(),
                    settings: *settings,
                },
                _ => return Ok(()),
            };
            f(EffectivePaint {
                op: op.id.to_string(),
                actor: op.actor,
                analysis_revision: area.revision,
                page: area.page,
                dpi: area.dpi,
                fill,
                mask,
            })
        },
    )
}

/// Calls `f(on, mask, dpi)` for each active protect or unprotect operation
/// (on `page`, if given), oldest first (task 4.4), shapes drawn at
/// `grid`.
pub(crate) fn replay_protection(
    dir: &Path,
    history: &History,
    page: Option<usize>,
    grid: ShapeGrid,
    budget_bytes: Option<u64>,
    mut f: impl FnMut(bool, CropMask, f64) -> Result<()>,
) -> Result<()> {
    replay_ops(
        dir,
        history,
        page,
        grid,
        false,
        budget_bytes,
        |op, area, mask| match op.kind {
            OperationKind::Protect { on, .. } => f(on, mask, area.dpi),
            _ => Ok(()),
        },
    )
}

/// Resolves the area of every active operation that names regions with a
/// child policy, or shapes (paints and protection), oldest first. With
/// `defer_shapes`, shape operations come after all region operations, by
/// their highest z order and then their age.
fn replay_ops(
    dir: &Path,
    history: &History,
    page: Option<usize>,
    grid: ShapeGrid,
    defer_shapes: bool,
    budget_bytes: Option<u64>,
    mut f: impl FnMut(&planpaint_domain::Operation, &Area, CropMask) -> Result<()>,
) -> Result<()> {
    let listed = planpaint_store_fs::list_analyses(dir).map_err(store_err)?;
    let pages: BTreeMap<u64, usize> = listed.iter().map(|s| (s.revision, s.page)).collect();
    // Page sizes in points, from any analysis of the page, bound shape
    // masks to the page (a far-off shape must not allocate a huge canvas).
    let sizes: BTreeMap<usize, (f64, f64)> = listed
        .iter()
        .map(|s| {
            let k = 72.0 / s.dpi;
            (s.page, (f64::from(s.width) * k, f64::from(s.height) * k))
        })
        .collect();
    let size_of = |page: usize| grid.size_pt.or_else(|| sizes.get(&page).copied());
    let shapes_now = crate::shape::current(history);
    // (z order, age, operation, its live shapes at that z order).
    let mut deferred: Vec<(i32, usize, &planpaint_domain::Operation, Vec<&ManualShape>)> =
        Vec::new();
    let mut cached: Option<StoredAnalysis> = None;
    let active = history.active();
    for (index, op) in active.iter().enumerate() {
        let (targets, children) = match &op.kind {
            OperationKind::PaintSolid {
                targets, children, ..
            }
            | OperationKind::PaintMaterial {
                targets, children, ..
            }
            | OperationKind::Protect {
                targets, children, ..
            } => (targets, children),
            _ => continue,
        };
        if targets.is_empty() {
            // A shape operation (ADR 0008): shapes deleted since are skipped.
            let live: Vec<&ManualShape> = op
                .kind
                .shapes()
                .iter()
                .filter_map(|id| shapes_now.get(id).map(|(s, _)| s))
                .collect();
            let Some(first) = live.first() else {
                continue;
            };
            if page.is_some_and(|p| p != first.page as usize) {
                continue;
            }
            if defer_shapes {
                // Each z order of the paint's shapes composes at its own
                // place (Codex G4 review): a low shape of a paint never
                // covers a higher shape painted separately.
                let zs: BTreeSet<i32> = live.iter().map(|s| s.z_order).collect();
                for z in zs {
                    let group = live.iter().copied().filter(|s| s.z_order == z).collect();
                    deferred.push((z, index, op, group));
                }
            } else {
                emit_shapes(op, &live, grid.dpi, size_of(first.page as usize), &mut f)?;
            }
            continue;
        }
        let rev = targets[0].analysis_revision;
        if targets.iter().any(|t| t.analysis_revision != rev) {
            return Err(err(
                ErrorKind::Project,
                format!("{}: targets span several analyses", op.id),
            ));
        }
        let Some(&on) = pages.get(&rev) else {
            return Err(err(
                ErrorKind::Project,
                format!("{}: analysis {rev} does not exist", op.id),
            ));
        };
        if page.is_some_and(|p| p != on) {
            continue;
        }
        if cached.as_ref().is_none_or(|c| c.revision != rev) {
            drop(cached.take()); // free the old label map before loading
            cached = Some(
                planpaint_store_fs::load_analysis_budget(dir, rev, budget_bytes)
                    .map_err(store_err)?,
            );
        }
        let stored = cached.as_ref().expect("just loaded");
        let ids: Vec<u32> = targets.iter().map(|t| t.region).collect();
        let mask =
            planpaint_vision::paint::paint_mask(&stored.labels, &stored.regions, &ids, children)
                .map_err(|e| err(ErrorKind::Project, format!("{}: {e}", op.id)))?;
        let area = Area {
            revision: stored.revision,
            page: stored.page,
            dpi: stored.dpi,
        };
        f(op, &area, mask)?;
    }
    drop(cached);
    deferred.sort_by_key(|&(z, index, _, _)| (z, index));
    for (_, _, op, live) in deferred {
        let size = live.first().and_then(|s| size_of(s.page as usize));
        emit_shapes(op, &live, grid.dpi, size, &mut f)?;
    }
    Ok(())
}

fn emit_shapes(
    op: &planpaint_domain::Operation,
    live: &[&ManualShape],
    dpi: f64,
    size_pt: Option<(f64, f64)>,
    f: &mut impl FnMut(&planpaint_domain::Operation, &Area, CropMask) -> Result<()>,
) -> Result<()> {
    let Some(first) = live.first() else {
        return Ok(());
    };
    // Without a known page size there is no canvas to bound the mask.
    let Some(size_pt) = size_pt else {
        return Ok(());
    };
    let Some(mask) = crate::shape::mask(live, dpi, size_pt)? else {
        return Ok(());
    };
    let area = Area {
        revision: 0,
        page: first.page as usize,
        dpi,
    };
    f(op, &area, mask)
}

/// Which logical layers a composition shows (task 3.8, PROJECT_SPEC §5.6).
///
/// Order is fixed: the drawing, then the paints in history order (each
/// pixel takes the last visible paint covering it, solid or material), then
/// the annotations. Hiding a layer skips its paints, so a solid paint a
/// material paint replaced shows again when materials are hidden. Ink is
/// never painted, so lines stay on top of every paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Layers {
    /// The rendered page; hidden, paints are drawn over white paper.
    pub drawing: bool,
    pub solid: bool,
    pub material: bool,
    /// The legend number of each visible paint, at a point of its area.
    pub annotations: bool,
}

impl Default for Layers {
    /// Drawing and both paint layers; no annotations.
    fn default() -> Self {
        Self {
            drawing: true,
            solid: true,
            material: true,
            annotations: false,
        }
    }
}

/// The layer a paint belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintLayer {
    Solid,
    Material,
}

/// One paint of a composition, numbered as the annotations show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LegendEntry {
    /// 1-based, in history order among the visible layers' paints.
    pub number: u32,
    pub op: String,
    pub layer: PaintLayer,
    /// `#rrggbb` for solid paints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    pub opacity: f64,
    /// Output pixels this paint shows on (0 if later paints cover it).
    pub visible_pixels: u64,
    /// Where its number is drawn, output pixels `[x0, y0, x1, y1)`; `None`
    /// without annotations, with no visible pixels, or if it did not fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_box: Option<[u32; 4]>,
}

/// A composed page with its legend.
#[derive(Debug, Clone, PartialEq)]
pub struct Composition {
    pub preview: crate::Preview,
    pub layers: Layers,
    pub legend: Vec<LegendEntry>,
    /// Boundary safety and line preservation of this image (task 3.10).
    pub quality: crate::QualityReport,
}

impl Engine {
    /// The page with its active paints composed over it (ADR 0002 reference
    /// composition: 8-bit sRGB Multiply, later paints replace earlier ones,
    /// ink stays dark), with the default [`Layers`]. Rendered at `dpi`, or
    /// at the resolution of the page's newest painted analysis (150 if
    /// none). Writes nothing.
    pub fn painted(
        &self,
        dir: &Path,
        page: usize,
        dpi: Option<u32>,
        budget_bytes: u64,
    ) -> Result<crate::Preview> {
        Ok(self
            .compose_layers(dir, page, dpi, Layers::default(), budget_bytes)?
            .preview)
    }

    /// [`Engine::painted`] with a choice of layers, and the legend.
    pub fn compose_layers(
        &self,
        dir: &Path,
        page: usize,
        dpi: Option<u32>,
        layers: Layers,
        budget_bytes: u64,
    ) -> Result<Composition> {
        // One snapshot of the history for paints, materials and the scale,
        // reported with its revision (Codex 3B review).
        let (history, revision) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
        // The distance map for annotation anchors costs four bytes a pixel.
        // Beside the index grid: the grey page and the composed image (1 + 3
        // bytes a pixel), and the distance map for annotation anchors (4).
        let extra = if layers.annotations { 8 } else { 4 };
        let Prepared {
            dpi,
            base,
            top,
            fills,
            textures,
            mut legend,
            ..
        } = self.prepare(dir, &history, page, dpi, layers, extra, budget_bytes)?;
        let w = base.width();
        let paints = paints(&fills, &textures);
        let mut image = planpaint_raster::compose::compose_paints(&base, &top, &paints)
            .map_err(|e| err(ErrorKind::Engine, e))?;
        let mut counts = vec![0u64; legend.len()];
        for &t in &top {
            if let Some(c) = (t as usize).checked_sub(1).and_then(|k| counts.get_mut(k)) {
                *c += 1;
            }
        }
        for (entry, count) in legend.iter_mut().zip(counts) {
            entry.visible_pixels = count;
        }
        if layers.annotations {
            let anchors = deepest_pixels(&top, w, legend.len());
            for (i, (entry, anchor)) in legend.iter_mut().zip(anchors).enumerate() {
                let Some([x, y]) = anchor else {
                    continue;
                };
                // The whole label must lie on this paint's visible pixels,
                // so it never covers ink or another area (Codex 3C review):
                // the usual size, else the smallest, else none.
                let index = i as u32 + 1;
                let fits = |[x0, y0, x1, y1]: [u32; 4]| {
                    (y0..y1).all(|yy| {
                        let row = &top[(yy * w) as usize..][..w as usize];
                        row[x0 as usize..x1 as usize].iter().all(|&t| t == index)
                    })
                };
                let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                entry.label_box = [label_scale(dpi), 1].into_iter().find_map(|s| {
                    planpaint_vision::preview::stamp_number(
                        &mut image,
                        cx,
                        cy,
                        entry.number,
                        s,
                        fits,
                    )
                });
            }
        }
        // The quality report of exactly this image and snapshot, on the
        // buffers already held (Codex 3D review).
        let quality =
            crate::quality::measure(page, revision, dpi, layers, &base, &top, &legend, &image);
        Ok(Composition {
            preview: crate::Preview {
                revision,
                image,
                dpi,
            },
            layers,
            legend,
            quality,
        })
    }

    /// Renders the page and resolves its visible paints into an index grid
    /// (see [`Engine::compose_layers`]), from one history snapshot.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &self,
        dir: &Path,
        history: &History,
        page: usize,
        dpi: Option<u32>,
        layers: Layers,
        extra_bytes_per_pixel: u64,
        budget_bytes: u64,
    ) -> Result<Prepared> {
        crate::job::stage(crate::Stage::Composing)?;
        let dpi = match dpi {
            Some(d) => f64::from(d),
            None => painted_dpi(dir, history, page)?,
        };
        let profile = crate::RenderProfile::new(dpi, crate::Layout::Whole)
            .map_err(|e| err(ErrorKind::Input, e))?;
        let mut base = self.render(dir, page, profile, budget_bytes)?;
        let (w, h) = (base.width(), base.height());
        if !layers.drawing {
            base = planpaint_raster::Gray8::filled(w, h, 255)
                .map_err(|e| err(ErrorKind::Engine, format!("{e:?}")))?;
        }
        // The index grid costs four bytes per pixel, plus what the caller
        // needs per pixel afterwards: hold them to the budget.
        let grid_bytes = u64::from(w) * u64::from(h) * (4 + extra_bytes_per_pixel);
        if grid_bytes > budget_bytes {
            return Err(err(
                ErrorKind::Input,
                format!("composing needs {grid_bytes} bytes, more than the budget"),
            ));
        }
        let mut top = vec![0u32; w as usize * h as usize];
        // Materials and the scale as they are now: redefining a material or
        // the scale updates every paint that uses it.
        let library: BTreeMap<String, Material> = active_materials(history);
        let scale = crate::scale::scale_in(history, page);
        let mut fills: Vec<Fill> = Vec::new();
        let mut total_bytes = grid_bytes;
        // Texture sizes come from the stored PNG headers, never only from
        // the record (Codex 3B review).
        let mut sizes: BTreeMap<[u8; 32], (u32, u32)> = BTreeMap::new();
        let mut legend: Vec<LegendEntry> = Vec::new();
        let grid = ShapeGrid {
            dpi,
            size_pt: Some((
                f64::from(base.width()) * 72.0 / dpi,
                f64::from(base.height()) * 72.0 / dpi,
            )),
        };
        replay(dir, history, Some(page), grid, Some(budget_bytes), |p| {
            let shown = match p.fill {
                PaintFill::Solid { .. } => layers.solid,
                PaintFill::Material { .. } => layers.material,
            };
            if !shown {
                return Ok(());
            }
            let number = u32::try_from(legend.len() + 1)
                .map_err(|_| err(ErrorKind::Project, "too many paints"))?;
            legend.push(match &p.fill {
                PaintFill::Solid { color, opacity } => LegendEntry {
                    number,
                    op: p.op.clone(),
                    layer: PaintLayer::Solid,
                    color: Some(format!(
                        "#{:02x}{:02x}{:02x}",
                        color.0[0], color.0[1], color.0[2]
                    )),
                    material: None,
                    opacity: opacity.get(),
                    visible_pixels: 0,
                    label_box: None,
                },
                PaintFill::Material { material, settings } => LegendEntry {
                    number,
                    op: p.op.clone(),
                    layer: PaintLayer::Material,
                    color: None,
                    material: Some(material.clone()),
                    opacity: settings.opacity.get(),
                    visible_pixels: 0,
                    label_box: None,
                },
            });
            let fill = match p.fill {
                PaintFill::Solid { color, opacity } => Fill::Solid(color.0, opacity.get()),
                PaintFill::Material { material, settings } => {
                    let m = library.get(&material).ok_or_else(|| {
                        err(
                            ErrorKind::Project,
                            format!("{}: material {material:?} is not defined", p.op),
                        )
                    })?;
                    let mpp = scale.as_ref().map(|s| s.meters_per_point).ok_or_else(|| {
                        err(
                            ErrorKind::Project,
                            format!("{}: page {} has no drawing scale", p.op, page + 1),
                        )
                    })?;
                    let region_origin = {
                        let [x0, y0, ..] = p.mask.bbox();
                        let k = 72.0 / p.dpi;
                        [f64::from(x0) * k, f64::from(y0) * k]
                    };
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        sizes.entry(m.texture.0)
                    {
                        let (tw, th) =
                            planpaint_store_fs::texture_size(dir, &m.texture).map_err(store_err)?;
                        if [tw, th] != m.texture_px {
                            return Err(err(
                                ErrorKind::Project,
                                format!(
                                    "material {:?}: texture is {tw} x {th}, recorded as {} x {}",
                                    m.id, m.texture_px[0], m.texture_px[1]
                                ),
                            ));
                        }
                        total_bytes = total_bytes
                            .checked_add(u64::from(tw) * u64::from(th) * 3)
                            .ok_or_else(|| err(ErrorKind::Input, "composition too large"))?;
                        if total_bytes > budget_bytes {
                            return Err(err(
                                ErrorKind::Input,
                                format!(
                                    "composing needs {total_bytes} bytes, more than the budget"
                                ),
                            ));
                        }
                        slot.insert((tw, th));
                    }
                    let mut turned = settings;
                    if settings.grain {
                        turned.rotation_degrees += long_axis_degrees(&p.mask);
                    }
                    let affine = pattern_affine(m, &turned, mpp, dpi, region_origin);
                    Fill::Pattern {
                        texture: m.texture,
                        affine,
                        tint: settings.tint.map(|t| t.0),
                        tone: settings.tone.map(|t| t.0),
                        opacity: settings.opacity.get(),
                        blend: match settings.blend {
                            BlendMode::Multiply => PatternBlend::Multiply,
                            BlendMode::Normal => PatternBlend::Normal,
                        },
                    }
                }
            };
            fills.push(fill);
            let index = u32::try_from(fills.len())
                .map_err(|_| err(ErrorKind::Project, "too many paints"))?;
            planpaint_raster::compose::mark_fill(&mut top, w, h, &p.mask, p.dpi / dpi, index);
            Ok(())
        })?;
        // Protected areas take precedence over every paint (task 4.4): the
        // final protection state, one bit a pixel, clears the grid there.
        let mut protected: Vec<u64> = Vec::new();
        replay_protection(
            dir,
            history,
            Some(page),
            grid,
            Some(budget_bytes),
            |on, mask, mask_dpi| {
                if protected.is_empty() {
                    protected = vec![0; top.len().div_ceil(64)];
                }
                planpaint_raster::compose::mark_bits(
                    &mut protected,
                    w,
                    h,
                    &mask,
                    mask_dpi / dpi,
                    on,
                );
                Ok(())
            },
        )?;
        if !protected.is_empty() {
            for (i, t) in top.iter_mut().enumerate() {
                if protected[i / 64] >> (i % 64) & 1 == 1 {
                    *t = 0;
                }
            }
        }
        // Paint reaches into the lines around it, so the pixel steps of
        // slanted and curved edges hide under the line instead of showing
        // as white notches (most visible in the PDF, whose vector lines are
        // thinner than a raster pixel). Ink only, never paper; after protection,
        // so a protected area's paint does not reappear on its lines.
        if layers.drawing {
            planpaint_raster::compose::bleed_into_ink(
                &mut top,
                &base,
                bleed_radius(dpi),
                INK_BELOW,
            );
            // Paper slivers too small to be regions (between double lines,
            // along mask edges drawn at a higher dpi) take the one paint
            // around them instead of showing as white specks (task Q1).
            planpaint_raster::compose::fill_pockets(
                &mut top,
                &base,
                (!protected.is_empty()).then_some(protected.as_slice()),
                INK_BELOW,
                pocket_max_area(dpi),
                bleed_radius(dpi) as usize,
            );
        }
        let mut textures: BTreeMap<[u8; 32], planpaint_raster::Rgb8> = BTreeMap::new();
        for f in &fills {
            if let Fill::Pattern { texture, .. } = f
                && !textures.contains_key(&texture.0)
            {
                let t = planpaint_store_fs::load_texture(dir, texture).map_err(store_err)?;
                if Some(&(t.width(), t.height())) != sizes.get(&texture.0) {
                    return Err(err(ErrorKind::Project, "a texture changed while composing"));
                }
                textures.insert(texture.0, t);
            }
        }
        Ok(Prepared {
            dpi,
            base,
            top,
            fills,
            textures,
            legend,
            protected,
        })
    }
}

/// The resolution of the page's newest painted analysis (150 if none), and
/// its canvas size in pixels.
pub(crate) fn painted_grid(dir: &Path, history: &History, page: usize) -> Result<(f64, u64)> {
    let mut last = None;
    let grids: BTreeMap<u64, (usize, f64, u64)> = planpaint_store_fs::list_analyses(dir)
        .map_err(store_err)?
        .into_iter()
        .map(|s| {
            let px = u64::from(s.width) * u64::from(s.height);
            (s.revision, (s.page, s.dpi, px))
        })
        .collect();
    for op in history.active() {
        if let Some(t) = op.kind.targets().first()
            && matches!(
                op.kind,
                OperationKind::PaintSolid { .. } | OperationKind::PaintMaterial { .. }
            )
            && let Some(&(p, d, px)) = grids.get(&t.analysis_revision)
            && p == page
        {
            last = Some((d, px));
        }
    }
    Ok(last.unwrap_or((150.0, 0)))
}

/// The resolution of the page's newest painted analysis, 150 if none.
pub(crate) fn painted_dpi(dir: &Path, history: &History, page: usize) -> Result<f64> {
    Ok(painted_grid(dir, history, page)?.0)
}

/// Preferred default resolution of an export (task Q1): print quality, so
/// paint edges drawn from a 150 dpi analysis are refined against the page
/// rendered at the export resolution instead of being enlarged pixels.
pub const EXPORT_MIN_DPI: u32 = 300;

/// Bytes per pixel an export default is sized for: the largest composition
/// (the PDF export's grid, page and overlay buffers) needs about 19.
const EXPORT_BYTES_PER_PIXEL: u64 = 20;

/// The resolution an export uses when none is given: [`EXPORT_MIN_DPI`],
/// lowered so the page fits `budget_bytes` (an A1 sheet in the default
/// budget gets about 290 dpi), but never below the painted analysis
/// resolution.
pub(crate) fn export_dpi(
    dir: &Path,
    history: &History,
    page: usize,
    budget_bytes: u64,
) -> Result<u32> {
    let (d, px) = painted_grid(dir, history, page)?;
    let analysis = d.ceil() as u32;
    let mut want = EXPORT_MIN_DPI.max(analysis);
    if px > 0 {
        // Pixels grow with the square of the dpi.
        let fits = (budget_bytes / EXPORT_BYTES_PER_PIXEL) as f64 / px as f64;
        let cap = (d * fits.sqrt()).floor() as u32;
        want = want.min(cap.max(analysis));
    }
    Ok(want)
}

impl Engine {
    /// The resolution [`Engine::compose_layers`] should use for an export of
    /// `page` when the caller gives none (see [`EXPORT_MIN_DPI`]).
    pub fn export_dpi(&self, dir: &Path, page: usize, budget_bytes: u64) -> Result<u32> {
        let (history, _) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
        export_dpi(dir, &history, page, budget_bytes)
    }
}

/// Pixels darker than this are ink for `bleed_into_ink`: anti-aliased line
/// edges included, paper (255) and near-white excluded.
const INK_BELOW: u8 = 250;

/// Largest paper pocket [`fill_pockets`](planpaint_raster::compose::fill_pockets)
/// fills: 100 pt², the default minimum region area, so a pocket is always
/// something segmentation could not offer as a region.
fn pocket_max_area(dpi: f64) -> u64 {
    (100.0 * (dpi / 72.0) * (dpi / 72.0)) as u64
}

/// How far paint grows into ink: about 0.35 mm, two pixels at 150 dpi.
fn bleed_radius(dpi: f64) -> u32 {
    ((dpi / 75.0).round() as u32).max(1)
}

/// Glyph scale of annotation numbers: about 1.3 mm per font pixel row at
/// any dpi (two pixels at 150 dpi), never below two pixels.
fn label_scale(dpi: f64) -> u32 {
    ((dpi / 75.0).round() as u32).max(2)
}

/// For each paint index `1..=n` of `top`: its visible pixel farthest from
/// any other index and from the image edge (chessboard distance, two-pass
/// transform), or `None` if it shows nowhere. That is the centre of the
/// largest square inside the visible area, so a label there stays inside
/// even an L-shaped or two-room area. Ties go to the first pixel in row
/// order, so the result is deterministic.
fn deepest_pixels(top: &[u32], width: u32, n: usize) -> Vec<Option<[u32; 2]>> {
    let w = width as usize;
    let h = top.len().checked_div(w).unwrap_or(0);
    let mut d = vec![0u32; top.len()];
    // Distance through a neighbour: its distance if it has the same index,
    // 0 if it differs or lies outside the image.
    let via = |d: &[u32], i: usize, x: isize, y: isize| -> u32 {
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return 0;
        }
        let j = y as usize * w + x as usize;
        if top[j] == top[i] { d[j] } else { 0 }
    };
    for y in 0..h as isize {
        for x in 0..w as isize {
            let i = y as usize * w + x as usize;
            if top[i] == 0 {
                continue;
            }
            let m = [(-1, 0), (-1, -1), (0, -1), (1, -1)]
                .iter()
                .map(|&(dx, dy)| via(&d, i, x + dx, y + dy))
                .min()
                .unwrap_or(0);
            d[i] = m + 1;
        }
    }
    for y in (0..h as isize).rev() {
        for x in (0..w as isize).rev() {
            let i = y as usize * w + x as usize;
            if top[i] == 0 {
                continue;
            }
            let m = [(1, 0), (1, 1), (0, 1), (-1, 1)]
                .iter()
                .map(|&(dx, dy)| via(&d, i, x + dx, y + dy))
                .min()
                .unwrap_or(0);
            d[i] = d[i].min(m + 1);
        }
    }
    let mut best: Vec<Option<(u32, [u32; 2])>> = vec![None; n];
    for (i, (&t, &dist)) in top.iter().zip(&d).enumerate() {
        if let Some(b) = (t as usize).checked_sub(1).and_then(|k| best.get_mut(k))
            && b.is_none_or(|(bd, _)| dist > bd)
        {
            *b = Some((dist, [(i % w) as u32, (i / w) as u32]));
        }
    }
    best.into_iter().map(|b| b.map(|(_, p)| p)).collect()
}

/// A page ready to compose: base render, index grid, resolved paints.
pub(crate) struct Prepared {
    pub(crate) dpi: f64,
    pub(crate) base: planpaint_raster::Gray8,
    /// 1-based index into `fills` per output pixel, 0 for none.
    pub(crate) top: Vec<u32>,
    pub(crate) fills: Vec<Fill>,
    pub(crate) textures: BTreeMap<[u8; 32], planpaint_raster::Rgb8>,
    pub(crate) legend: Vec<LegendEntry>,
    /// One bit a pixel, set where the final protection holds; empty when
    /// nothing is protected.
    pub(crate) protected: Vec<u64>,
}

/// The raster paints for `fills`, borrowing the loaded textures.
pub(crate) fn paints<'a>(
    fills: &[Fill],
    textures: &'a BTreeMap<[u8; 32], planpaint_raster::Rgb8>,
) -> Vec<Paint<'a>> {
    fills
        .iter()
        .map(|f| match *f {
            Fill::Solid(color, opacity) => Paint::Solid { color, opacity },
            Fill::Pattern {
                texture,
                affine,
                tint,
                tone,
                opacity,
                blend,
            } => {
                let texture = &textures[&texture.0];
                Paint::Pattern(Pattern {
                    texture,
                    affine,
                    tint,
                    tone: tone.map(|t| Tone::fit(texture, tint, t)),
                    opacity,
                    blend,
                })
            }
        })
        .collect()
}

/// A paint resolved for composition, before textures are loaded.
pub(crate) enum Fill {
    Solid([u8; 3], f64),
    Pattern {
        texture: Sha256,
        affine: [f64; 6],
        tint: Option<[u8; 3]>,
        tone: Option<[u8; 3]>,
        opacity: f64,
        blend: PatternBlend,
    },
}

/// The page rotation, counter-clockwise in degrees within `(−90, 90]`, that
/// turns the x axis onto the long axis of `mask` (its principal axis from
/// second moments). Near-round areas, whose axis is not defined well, keep
/// the axis of their longer bounding-box side.
pub(crate) fn long_axis_degrees(mask: &CropMask) -> f64 {
    let [x0, y0, x1, y1] = mask.bbox();
    let (mut n, mut sx, mut sy) = (0f64, 0f64, 0f64);
    let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            if mask.contains(x, y) {
                let (fx, fy) = (f64::from(x - x0), f64::from(y - y0));
                n += 1.0;
                sx += fx;
                sy += fy;
                sxx += fx * fx;
                syy += fy * fy;
                sxy += fx * fy;
            }
        }
    }
    if n < 2.0 {
        return 0.0;
    }
    let (mx, my) = (sx / n, sy / n);
    let (a, b, c) = (sxx / n - mx * mx, syy / n - my * my, sxy / n - mx * my);
    // Eigenvalues of [[a, c], [c, b]].
    let d = ((a - b) * (a - b) / 4.0 + c * c).sqrt();
    let (big, small) = ((a + b) / 2.0 + d, (a + b) / 2.0 - d);
    if big <= small.max(0.0) * 1.2 {
        return if y1 - y0 > x1 - x0 { 90.0 } else { 0.0 };
    }
    // Image angle (y down, clockwise positive) of the principal axis; the
    // page rotation is counter-clockwise, so it is negated.
    let theta = 0.5 * (2.0 * c).atan2(a - b);
    let r = -theta.to_degrees();
    if r <= -90.0 { r + 180.0 } else { r }
}

/// The active materials by id.
pub(crate) fn active_materials(history: &History) -> BTreeMap<String, Material> {
    let mut out = BTreeMap::new();
    for op in history.active() {
        if let OperationKind::DefineMaterial(m) = &op.kind {
            out.insert(m.id.clone(), (**m).clone());
        }
    }
    out
}

/// SplitMix64: a fixed, well-mixed function of the seed.
fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The affine map from output pixel `(x, y)` to texture pixels.
///
/// Page point of the pixel centre: `p = (x + 0.5) · 72 / dpi`. Relative to
/// the anchor and in metres: `m = (p − anchor) · mpp − offset`. The pattern
/// is turned counter-clockwise on the page by the rotation, so texture space
/// is `m` turned back: `u = cos·mx − sin·my`, `v = sin·mx + cos·my` (y
/// down). One tile spans `tile_size_m · scale% / 100`. A non-zero seed
/// shifts the pattern by a fixed fraction of a tile.
pub(crate) fn pattern_affine(
    m: &Material,
    s: &PatternSettings,
    meters_per_point: f64,
    dpi: f64,
    region_origin: [f64; 2],
) -> [f64; 6] {
    let k = 72.0 / dpi;
    let a1 = meters_per_point * k;
    let anchor = match s.anchor {
        Anchor::Page => [0.0, 0.0],
        Anchor::Region => region_origin,
        Anchor::Point(p) => p,
    };
    let b1 = meters_per_point * (k * 0.5 - anchor[0]) - s.offset_m[0];
    let b2 = meters_per_point * (k * 0.5 - anchor[1]) - s.offset_m[1];
    let (sin, cos) = s.rotation_degrees.to_radians().sin_cos();
    let scale = s.scale_percent / 100.0;
    let fu = f64::from(m.texture_px[0]) / (m.tile_size_m[0] * scale);
    let fv = f64::from(m.texture_px[1]) / (m.tile_size_m[1] * scale);
    let (pu, pv) = if s.seed == 0 {
        (0.0, 0.0)
    } else {
        let h = mix(s.seed);
        (
            (h & 0xFFFF) as f64 / 65_536.0 * f64::from(m.texture_px[0]),
            ((h >> 16) & 0xFFFF) as f64 / 65_536.0 * f64::from(m.texture_px[1]),
        )
    };
    [
        fu * cos * a1,
        -fu * sin * a1,
        fu * (cos * b1 - sin * b2) + pu,
        fv * sin * a1,
        fv * cos * a1,
        fv * (sin * b1 + cos * b2) + pv,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use planpaint_domain::{MaterialSource, SourceKind};

    fn material() -> Material {
        Material {
            id: "m".into(),
            category: "c".into(),
            texture: Sha256([0; 32]),
            texture_px: [100, 50],
            tile_size_m: [1.0, 0.5],
            source: MaterialSource {
                kind: SourceKind::User,
                origin_url: None,
                license: "unknown".into(),
            },
            defaults: PatternSettings::default(),
        }
    }

    fn close(a: [f64; 6], b: [f64; 6]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn pattern_mapping() {
        // 1 pt = 1 cm at 72 dpi: one texture pixel per output pixel.
        let m = material();
        let s = PatternSettings::default();
        let a = pattern_affine(&m, &s, 0.01, 72.0, [0.0, 0.0]);
        assert!(close(a, [1.0, 0.0, 0.5, 0.0, 1.0, 0.5]), "{a:?}");
        // 200 %: tiles twice as large, half the texture step.
        let big = PatternSettings {
            scale_percent: 200.0,
            ..s
        };
        let a = pattern_affine(&m, &big, 0.01, 72.0, [0.0, 0.0]);
        assert!(close(a, [0.5, 0.0, 0.25, 0.0, 0.5, 0.25]), "{a:?}");
        // Twice the dpi: half the step per output pixel.
        let a = pattern_affine(&m, &s, 0.01, 144.0, [0.0, 0.0]);
        assert!(close(a, [0.5, 0.0, 0.25, 0.0, 0.5, 0.25]), "{a:?}");
        // An offset of 10 cm moves the pattern by 10 texture pixels.
        let off = PatternSettings {
            offset_m: [0.1, 0.0],
            ..s
        };
        let a = pattern_affine(&m, &off, 0.01, 72.0, [0.0, 0.0]);
        assert!((a[2] - (0.5 - 10.0)).abs() < 1e-9);
        // Region anchor at (30, 40) pt: that point is the texture origin.
        let reg = PatternSettings {
            anchor: Anchor::Region,
            ..s
        };
        let a = pattern_affine(&m, &reg, 0.01, 72.0, [30.0, 40.0]);
        assert!(
            close(a, [1.0, 0.0, 0.5 - 30.0, 0.0, 1.0, 0.5 - 40.0]),
            "{a:?}"
        );
        // 90 degrees counter-clockwise: moving right on the page walks
        // down the texture's v axis; moving up the page walks along u.
        let rot = PatternSettings {
            rotation_degrees: 90.0,
            ..s
        };
        let a = pattern_affine(&m, &rot, 0.01, 72.0, [0.0, 0.0]);
        assert!(a[0].abs() < 1e-9 && (a[3] - 1.0).abs() < 1e-9, "{a:?}");
        assert!((a[1] + 1.0).abs() < 1e-9 && a[4].abs() < 1e-9, "{a:?}");
        // A seed shifts by a fixed fraction of the tile; zero does not.
        let seeded = PatternSettings { seed: 7, ..s };
        let a = pattern_affine(&m, &seeded, 0.01, 72.0, [0.0, 0.0]);
        let b = pattern_affine(&m, &seeded, 0.01, 72.0, [0.0, 0.0]);
        assert_eq!(a, b);
        assert!(a[2] != 0.5 && (0.5..100.5).contains(&a[2]));
    }

    #[test]
    fn long_axis_follows_the_area() {
        use planpaint_raster::Mask;
        let mask = |w: u32, h: u32, on: &dyn Fn(u32, u32) -> bool| {
            let data = (0..w * h).map(|i| u8::from(on(i % w, i / w))).collect();
            CropMask::new(5, 7, Mask::new(w, h, data).unwrap()).unwrap()
        };
        assert_eq!(long_axis_degrees(&mask(40, 8, &|_, _| true)), 0.0);
        assert_eq!(long_axis_degrees(&mask(8, 40, &|_, _| true)), 90.0);
        // A bar from top-left to bottom-right (y down) falls to the right:
        // on the page that is a clockwise turn, a negative rotation.
        let diag = mask(60, 60, &|x, y| x.abs_diff(y) <= 3);
        assert!((long_axis_degrees(&diag) + 45.0).abs() < 0.5);
        let anti = mask(60, 60, &|x, y| (x + y).abs_diff(59) <= 3);
        assert!((long_axis_degrees(&anti) - 45.0).abs() < 0.5);
    }

    #[test]
    fn deepest_pixels_stay_inside_their_area() {
        // 9 x 5: index 1 is an L (a 5 x 5 block plus a one-row arm to the
        // right), index 2 a single pixel, index 3 absent.
        #[rustfmt::skip]
        let top = [
            1, 1, 1, 1, 1, 0, 0, 0, 2,
            1, 1, 1, 1, 1, 0, 0, 0, 0,
            1, 1, 1, 1, 1, 1, 1, 1, 1,
            1, 1, 1, 1, 1, 0, 0, 0, 0,
            1, 1, 1, 1, 1, 0, 0, 0, 0,
        ];
        let got = deepest_pixels(&top, 9, 3);
        assert_eq!(got, [Some([2, 2]), Some([8, 0]), None]);
        assert_eq!(deepest_pixels(&[], 0, 1), [None]);
    }
}
