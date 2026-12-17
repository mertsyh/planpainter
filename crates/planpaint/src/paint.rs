//! Painting, approvals and history (tasks 3.1 and 3.2, ADR 0003, D-024).
//!
//! Approval policy (D-024, settled with the maintainer on 2026-12-17):
//! - A user may paint any region; the paint itself is the approval.
//! - An agent may paint a region the assessment calls a `candidate`, unless
//!   a barrier the agent placed touches it. Every other region (fragment,
//!   merged, on the page border) needs an approval first: an
//!   `approve_regions` operation or a user paint of that region in the
//!   active history.
//! - Only a user may record an approval.

use crate::{
    Engine, Error, ErrorKind, RegionState, Result, assess, err, load_stored, store_err,
    stored_grid, vision_err,
};
use planpaint_domain::{
    Actor, BarrierSource, ChildPolicy, History, Opacity, OperationKind, RegionRef, Rgb,
};
use planpaint_raster::CropMask;
use planpaint_store_fs::StoredAnalysis;
use planpaint_vision::confidence;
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
    pub color: Rgb,
    pub opacity: Opacity,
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

/// Regions approved in the active history: approvals and user paints.
fn approved(history: &History) -> BTreeSet<RegionRef> {
    history
        .active()
        .into_iter()
        .filter(|op| match op.kind {
            OperationKind::ApproveRegions { .. } => true,
            OperationKind::PaintSolid { .. } => op.actor == Actor::User,
            OperationKind::SetScale { .. } | OperationKind::DefineMaterial(_) => false,
        })
        .flat_map(|op| op.kind.targets().iter().copied())
        .collect()
}

/// Whether a barrier the agent placed touches the region's box (grown by
/// one pixel): such a region was closed by an unapproved proposal.
fn near_agent_barrier(stored: &StoredAnalysis, region: u32) -> bool {
    let grid = stored_grid(stored);
    let Some(r) = stored.regions.get(region) else {
        return false;
    };
    let [x0, y0, x1, y1] = r.bbox;
    stored
        .barriers
        .iter()
        .filter(|b| b.source() == BarrierSource::Agent)
        .flat_map(|b| planpaint_vision::barrier_cells(&grid, b))
        .any(|(x, y)| x + 1 >= x0 && x <= x1 && y + 1 >= y0 && y <= y1)
}

pub(crate) fn history_err(e: planpaint_store_fs::Error) -> Error {
    match e {
        planpaint_store_fs::Error::Conflict { .. } | planpaint_store_fs::Error::Locked(_) => {
            err(ErrorKind::Conflict, e)
        }
        planpaint_store_fs::Error::NothingToUndo | planpaint_store_fs::Error::NothingToRedo => {
            err(ErrorKind::Input, e)
        }
        other => store_err(other),
    }
}

/// Checks the expected revision before any work, and returns the revision
/// the write must still find (so a check made outside the lock stays valid).
fn current_revision(dir: &Path, expected: Option<u64>) -> Result<u64> {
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

impl Engine {
    /// Records a solid colour paint after checking its targets and the
    /// approval policy. The project must still be at `expected_revision`
    /// when given; either way it must not change while the paint is checked.
    pub fn paint_solid(
        &self,
        dir: &Path,
        actor: Actor,
        paint: SolidPaint,
        expected_revision: Option<u64>,
    ) -> Result<OpReport> {
        let revision = current_revision(dir, expected_revision)?;
        let stored = load_stored(dir, paint.analysis_revision)?;
        let ids = sorted(&paint.regions);
        let mask = planpaint_vision::paint::paint_mask(
            &stored.labels,
            &stored.regions,
            &ids,
            &paint.children,
        )
        .map_err(vision_err)?;
        if actor == Actor::Agent {
            let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
            let ok = approved(&history);
            let grid = stored_grid(&stored);
            let words = self.stored_words(dir, &stored)?;
            let a = assess(&stored.labels, &stored.regions, &grid, &words)?;
            let state: BTreeMap<u32, confidence::RegionState> =
                a.regions.iter().map(|f| (f.region, f.state)).collect();
            let refused: Vec<String> = ids
                .iter()
                .filter(|&&id| {
                    let r = RegionRef {
                        analysis_revision: stored.revision,
                        region: id,
                    };
                    let candidate = state.get(&id) == Some(&confidence::RegionState::Candidate)
                        && !near_agent_barrier(&stored, id);
                    !candidate && !ok.contains(&r)
                })
                .map(|&id| {
                    let why = match state.get(&id) {
                        Some(confidence::RegionState::Candidate) => "closed by an agent barrier",
                        Some(confidence::RegionState::Fragment) => RegionState::Fragment.name(),
                        Some(confidence::RegionState::Merged) => RegionState::Merged.name(),
                        None => "on the page border",
                    };
                    format!("{id} ({why})")
                })
                .collect();
            if !refused.is_empty() {
                return Err(err(
                    ErrorKind::Approval,
                    format!(
                        "regions {} of analysis {} need the user's approval before an agent paints them",
                        refused.join(", "),
                        stored.revision
                    ),
                ));
            }
        }
        let targets = ids
            .iter()
            .map(|&region| RegionRef {
                analysis_revision: stored.revision,
                region,
            })
            .collect();
        let kind = OperationKind::PaintSolid {
            targets,
            children: paint.children,
            color: paint.color,
            opacity: paint.opacity,
        };
        let (op, project_revision) =
            planpaint_store_fs::append(dir, actor, kind, Some(revision)).map_err(history_err)?;
        let pixels = mask.area();
        Ok(OpReport {
            op: op.to_string(),
            project_revision,
            analysis_revision: stored.revision,
            pixels,
            area_pt2: pt2(pixels, stored.dpi),
        })
    }
}

/// Records the user's approval of regions for agent paints (D-024). There
/// is no agent variant: user interfaces call this only on a person's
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
    let (head, rev) = planpaint_store_fs::undo(dir, expected_revision).map_err(history_err)?;
    Ok((head.map(|h| h.to_string()), rev))
}

/// Redoes the newest undone operation. Returns the new head and revision.
pub fn redo(dir: &Path, expected_revision: Option<u64>) -> Result<(String, u64)> {
    let (head, rev) = planpaint_store_fs::redo(dir, expected_revision).map_err(history_err)?;
    Ok((head.to_string(), rev))
}

/// Replays the active history: every active paint, oldest first, with its
/// effective area. Later paints cover earlier ones where they overlap.
/// Holds every mask at once; [`Engine::painted`] streams instead.
pub fn effective_paints(dir: &Path) -> Result<Vec<EffectivePaint>> {
    let mut out = Vec::new();
    replay(dir, None, |p| {
        out.push(p);
        Ok(())
    })?;
    Ok(out)
}

/// Calls `f` for each active paint (on `page`, if given), oldest first.
/// Analyses on other pages are never loaded, and one analysis is kept at a
/// time, so memory stays at one label map plus one mask (Codex 3A review).
fn replay(
    dir: &Path,
    page: Option<usize>,
    mut f: impl FnMut(EffectivePaint) -> Result<()>,
) -> Result<()> {
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    let pages: BTreeMap<u64, usize> = planpaint_store_fs::list_analyses(dir)
        .map_err(store_err)?
        .into_iter()
        .map(|s| (s.revision, s.page))
        .collect();
    let mut cached: Option<StoredAnalysis> = None;
    for op in history.active() {
        let OperationKind::PaintSolid {
            targets,
            children,
            color,
            opacity,
        } = &op.kind
        else {
            continue;
        };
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
            cached = Some(load_stored(dir, Some(rev))?);
        }
        let stored = cached.as_ref().expect("just loaded");
        let ids: Vec<u32> = targets.iter().map(|t| t.region).collect();
        let mask =
            planpaint_vision::paint::paint_mask(&stored.labels, &stored.regions, &ids, children)
                .map_err(|e| err(ErrorKind::Project, format!("{}: {e}", op.id)))?;
        f(EffectivePaint {
            op: op.id.to_string(),
            actor: op.actor,
            analysis_revision: rev,
            page: stored.page,
            dpi: stored.dpi,
            color: *color,
            opacity: *opacity,
            mask,
        })?;
    }
    Ok(())
}

impl Engine {
    /// The page with its active paints composed over it (ADR 0002 reference
    /// composition: 8-bit sRGB Multiply, later paints replace earlier ones,
    /// ink stays dark). Rendered at `dpi`, or at the resolution of the
    /// page's newest painted analysis (150 if none). Writes nothing.
    pub fn painted(
        &self,
        dir: &Path,
        page: usize,
        dpi: Option<u32>,
        budget_bytes: u64,
    ) -> Result<crate::Preview> {
        let dpi = match dpi {
            Some(d) => f64::from(d),
            None => {
                let mut last = None;
                let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
                let dpis: BTreeMap<u64, (usize, f64)> = planpaint_store_fs::list_analyses(dir)
                    .map_err(store_err)?
                    .into_iter()
                    .map(|s| (s.revision, (s.page, s.dpi)))
                    .collect();
                for op in history.active() {
                    if let OperationKind::PaintSolid { targets, .. } = &op.kind
                        && let Some(&(p, d)) = dpis.get(&targets[0].analysis_revision)
                        && p == page
                    {
                        last = Some(d);
                    }
                }
                last.unwrap_or(150.0)
            }
        };
        let profile = crate::RenderProfile::new(dpi, crate::Layout::Whole)
            .map_err(|e| err(ErrorKind::Input, e))?;
        let base = self.render(dir, page, profile, budget_bytes)?;
        let (w, h) = (base.width(), base.height());
        // The index grid costs four bytes per pixel: hold it to the budget.
        let grid_bytes = u64::from(w) * u64::from(h) * 4;
        if grid_bytes > budget_bytes {
            return Err(err(
                ErrorKind::Input,
                format!("composing needs {grid_bytes} bytes, more than the budget"),
            ));
        }
        let mut top = vec![0u32; w as usize * h as usize];
        let mut colors = Vec::new();
        replay(dir, Some(page), |p| {
            colors.push((p.color.0, p.opacity.get()));
            let index = u32::try_from(colors.len())
                .map_err(|_| err(ErrorKind::Project, "too many paints"))?;
            planpaint_raster::compose::mark_fill(&mut top, w, h, &p.mask, p.dpi / dpi, index);
            Ok(())
        })?;
        let image = planpaint_raster::compose::compose_top(&base, &top, &colors)
            .map_err(|e| err(ErrorKind::Engine, e))?;
        Ok(crate::Preview {
            revision: planpaint_store_fs::read_manifest(dir)
                .map_err(store_err)?
                .revision,
            image,
            dpi,
        })
    }
}
