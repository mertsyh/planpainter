//! Operation history (ADR 0003, task 3.1): plain values without I/O.
//!
//! Operations form a tree: each names its parent, and the project's head names
//! the current operation. State is derived by replaying the active ancestry
//! (root to head). Undo moves the head to its parent; redo moves it to the
//! newest child of the head, so editing after an undo starts a new branch and
//! keeps the old one.

use crate::{
    DrawingScale, MAX_BARRIER_COORD, ManualShape, Material, PatternSettings, RegionRef,
    ShapeGeometry, SourceKind, is_slug,
};
use std::fmt;

/// Most targets one operation may name.
pub const MAX_TARGETS: usize = 10_000;

/// Operation id: its 1-based position in the log, so ids are dense and a
/// parent always precedes its child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpId(pub u64);

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "op-{:06}", self.0)
    }
}

impl OpId {
    /// Parses `op-NNNNNN` (at least six digits, no sign, not zero).
    pub fn parse(s: &str) -> Option<Self> {
        let digits = s.strip_prefix("op-")?;
        if digits.len() < 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u64 = digits.parse().ok()?;
        (n > 0 && Self(n).to_string() == s).then_some(Self(n))
    }
}

/// Who asked for an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    User,
    Agent,
}

/// sRGB colour, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// `#RRGGBB`.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0[0], self.0[1], self.0[2])
    }

    /// Parses `#RRGGBB` (either case).
    pub fn from_hex(s: &str) -> Option<Self> {
        let h = s.strip_prefix('#')?;
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Self([byte(0)?, byte(2)?, byte(4)?]))
    }
}

/// What a paint does with regions enclosed by a target (furniture, symbols).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildPolicy {
    /// Paint enclosed regions too (floor continues under furniture).
    Include,
    /// Leave enclosed regions unpainted.
    Exclude,
    /// Paint only these enclosed region ids (sorted, without duplicates).
    Select(Vec<u32>),
}

/// Opacity in `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opacity(f64);

impl Opacity {
    pub const FULL: Self = Self(1.0);

    pub fn new(v: f64) -> Option<Self> {
        (v.is_finite() && (0.0..=1.0).contains(&v)).then_some(Self(v))
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

/// The registered operation types. New types are added here; a log written
/// by a newer engine with an unknown type is refused, never guessed at.
#[derive(Clone, Debug, PartialEq)]
pub enum OperationKind {
    /// Fill regions with a solid colour (task 3.2 derives the painted area).
    PaintSolid {
        targets: Vec<RegionRef>,
        /// Manual shapes painted instead of regions (ADR 0008).
        shapes: Vec<u32>,
        children: ChildPolicy,
        color: Rgb,
        opacity: Opacity,
    },
    /// The maintainer approves regions for agent paints (D-024). Only a
    /// user may record it; the engine refuses an agent approval.
    ApproveRegions { targets: Vec<RegionRef> },
    /// Sets the drawing scale of a page (task 3.4, D-023); the newest
    /// active one wins. Names no regions.
    SetScale { page: u32, scale: DrawingScale },
    /// Fills regions with a material's texture (task 3.6). `settings` are
    /// the material's defaults with this paint's overrides applied.
    PaintMaterial {
        targets: Vec<RegionRef>,
        shapes: Vec<u32>,
        children: ChildPolicy,
        material: String,
        settings: PatternSettings,
    },
    /// Defines (or redefines) a material (task 3.5, D-028); the newest
    /// active definition of an id wins. Names no regions.
    DefineMaterial(Box<Material>),
    /// Protects regions from paint (`on`), or lifts that protection (task
    /// 4.4, PROJECT_SPEC §5.6). Replayed in order; the final state applies
    /// to every paint, earlier or later. Only a user may lift protection.
    Protect {
        targets: Vec<RegionRef>,
        shapes: Vec<u32>,
        children: ChildPolicy,
        on: bool,
    },
    /// Adds a manual shape (ADR 0008).
    CreateShape(Box<ManualShape>),
    /// Replaces a shape's geometry, and its name or z order when given.
    TransformShape {
        id: u32,
        geometry: ShapeGeometry,
        name: Option<String>,
        z_order: Option<i32>,
    },
    /// Removes a shape; its paints stop showing.
    DeleteShape { id: u32 },
    /// Adds a barrier line on a page (task G4.5). Coordinates are page points.
    AddBarrier {
        page: u32,
        from: [f64; 2],
        to: [f64; 2],
    },
    /// Removes a barrier that matches the coordinates exactly.
    RemoveBarrier {
        page: u32,
        from: [f64; 2],
        to: [f64; 2],
    },
    /// Removes all barriers on a page.
    ClearBarriers { page: u32 },
}

impl OperationKind {
    /// The registered type name, as stored.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::PaintSolid { .. } => "paint_solid",
            Self::ApproveRegions { .. } => "approve_regions",
            Self::SetScale { .. } => "set_scale",
            Self::PaintMaterial { .. } => "paint_material",
            Self::DefineMaterial(_) => "define_material",
            Self::Protect { on: true, .. } => "protect",
            Self::Protect { on: false, .. } => "unprotect",
            Self::CreateShape(_) => "create_shape",
            Self::TransformShape { .. } => "transform_shape",
            Self::DeleteShape { .. } => "delete_shape",
            Self::AddBarrier { .. } => "add_barrier",
            Self::RemoveBarrier { .. } => "remove_barrier",
            Self::ClearBarriers { .. } => "clear_barriers",
        }
    }

    /// Checks invariants that the types alone do not carry.
    pub fn validate(&self) -> Result<(), HistoryError> {
        if let Self::SetScale { scale, .. } = self {
            // Re-check: the fields are public.
            let ok = match *scale {
                DrawingScale::Ratio {
                    denominator,
                    source,
                } => DrawingScale::ratio(denominator, source).is_ok(),
                DrawingScale::Calibrated { from, to, length_m } => {
                    DrawingScale::calibrated(from, to, length_m).is_ok()
                }
            };
            return if ok { Ok(()) } else { Err(HistoryError::Scale) };
        }
        if let Self::DefineMaterial(m) = self {
            return m.validate().map_err(|_| HistoryError::Material);
        }
        if let Self::AddBarrier { from, to, .. } | Self::RemoveBarrier { from, to, .. } = self {
            return validate_barrier_coords(from, to);
        }
        if let Self::ClearBarriers { .. } = self {
            return Ok(());
        }
        match self {
            Self::CreateShape(s) => return s.validate().map_err(|_| HistoryError::Shape),
            Self::TransformShape { geometry, name, .. } => {
                return match name {
                    Some(n) if crate::shape::validate_name(n).is_err() => Err(HistoryError::Shape),
                    _ => geometry.validate().map_err(|_| HistoryError::Shape),
                };
            }
            Self::DeleteShape { .. } => return Ok(()),
            _ => {}
        }
        if let Self::PaintMaterial {
            material, settings, ..
        } = self
            && (!is_slug(material) || settings.validate().is_err())
        {
            return Err(HistoryError::Material);
        }
        let targets = self.targets();
        let shapes = self.shapes();
        // Regions or shapes, never both (ADR 0008); approvals name regions.
        let named = targets.len().max(shapes.len());
        if named == 0
            || (!targets.is_empty() && !shapes.is_empty())
            || named > MAX_TARGETS
            || targets.windows(2).any(|w| w[0] >= w[1])
            || shapes.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(HistoryError::Targets);
        }
        if let Self::PaintSolid {
            children: ChildPolicy::Select(ids),
            ..
        }
        | Self::PaintMaterial {
            children: ChildPolicy::Select(ids),
            ..
        }
        | Self::Protect {
            children: ChildPolicy::Select(ids),
            ..
        } = self
            && (ids.len() > MAX_TARGETS || ids.windows(2).any(|w| w[0] >= w[1]))
        {
            return Err(HistoryError::Targets);
        }
        Ok(())
    }

    /// The regions the operation names.
    pub fn targets(&self) -> &[RegionRef] {
        match self {
            Self::PaintSolid { targets, .. }
            | Self::PaintMaterial { targets, .. }
            | Self::Protect { targets, .. }
            | Self::ApproveRegions { targets } => targets,
            _ => &[],
        }
    }

    /// The manual shapes the operation paints or protects.
    pub fn shapes(&self) -> &[u32] {
        match self {
            Self::PaintSolid { shapes, .. }
            | Self::PaintMaterial { shapes, .. }
            | Self::Protect { shapes, .. } => shapes,
            _ => &[],
        }
    }
}

/// One recorded operation.
#[derive(Clone, Debug, PartialEq)]
pub struct Operation {
    pub id: OpId,
    pub parent: Option<OpId>,
    pub actor: Actor,
    /// Engine that wrote the record, e.g. `planpaint/0.1.0`.
    pub engine: String,
    /// Wall-clock time in Unix milliseconds; excluded from replay comparisons.
    pub time_unix_ms: u64,
    pub kind: OperationKind,
}

impl Operation {
    /// Checks that the actor may record this kind of operation.
    pub fn check_actor(&self) -> Result<(), HistoryError> {
        match (&self.kind, self.actor) {
            (OperationKind::ApproveRegions { .. }, Actor::Agent) => {
                Err(HistoryError::AgentApproval)
            }
            (OperationKind::Protect { on: false, .. }, Actor::Agent) => {
                Err(HistoryError::AgentUnprotect)
            }
            // Provenance must match who recorded it; only the engine's own
            // catalog (task 3.7) records bundled materials, as the user.
            (OperationKind::DefineMaterial(m), actor) => {
                // `bundled` is reserved (D-028 amended): nothing may claim it.
                let ok = matches!(
                    (m.source.kind, actor),
                    (SourceKind::Agent, Actor::Agent) | (SourceKind::User, Actor::User)
                );
                if ok {
                    Ok(())
                } else {
                    Err(HistoryError::Provenance)
                }
            }
            _ => Ok(()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    /// Targets are empty, too many, unsorted or duplicated.
    Targets,
    /// Ids are not dense, or a parent does not precede its child.
    Structure,
    /// The head names an operation that does not exist.
    Head,
    /// An approval recorded by an agent (D-024: only a user approves).
    /// An agent lifting protection (task 4.4: only a user does).
    AgentUnprotect,
    AgentApproval,
    /// A drawing scale outside its valid range.
    Scale,
    /// An invalid material definition.
    Material,
    /// A material's source kind does not match the actor.
    Provenance,
    /// An invalid manual shape (ADR 0008).
    Shape,
    /// A shape id that is reused, missing, or shapes of one operation on
    /// several pages.
    ShapeRef,
    /// An agent moving or deleting a user's shape or a protected shape.
    AgentShape,
    /// A barrier coordinate is not finite or exceeds the limit.
    Barrier,
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Targets => "targets must be 1 to 10 000 sorted, distinct regions",
            Self::Structure => "operation ids must be dense and parents must precede children",
            Self::Head => "the history head names an unknown operation",
            Self::AgentApproval => "only a user may approve regions",
            Self::AgentUnprotect => "only a user may lift protection",
            Self::Scale => "invalid drawing scale",
            Self::Material => "invalid material definition",
            Self::Provenance => "a material's source must match who records it",
            Self::Shape => "invalid manual shape",
            Self::ShapeRef => {
                "shape ids must be new when created, exist when named, and be on one page"
            }
            Self::AgentShape => {
                "an agent may not move or delete a user's shape or a protected shape"
            }
            Self::Barrier => "barrier coordinates must be finite and within range",
        })
    }
}

impl std::error::Error for HistoryError {}

fn validate_barrier_coords(from: &[f64; 2], to: &[f64; 2]) -> Result<(), HistoryError> {
    let ok = |v: f64| v.is_finite() && v.abs() <= MAX_BARRIER_COORD;
    if ![from[0], from[1], to[0], to[1]].into_iter().all(ok) {
        return Err(HistoryError::Barrier);
    }
    Ok(())
}

/// The whole log with its head.
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    ops: Vec<Operation>,
    head: Option<OpId>,
}

impl History {
    /// Checks operations about to be appended after the head against the
    /// shapes they name (ADR 0008): a created id is new across the whole
    /// log; a changed, deleted, painted or protected shape exists at that
    /// point and named shapes share a page; an agent changes or deletes
    /// neither a user's shape nor a protected one.
    pub fn check_shapes(&self, new: &[Operation]) -> Result<(), HistoryError> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut max_id = self
            .ops
            .iter()
            .filter_map(|o| match &o.kind {
                OperationKind::CreateShape(s) => Some(s.id),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        // id -> (page, creator), and the protected ids, at the head.
        let mut live: BTreeMap<u32, (u32, Actor)> = BTreeMap::new();
        let mut protected: BTreeSet<u32> = BTreeSet::new();
        let mut apply = |op: &Operation,
                         live: &mut BTreeMap<u32, (u32, Actor)>,
                         check: bool|
         -> Result<(), HistoryError> {
            match &op.kind {
                OperationKind::CreateShape(s) => {
                    if check && s.id <= max_id {
                        return Err(HistoryError::ShapeRef);
                    }
                    max_id = max_id.max(s.id);
                    live.insert(s.id, (s.page, op.actor));
                }
                OperationKind::TransformShape { id, .. } | OperationKind::DeleteShape { id } => {
                    let Some(&(_, creator)) = live.get(id) else {
                        return if check {
                            Err(HistoryError::ShapeRef)
                        } else {
                            Ok(())
                        };
                    };
                    if check
                        && op.actor == Actor::Agent
                        && (creator == Actor::User || protected.contains(id))
                    {
                        return Err(HistoryError::AgentShape);
                    }
                    if matches!(op.kind, OperationKind::DeleteShape { .. }) {
                        live.remove(id);
                    }
                }
                kind => {
                    let shapes = kind.shapes();
                    if check && !shapes.is_empty() {
                        let mut pages = shapes.iter().map(|id| live.get(id).map(|s| s.0));
                        let first = pages.next().flatten().ok_or(HistoryError::ShapeRef)?;
                        if pages.any(|p| p != Some(first)) {
                            return Err(HistoryError::ShapeRef);
                        }
                    }
                    if let OperationKind::Protect { on, .. } = kind {
                        for id in shapes {
                            if *on {
                                protected.insert(*id);
                            } else {
                                protected.remove(id);
                            }
                        }
                    }
                }
            }
            Ok(())
        };
        for op in self.active() {
            apply(op, &mut live, false)?;
        }
        for op in new {
            apply(op, &mut live, true)?;
        }
        Ok(())
    }

    pub fn new(ops: Vec<Operation>, head: Option<OpId>) -> Result<Self, HistoryError> {
        for (i, op) in ops.iter().enumerate() {
            if op.id != OpId(i as u64 + 1) || op.parent.is_some_and(|p| p >= op.id) {
                return Err(HistoryError::Structure);
            }
            op.kind.validate()?;
            op.check_actor()?;
        }
        if head.is_some_and(|h| h.0 == 0 || h.0 > ops.len() as u64) {
            return Err(HistoryError::Head);
        }
        Ok(Self { ops, head })
    }

    pub fn operations(&self) -> &[Operation] {
        &self.ops
    }

    pub fn head(&self) -> Option<OpId> {
        self.head
    }

    pub fn get(&self, id: OpId) -> Option<&Operation> {
        self.ops.get(usize::try_from(id.0).ok()?.checked_sub(1)?)
    }

    /// The id the next appended operation gets.
    pub fn next_id(&self) -> OpId {
        OpId(self.ops.len() as u64 + 1)
    }

    /// The active operations, root first, ending at the head.
    pub fn active(&self) -> Vec<&Operation> {
        let mut out = Vec::new();
        let mut at = self.head;
        while let Some(id) = at {
            let op = self.get(id).expect("validated in new");
            out.push(op);
            at = op.parent;
        }
        out.reverse();
        out
    }

    /// The head after an undo, or `None` if there is nothing to undo.
    pub fn undo_target(&self) -> Option<Option<OpId>> {
        let head = self.head?;
        Some(self.get(head).expect("validated in new").parent)
    }

    /// The current barriers for `page`, derived by replaying the active
    /// ancestry. Each barrier is `[x0, y0, x1, y1]` in page points.
    pub fn barriers_for_page(&self, page: u32) -> Vec<[f64; 4]> {
        let mut barriers = Vec::new();
        for op in self.active() {
            match &op.kind {
                OperationKind::AddBarrier {
                    page: p,
                    from,
                    to,
                } if *p == page => {
                    barriers.push([from[0], from[1], to[0], to[1]]);
                }
                OperationKind::RemoveBarrier {
                    page: p,
                    from,
                    to,
                } if *p == page => {
                    let b = [from[0], from[1], to[0], to[1]];
                    if let Some(i) = barriers.iter().position(|x| *x == b) {
                        barriers.remove(i);
                    }
                }
                OperationKind::ClearBarriers { page: p } if *p == page => {
                    barriers.clear();
                }
                _ => {}
            }
        }
        barriers
    }

    /// The head after a redo: the newest child of the head (of the roots if
    /// the head is empty), or `None` if there is nothing to redo.
    pub fn redo_target(&self) -> Option<OpId> {
        self.ops
            .iter()
            .rev()
            .find(|op| op.parent == self.head)
            .map(|op| op.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_operations_validate() {
        let shape = |geometry| {
            OperationKind::CreateShape(Box::new(ManualShape {
                id: 1,
                page: 0,
                name: "ofis".into(),
                z_order: 0,
                geometry,
            }))
        };
        let rect = ShapeGeometry::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 5.0,
            y1: 5.0,
        };
        assert_eq!(shape(rect.clone()).validate(), Ok(()));
        let bow = ShapeGeometry::Polygon {
            points: vec![[0.0, 0.0], [5.0, 5.0], [5.0, 0.0], [0.0, 5.0]],
        };
        assert_eq!(shape(bow).validate(), Err(HistoryError::Shape));
        let paint = |targets: Vec<RegionRef>, shapes: Vec<u32>| OperationKind::PaintSolid {
            targets,
            shapes,
            children: ChildPolicy::Exclude,
            color: Rgb([1, 2, 3]),
            opacity: Opacity::FULL,
        };
        let r = RegionRef {
            analysis_revision: 1,
            region: 2,
        };
        assert_eq!(paint(vec![], vec![1, 2]).validate(), Ok(()));
        assert_eq!(
            paint(vec![r], vec![1]).validate(),
            Err(HistoryError::Targets)
        );
        assert_eq!(
            paint(vec![], vec![2, 1]).validate(),
            Err(HistoryError::Targets)
        );
        assert_eq!(paint(vec![], vec![]).validate(), Err(HistoryError::Targets));
        assert_eq!(
            OperationKind::TransformShape {
                id: 1,
                geometry: rect,
                name: Some("a	b".into()),
                z_order: None
            }
            .validate(),
            Err(HistoryError::Shape)
        );
    }

    fn paint(id: u64, parent: Option<u64>) -> Operation {
        Operation {
            id: OpId(id),
            parent: parent.map(OpId),
            actor: Actor::User,
            engine: "planpaint/test".into(),
            time_unix_ms: 0,
            kind: OperationKind::PaintSolid {
                targets: vec![RegionRef {
                    analysis_revision: 1,
                    region: 2,
                }],
                shapes: vec![],
                children: ChildPolicy::Include,
                color: Rgb([1, 2, 3]),
                opacity: Opacity::FULL,
            },
        }
    }

    #[test]
    fn op_ids_round_trip() {
        assert_eq!(OpId(7).to_string(), "op-000007");
        assert_eq!(OpId::parse("op-000007"), Some(OpId(7)));
        assert_eq!(OpId::parse("op-1234567"), Some(OpId(1_234_567)));
        for bad in [
            "op-7",
            "op-0000007",
            "op-000000",
            "op--00001",
            "x-000001",
            "op-00000a",
        ] {
            assert_eq!(OpId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn colours_and_opacity() {
        assert_eq!(Rgb::from_hex("#d8c2A3"), Some(Rgb([0xD8, 0xC2, 0xA3])));
        assert_eq!(Rgb([0xD8, 0xC2, 0xA3]).to_hex(), "#D8C2A3");
        for bad in ["D8C2A3", "#D8C2A", "#D8C2A3F", "#G8C2A3", "#ü8C2A"] {
            assert_eq!(Rgb::from_hex(bad), None, "{bad}");
        }
        assert!(Opacity::new(0.0).is_some() && Opacity::new(1.0).is_some());
        assert!(Opacity::new(1.01).is_none() && Opacity::new(f64::NAN).is_none());
    }

    #[test]
    fn undo_redo_and_branches() {
        // 1 <- 2 <- 3, then undo twice and edit: 4 is a new child of 1.
        let h = History::new(
            vec![paint(1, None), paint(2, Some(1)), paint(3, Some(2))],
            Some(OpId(3)),
        )
        .unwrap();
        assert_eq!(h.active().len(), 3);
        assert_eq!(h.undo_target(), Some(Some(OpId(2))));
        assert_eq!(h.redo_target(), None);

        let h = History::new(h.operations().to_vec(), Some(OpId(1))).unwrap();
        assert_eq!(h.redo_target(), Some(OpId(2)));
        let mut ops = h.operations().to_vec();
        ops.push(paint(4, Some(1)));
        let h = History::new(ops, Some(OpId(4))).unwrap();
        let active: Vec<u64> = h.active().iter().map(|o| o.id.0).collect();
        assert_eq!(active, [1, 4]);
        // Back at 1, redo follows the newest branch.
        let h = History::new(h.operations().to_vec(), Some(OpId(1))).unwrap();
        assert_eq!(h.redo_target(), Some(OpId(4)));
        // Everything undone: redo picks the newest root; undo has nothing.
        let h = History::new(h.operations().to_vec(), None).unwrap();
        assert_eq!(h.undo_target(), None);
        assert_eq!(h.redo_target(), Some(OpId(1)));
    }

    #[test]
    fn structure_is_validated() {
        assert_eq!(
            History::new(vec![paint(2, None)], None),
            Err(HistoryError::Structure)
        );
        assert_eq!(
            History::new(vec![paint(1, Some(1))], None),
            Err(HistoryError::Structure)
        );
        assert_eq!(
            History::new(vec![paint(1, None)], Some(OpId(2))),
            Err(HistoryError::Head)
        );
        let mut op = paint(1, None);
        let OperationKind::PaintSolid { targets, .. } = &mut op.kind else {
            unreachable!()
        };
        targets.push(targets[0]);
        assert_eq!(History::new(vec![op], None), Err(HistoryError::Targets));
    }
}
