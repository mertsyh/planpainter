//! Barrier management through the history log (task G4.5).
//!
//! Barriers are recorded as operations (`add_barrier`, `remove_barrier`,
//! `clear_barriers`) and derived from the active ancestry by replay.

use crate::paint::{current_revision, history_err};
use crate::{ErrorKind, OpReport, Result, err};
use planpaint_domain::{Actor, OperationKind};
use std::path::Path;

fn report(op: String, project_revision: u64) -> OpReport {
    OpReport {
        op,
        project_revision,
        analysis_revision: 0,
        pixels: 0,
        area_pt2: 0.0,
    }
}

/// The current barriers for `page` (0-based), derived from the history.
/// Each barrier is `[x0, y0, x1, y1]` in page points.
pub fn page_barriers(dir: &Path, page: usize) -> Result<Vec<[f64; 4]>> {
    let page = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "bad page"))?;
    let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
    Ok(history.barriers_for_page(page))
}

/// Adds a barrier line on `page` (0-based). Returns the operation id and the
/// new project revision.
pub fn add_barrier(
    dir: &Path,
    actor: Actor,
    page: usize,
    from: [f64; 2],
    to: [f64; 2],
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    let revision = current_revision(dir, expected_revision)?;
    let page = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "bad page"))?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::AddBarrier { page, from, to },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(report(op.to_string(), project_revision))
}

/// Removes the barrier that matches the coordinates exactly on `page`
/// (0-based).
pub fn remove_barrier(
    dir: &Path,
    actor: Actor,
    page: usize,
    from: [f64; 2],
    to: [f64; 2],
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    let revision = current_revision(dir, expected_revision)?;
    let page = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "bad page"))?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::RemoveBarrier { page, from, to },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(report(op.to_string(), project_revision))
}

/// Removes all barriers on `page` (0-based).
pub fn clear_barriers(
    dir: &Path,
    actor: Actor,
    page: usize,
    expected_revision: Option<u64>,
) -> Result<OpReport> {
    let revision = current_revision(dir, expected_revision)?;
    let page = u32::try_from(page).map_err(|_| err(ErrorKind::Input, "bad page"))?;
    let (op, project_revision) = planpaint_store_fs::append(
        dir,
        actor,
        OperationKind::ClearBarriers { page },
        Some(revision),
    )
    .map_err(history_err)?;
    Ok(report(op.to_string(), project_revision))
}
