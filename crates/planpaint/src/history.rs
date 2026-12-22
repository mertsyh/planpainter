//! The operation log as a report (task 3.11), for `planpaint history` and
//! later the MCP server.

use crate::Result;
use crate::paint::history_err;
use planpaint_domain::{Actor, OperationKind};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::Path;

/// One recorded operation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub op: String,
    pub parent: Option<String>,
    /// `user` or `agent`.
    pub actor: &'static str,
    /// The registered type name, e.g. `paint_solid`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub time_unix_ms: u64,
    /// On the path from the root to the head (undone operations are not).
    pub active: bool,
    /// The analysis revision of the targets, for operations naming regions.
    pub analysis_revision: Option<u64>,
    pub regions: Vec<u32>,
    /// Manual shapes the operation paints, protects, creates or changes
    /// (ADR 0008).
    pub shapes: Vec<u32>,
    /// A one-line description, e.g. `colour #D8C2A3 at 100 %`.
    pub summary: String,
}

/// The result of [`history`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryReport {
    pub revision: u64,
    pub head: Option<String>,
    /// The operation `undo` would make the head, if any is active.
    pub can_undo: bool,
    /// The operation `redo` would restore.
    pub redo: Option<String>,
    /// Every recorded operation, oldest first, undone ones included.
    pub operations: Vec<HistoryEntry>,
}

fn summary(kind: &OperationKind) -> String {
    let percent = |v: f64| format!("{} %", (v * 100.0).round());
    match kind {
        OperationKind::PaintSolid { color, opacity, .. } => {
            format!("colour {} at {}", color.to_hex(), percent(opacity.get()))
        }
        OperationKind::PaintMaterial {
            material, settings, ..
        } => format!(
            "material {material:?} at {}, {} deg, scale {} %",
            percent(settings.opacity.get()),
            settings.rotation_degrees,
            settings.scale_percent
        ),
        OperationKind::ApproveRegions { .. } => "approved for agent paints".into(),
        OperationKind::SetScale { page, scale } => format!(
            "page {} at 1:{} ({})",
            page + 1,
            scale.denominator(),
            scale.source_name()
        ),
        OperationKind::DefineMaterial(m) => format!("material {:?} ({})", m.id, m.category),
        OperationKind::Protect { on: true, .. } => "protected from paint".into(),
        OperationKind::Protect { on: false, .. } => "protection lifted".into(),
        OperationKind::CreateShape(s) => format!(
            "shape {} on page {} ({:.0} pt2)",
            s.id,
            s.page + 1,
            s.geometry.area()
        ),
        OperationKind::TransformShape { id, .. } => format!("shape {id} changed"),
        OperationKind::DeleteShape { id } => format!("shape {id} deleted"),
        OperationKind::AddBarrier { page, from, to } => {
            let len = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
            format!("barrier on page {} ({:.0} pt)", page + 1, len)
        }
        OperationKind::RemoveBarrier { page, .. } => {
            format!("barrier removed on page {}", page + 1)
        }
        OperationKind::ClearBarriers { page } => {
            format!("barriers cleared on page {}", page + 1)
        }
    }
}

/// The project's operation log.
pub fn history(dir: &Path) -> Result<HistoryReport> {
    let (h, revision) = planpaint_store_fs::load_history_at(dir).map_err(history_err)?;
    let active: BTreeSet<_> = h.active().iter().map(|op| op.id).collect();
    let operations = h
        .operations()
        .iter()
        .map(|op| {
            let targets = op.kind.targets();
            HistoryEntry {
                op: op.id.to_string(),
                parent: op.parent.map(|p| p.to_string()),
                actor: match op.actor {
                    Actor::User => "user",
                    Actor::Agent => "agent",
                },
                kind: op.kind.type_name(),
                time_unix_ms: op.time_unix_ms,
                active: active.contains(&op.id),
                analysis_revision: targets.first().map(|t| t.analysis_revision),
                regions: targets.iter().map(|t| t.region).collect(),
                shapes: match &op.kind {
                    OperationKind::CreateShape(s) => vec![s.id],
                    OperationKind::TransformShape { id, .. }
                    | OperationKind::DeleteShape { id } => vec![*id],
                    k => k.shapes().to_vec(),
                },
                summary: summary(&op.kind),
            }
        })
        .collect();
    Ok(HistoryReport {
        revision,
        head: h.head().map(|id| id.to_string()),
        can_undo: h.undo_target().is_some(),
        redo: h.redo_target().map(|id| id.to_string()),
        operations,
    })
}
