//! Task 3.1: the operation log, undo/redo, the single-writer lock and
//! expected-revision checks.

use planpaint_domain::{Actor, ChildPolicy, OpId, Opacity, OperationKind, RegionRef, Rgb};
use planpaint_store_fs::{
    Error, HISTORY, LOCK, MANIFEST, ProjectLock, append, append_many, create, load_history,
    read_manifest, redo, redo_as, undo, undo_as,
};
use std::fs;
use std::path::PathBuf;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("planpaint-history-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

const PDF: &[u8] = b"%PDF-1.7\n% not parsed\n%%EOF\n";

fn paint(region: u32, color: [u8; 3]) -> OperationKind {
    OperationKind::PaintSolid {
        shapes: vec![],
        targets: vec![RegionRef {
            analysis_revision: 1,
            region,
        }],
        children: ChildPolicy::Include,
        color: Rgb(color),
        opacity: Opacity::FULL,
    }
}

fn active(dir: &std::path::Path) -> Vec<u64> {
    load_history(dir)
        .unwrap()
        .active()
        .iter()
        .map(|o| o.id.0)
        .collect()
}

#[test]
fn append_undo_redo_and_branch() {
    let dir = scratch("flow");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    assert_eq!(load_history(&dir).unwrap().head(), None);

    assert_eq!(
        append(&dir, Actor::User, paint(2, [1, 2, 3]), Some(0)).unwrap(),
        (OpId(1), 1)
    );
    let kind = OperationKind::PaintSolid {
        shapes: vec![],
        targets: vec![
            RegionRef {
                analysis_revision: 1,
                region: 3,
            },
            RegionRef {
                analysis_revision: 2,
                region: 1,
            },
        ],
        children: ChildPolicy::Select(vec![4, 9]),
        color: Rgb([0xD8, 0xC2, 0xA3]),
        opacity: Opacity::new(0.35).unwrap(),
    };
    assert_eq!(
        append(&dir, Actor::Agent, kind.clone(), None).unwrap(),
        (OpId(2), 2)
    );
    let h = load_history(&dir).unwrap();
    assert_eq!(h.get(OpId(2)).unwrap().kind, kind, "round trip");
    assert_eq!(h.get(OpId(2)).unwrap().actor, Actor::Agent);
    assert_eq!(read_manifest(&dir).unwrap().revision, 2);
    assert_eq!(active(&dir), [1, 2]);

    assert_eq!(undo(&dir, Some(2)).unwrap(), (Some(OpId(1)), 3));
    assert_eq!(active(&dir), [1]);
    assert_eq!(redo(&dir, None).unwrap(), (OpId(2), 4));
    assert_eq!(undo(&dir, None).unwrap().0, Some(OpId(1)));
    // Editing after undo starts a branch; the old record stays.
    assert_eq!(
        append(&dir, Actor::User, paint(5, [9, 9, 9]), None)
            .unwrap()
            .0,
        OpId(3)
    );
    assert_eq!(active(&dir), [1, 3]);
    assert_eq!(load_history(&dir).unwrap().operations().len(), 3);
    assert_eq!(undo(&dir, None).unwrap().0, Some(OpId(1)));
    assert_eq!(redo(&dir, None).unwrap().0, OpId(3), "newest branch");
    assert!(matches!(redo(&dir, None), Err(Error::NothingToRedo)));
    undo(&dir, None).unwrap();
    undo(&dir, None).unwrap();
    assert!(matches!(undo(&dir, None), Err(Error::NothingToUndo)));
    assert_eq!(active(&dir), Vec::<u64>::new());

    // The log is human-readable JSON lines.
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert_eq!(text.lines().count(), 3);
    assert!(text.contains(r##""color":"#D8C2A3""##), "{text}");
    assert!(text.contains(r#""children":{"select":[4,9]}"#), "{text}");
    assert!(!dir.join(LOCK).exists(), "the lock is released");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn lock_and_expected_revision() {
    let dir = scratch("lock");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    {
        let _held = ProjectLock::acquire(&dir).unwrap();
        assert!(matches!(
            append(&dir, Actor::User, paint(2, [0, 0, 0]), None),
            Err(Error::Locked(_))
        ));
        assert!(matches!(undo(&dir, None), Err(Error::Locked(_))));
    }
    append(&dir, Actor::User, paint(2, [0, 0, 0]), None).unwrap();
    assert!(matches!(
        append(&dir, Actor::User, paint(3, [0, 0, 0]), Some(0)),
        Err(Error::Conflict {
            expected: 0,
            actual: 1
        })
    ));
    assert!(matches!(redo(&dir, Some(7)), Err(Error::Conflict { .. })));
    assert_eq!(
        load_history(&dir).unwrap().operations().len(),
        1,
        "nothing written"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn torn_tail_is_ignored_and_cut() {
    let dir = scratch("torn");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    append(&dir, Actor::User, paint(2, [0, 0, 0]), None).unwrap();
    // A crash mid-append leaves an unterminated line.
    let mut bytes = fs::read(dir.join(HISTORY)).unwrap();
    bytes.extend_from_slice(br#"{"v":1,"id":"op-0000"#);
    fs::write(dir.join(HISTORY), &bytes).unwrap();
    assert_eq!(active(&dir), [1]);
    assert_eq!(
        append(&dir, Actor::User, paint(3, [0, 0, 0]), None)
            .unwrap()
            .0,
        OpId(2)
    );
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.ends_with('\n'));
    assert_eq!(active(&dir), [1, 2]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn malformed_logs_are_refused() {
    let dir = scratch("bad");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    append(&dir, Actor::User, paint(2, [0, 0, 0]), None).unwrap();
    let good = fs::read_to_string(dir.join(HISTORY)).unwrap();
    let cases = [
        good.replace("paint_solid", "paint_hologram"),
        good.replace(r#""actor":"user""#, r#""actor":"robot""#),
        good.replace(r##""color":"#000000""##, r##""color":"black""##),
        good.replace(r#""opacity":1.0"#, r#""opacity":2.0"#),
        good.replace(r#""v":1"#, r#""v":2"#),
        good.replace("op-000001", "op-000002"),
        good.replace(r#""targets":["#, r#""extra":1,"targets":["#),
        format!("{good}{good}"),
    ];
    for (i, text) in cases.iter().enumerate() {
        assert_ne!(text, &good, "case {i} must change the line");
        fs::write(dir.join(HISTORY), text).unwrap();
        assert!(
            matches!(load_history(&dir), Err(Error::InvalidHistory(_))),
            "case {i}: {text}"
        );
        assert!(
            append(&dir, Actor::User, paint(3, [0, 0, 0]), None).is_err(),
            "case {i}"
        );
    }
    // A head beyond the log.
    fs::write(dir.join(HISTORY), &good).unwrap();
    let manifest = fs::read_to_string(dir.join(MANIFEST)).unwrap();
    fs::write(
        dir.join(MANIFEST),
        manifest.replace(
            r#""history_head": "op-000001""#,
            r#""history_head": "op-000009""#,
        ),
    )
    .unwrap();
    assert!(matches!(load_history(&dir), Err(Error::InvalidHistory(_))));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn invalid_operations_are_not_written() {
    let dir = scratch("invalid");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let empty = OperationKind::PaintSolid {
        shapes: vec![],
        targets: vec![],
        children: ChildPolicy::Include,
        color: Rgb([0, 0, 0]),
        opacity: Opacity::FULL,
    };
    assert!(matches!(
        append(&dir, Actor::User, empty, None),
        Err(Error::InvalidHistory(_))
    ));
    assert_eq!(fs::read(dir.join(HISTORY)).unwrap(), b"");
    assert_eq!(read_manifest(&dir).unwrap().revision, 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn approvals_round_trip() {
    let dir = scratch("approve");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let kind = OperationKind::ApproveRegions {
        targets: vec![RegionRef {
            analysis_revision: 3,
            region: 7,
        }],
    };
    append(&dir, Actor::User, kind.clone(), None).unwrap();
    assert_eq!(load_history(&dir).unwrap().get(OpId(1)).unwrap().kind, kind);
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(text.contains(r#""type":"approve_regions""#), "{text}");
    assert!(text.contains(r#""parameters":{}"#), "{text}");
    fs::write(
        dir.join(HISTORY),
        text.replace(r#""parameters":{}"#, r#""parameters":{"x":1}"#),
    )
    .unwrap();
    assert!(matches!(load_history(&dir), Err(Error::InvalidHistory(_))));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn agent_approvals_are_refused() {
    let dir = scratch("agentapprove");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let kind = OperationKind::ApproveRegions {
        targets: vec![RegionRef {
            analysis_revision: 1,
            region: 2,
        }],
    };
    assert!(matches!(
        append(&dir, Actor::Agent, kind.clone(), None),
        Err(Error::InvalidHistory(_))
    ));
    assert_eq!(fs::read(dir.join(HISTORY)).unwrap(), b"");
    // A hand-written agent approval makes the log invalid.
    append(&dir, Actor::User, kind, None).unwrap();
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    fs::write(
        dir.join(HISTORY),
        text.replace(r#""actor":"user""#, r#""actor":"agent""#),
    )
    .unwrap();
    assert!(matches!(load_history(&dir), Err(Error::InvalidHistory(_))));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_append_never_crosses_the_size_limit() {
    let dir = scratch("limit");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    append(&dir, Actor::User, paint(2, [0, 0, 0]), None).unwrap();
    let first = fs::read_to_string(dir.join(HISTORY)).unwrap();
    // Fill the log with valid records until the next one would not fit.
    let max = planpaint_store_fs::MAX_HISTORY_BYTES as usize;
    let mut text = String::with_capacity(max);
    let mut n = 1u64;
    loop {
        let parent = if n == 1 {
            "null".to_owned()
        } else {
            format!("\"op-{:06}\"", n - 1)
        };
        let line = first
            .replace("\"op-000001\"", &format!("\"op-{n:06}\""))
            .replace("\"parent\":null", &format!("\"parent\":{parent}"));
        if text.len() + line.len() > max {
            break;
        }
        text.push_str(&line);
        n += 1;
    }
    fs::write(dir.join(HISTORY), &text).unwrap();
    let before = fs::read(dir.join(MANIFEST)).unwrap();
    assert!(matches!(
        append(&dir, Actor::User, paint(2, [0, 0, 0]), None),
        Err(Error::InvalidHistory(_))
    ));
    assert_eq!(
        fs::read_to_string(dir.join(HISTORY)).unwrap(),
        text,
        "log untouched"
    );
    assert_eq!(
        fs::read(dir.join(MANIFEST)).unwrap(),
        before,
        "manifest untouched"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn scales_round_trip_and_bad_ones_are_refused() {
    use planpaint_domain::{DrawingScale, Point, RatioSource};
    let dir = scratch("scale");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let ratio = OperationKind::SetScale {
        page: 0,
        scale: DrawingScale::ratio(50.0, RatioSource::Declared).unwrap(),
    };
    let cal = OperationKind::SetScale {
        page: 2,
        scale: DrawingScale::calibrated(Point::new(1.0, 2.0), Point::new(101.0, 2.0), 1.75)
            .unwrap(),
    };
    append(&dir, Actor::User, ratio.clone(), None).unwrap();
    append(&dir, Actor::Agent, cal.clone(), None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.get(OpId(1)).unwrap().kind, ratio);
    assert_eq!(h.get(OpId(2)).unwrap().kind, cal);
    let good = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(
        good.contains(r#""parameters":{"denominator":50.0,"page":0,"source":"declared"}"#),
        "{good}"
    );
    for bad in [
        good.replace(r#""denominator":50.0"#, r#""denominator":0.0"#),
        good.replace(r#""source":"declared""#, r#""source":"guessed""#),
        good.replace(
            r#""denominator":50.0"#,
            r#""denominator":50.0,"length_m":1.0"#,
        ),
        good.replace(r#""length_m":1.75"#, r#""length_m":-1.0"#),
        good.replace(
            r#""targets":[],"parameters":{"denominator"#,
            r#""targets":[{"analysis_revision":1,"region":2}],"parameters":{"denominator"#,
        ),
    ] {
        assert_ne!(bad, good);
        fs::write(dir.join(HISTORY), &bad).unwrap();
        assert!(
            matches!(load_history(&dir), Err(Error::InvalidHistory(_))),
            "{bad}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn materials_round_trip_and_provenance_is_checked() {
    use planpaint_domain::{
        Anchor, BlendMode, Material, MaterialSource, PatternSettings, Sha256, SourceKind,
    };
    let dir = scratch("material");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let material = |kind| Material {
        id: "light-oak".into(),
        category: "wood".into(),
        texture: Sha256([0xAB; 32]),
        texture_px: [512, 128],
        tile_size_m: [1.2, 0.2],
        source: MaterialSource {
            kind,
            origin_url: Some("https://example.com/oak.png".into()),
            license: "unknown".into(),
        },
        defaults: PatternSettings {
            scale_percent: 150.0,
            rotation_degrees: -30.0,
            offset_m: [0.1, 0.0],
            anchor: Anchor::Point([10.0, 20.0]),
            opacity: Opacity::new(0.9).unwrap(),
            blend: BlendMode::Normal,
            tint: Some(Rgb([0xD8, 0xC2, 0xA3])),
            seed: 42,
            tone: Some(Rgb([150, 133, 108])),
            grain: true,
        },
    };
    let agent = OperationKind::DefineMaterial(Box::new(material(SourceKind::Agent)));
    // Provenance must match the actor.
    for (actor, kind) in [
        (Actor::User, SourceKind::Agent),
        (Actor::Agent, SourceKind::User),
        (Actor::Agent, SourceKind::Bundled),
        // Reserved: nobody may claim engine-supplied provenance.
        (Actor::User, SourceKind::Bundled),
    ] {
        let k = OperationKind::DefineMaterial(Box::new(material(kind)));
        assert!(append(&dir, actor, k, None).is_err(), "{actor:?} {kind:?}");
    }
    append(&dir, Actor::Agent, agent.clone(), None).unwrap();
    assert_eq!(
        load_history(&dir).unwrap().get(OpId(1)).unwrap().kind,
        agent
    );
    let good = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(good.contains(r#""anchor":{"point":[10.0,20.0]}"#), "{good}");
    assert!(good.contains(r##""tint":"#D8C2A3""##), "{good}");
    for bad in [
        good.replace(r#""actor":"agent""#, r#""actor":"user""#),
        good.replace(r#""blend_mode":"normal""#, r#""blend_mode":"screen""#),
        good.replace(
            r#""material_id":"light-oak""#,
            r#""material_id":"Light Oak""#,
        ),
        good.replace(r#""scale_percent":150.0"#, r#""scale_percent":0.0"#),
        good.replace(&"ab".repeat(32), &"zz".repeat(32)),
        good.replace(r#""seed":42"#, r#""seed":42,"extra":1"#),
    ] {
        assert_ne!(bad, good);
        fs::write(dir.join(HISTORY), &bad).unwrap();
        assert!(
            matches!(load_history(&dir), Err(Error::InvalidHistory(_))),
            "{bad}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn batches_are_all_or_nothing() {
    let dir = scratch("batch");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    append(&dir, Actor::User, paint(1, [1, 1, 1]), None).unwrap();
    let batch = vec![
        paint(2, [2, 2, 2]),
        paint(3, [3, 3, 3]),
        paint(4, [4, 4, 4]),
    ];
    // One revision for the whole chain.
    assert_eq!(
        append_many(&dir, Actor::Agent, batch.clone(), Some(1)).unwrap(),
        (vec![OpId(2), OpId(3), OpId(4)], 2)
    );
    let h = load_history(&dir).unwrap();
    assert_eq!(h.get(OpId(3)).unwrap().parent, Some(OpId(2)));
    assert_eq!(h.get(OpId(4)).unwrap().parent, Some(OpId(3)));
    assert_eq!(active(&dir), [1, 2, 3, 4]);

    // Nothing is written when any item is refused, the revision is stale,
    // or the batch is empty.
    let len = fs::metadata(dir.join(HISTORY)).unwrap().len();
    let approval = OperationKind::ApproveRegions {
        targets: vec![RegionRef {
            analysis_revision: 1,
            region: 2,
        }],
    };
    assert!(
        append_many(
            &dir,
            Actor::Agent,
            vec![paint(5, [5, 5, 5]), approval],
            None
        )
        .is_err()
    );
    assert!(matches!(
        append_many(&dir, Actor::Agent, batch, Some(1)),
        Err(Error::Conflict { .. })
    ));
    assert!(append_many(&dir, Actor::Agent, Vec::new(), None).is_err());
    assert_eq!(fs::metadata(dir.join(HISTORY)).unwrap().len(), len);
    assert_eq!(read_manifest(&dir).unwrap().revision, 2);

    // Each item stays its own operation for undo.
    assert_eq!(undo(&dir, None).unwrap().0, Some(OpId(3)));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn protection_round_trips_and_agents_cannot_lift_it() {
    let dir = scratch("protect");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let protect = |on| OperationKind::Protect {
        shapes: vec![],
        targets: vec![RegionRef {
            analysis_revision: 1,
            region: 3,
        }],
        children: ChildPolicy::Select(vec![4]),
        on,
    };
    append(&dir, Actor::Agent, protect(true), None).unwrap();
    assert!(append(&dir, Actor::Agent, protect(false), None).is_err());
    append(&dir, Actor::User, protect(false), None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.get(OpId(1)).unwrap().kind, protect(true));
    assert_eq!(h.get(OpId(2)).unwrap().kind, protect(false));
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(text.contains(r#""type":"protect""#), "{text}");
    assert!(text.contains(r#""type":"unprotect""#), "{text}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn agents_undo_and_redo_only_their_own_operations() {
    let dir = scratch("agent-undo");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    append(&dir, Actor::User, paint(1, [1, 1, 1]), None).unwrap();
    append(&dir, Actor::Agent, paint(2, [2, 2, 2]), None).unwrap();
    // The agent's own paint: fine both ways.
    assert_eq!(undo_as(&dir, Actor::Agent, None).unwrap().0, Some(OpId(1)));
    assert_eq!(redo_as(&dir, Actor::Agent, None).unwrap().0, OpId(2));
    undo_as(&dir, Actor::Agent, None).unwrap();
    // Next would undo the user's paint: refused, nothing changes.
    let rev = read_manifest(&dir).unwrap().revision;
    assert!(matches!(
        undo_as(&dir, Actor::Agent, None),
        Err(Error::NotTheAgents(_))
    ));
    assert_eq!(read_manifest(&dir).unwrap().revision, rev);
    // The user undoes it; the agent may not redo it.
    undo(&dir, None).unwrap();
    assert!(matches!(
        redo_as(&dir, Actor::Agent, None),
        Err(Error::NotTheAgents(_))
    ));
    assert_eq!(redo(&dir, None).unwrap().0, OpId(1));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn shapes_round_trip_and_old_lines_still_load() {
    use planpaint_domain::{ManualShape, PatternSettings, ShapeGeometry};
    let dir = scratch("shapes");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let ops = vec![
        OperationKind::CreateShape(Box::new(ManualShape {
            id: 1,
            page: 0,
            name: "açık ofis".into(),
            z_order: 2,
            geometry: ShapeGeometry::Polygon {
                points: vec![[10.0, 10.0], [90.5, 10.0], [50.0, 70.25]],
            },
        })),
        OperationKind::TransformShape {
            id: 1,
            geometry: ShapeGeometry::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 5.0,
                y1: 4.0,
            },
            name: None,
            z_order: Some(-1),
        },
        OperationKind::PaintSolid {
            targets: vec![],
            shapes: vec![1],
            children: ChildPolicy::Exclude,
            color: Rgb([1, 2, 3]),
            opacity: Opacity::FULL,
        },
        OperationKind::PaintMaterial {
            targets: vec![],
            shapes: vec![1],
            children: ChildPolicy::Exclude,
            material: "oak".into(),
            settings: PatternSettings::default(),
        },
        OperationKind::Protect {
            targets: vec![],
            shapes: vec![1],
            children: ChildPolicy::Exclude,
            on: true,
        },
        OperationKind::DeleteShape { id: 1 },
    ];
    for kind in &ops {
        append(&dir, Actor::User, kind.clone(), None).unwrap();
    }
    let h = load_history(&dir).unwrap();
    let back: Vec<OperationKind> = h.active().iter().map(|o| o.kind.clone()).collect();
    assert_eq!(back, ops);
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(text.contains(r#""geometry":{"polygon":[[10.0,10.0],[90.5,10.0],[50.0,70.25]]}"#));
    // Region paints keep their old form: no `shapes` key.
    append(&dir, Actor::User, paint(2, [1, 2, 3]), None).unwrap();
    let last = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(!last.lines().last().unwrap().contains("shapes"));
    // A crossing polygon is refused before it is written.
    let bow = OperationKind::CreateShape(Box::new(ManualShape {
        id: 2,
        page: 0,
        name: String::new(),
        z_order: 0,
        geometry: ShapeGeometry::Polygon {
            points: vec![[0.0, 0.0], [5.0, 5.0], [5.0, 0.0], [0.0, 5.0]],
        },
    }));
    assert!(append(&dir, Actor::User, bow, None).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn shape_ids_and_owners_are_checked_under_the_lock() {
    use planpaint_domain::{ManualShape, ShapeGeometry};
    let dir = scratch("shape-owner");
    create(&dir, "p", PDF, "a.pdf").unwrap();
    let make = |id| {
        OperationKind::CreateShape(Box::new(ManualShape {
            id,
            page: 0,
            name: String::new(),
            z_order: 0,
            geometry: ShapeGeometry::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 4.0,
                y1: 4.0,
            },
        }))
    };
    let paint = |shapes: Vec<u32>| OperationKind::PaintSolid {
        targets: vec![],
        shapes,
        children: ChildPolicy::Exclude,
        color: Rgb([1, 2, 3]),
        opacity: Opacity::FULL,
    };
    append(&dir, Actor::User, make(1), None).unwrap();
    // Agents may not delete a user's shape, even through the store.
    assert!(
        append(
            &dir,
            Actor::Agent,
            OperationKind::DeleteShape { id: 1 },
            None
        )
        .is_err()
    );
    // Ids are never reused, also after an undo.
    assert!(append(&dir, Actor::User, make(1), None).is_err());
    undo(&dir, None).unwrap();
    assert!(append(&dir, Actor::User, make(1), None).is_err());
    append(&dir, Actor::Agent, make(2), None).unwrap();
    // Paints name existing shapes only.
    assert!(append(&dir, Actor::User, paint(vec![1]), None).is_err());
    append(&dir, Actor::Agent, paint(vec![2]), None).unwrap();
    // A protected agent shape is out of the agent's reach too.
    let protect = OperationKind::Protect {
        targets: vec![],
        shapes: vec![2],
        children: ChildPolicy::Exclude,
        on: true,
    };
    append(&dir, Actor::User, protect, None).unwrap();
    assert!(
        append(
            &dir,
            Actor::Agent,
            OperationKind::DeleteShape { id: 2 },
            None
        )
        .is_err()
    );
    append(
        &dir,
        Actor::User,
        OperationKind::DeleteShape { id: 2 },
        None,
    )
    .unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn barrier_operations_round_trip_and_replay() {
    let dir = scratch("barrier");
    create(&dir, "p", PDF, "a.pdf").unwrap();

    let add = |from: [f64; 2], to: [f64; 2]| OperationKind::AddBarrier {
        page: 0,
        from,
        to,
    };
    let remove = |from: [f64; 2], to: [f64; 2]| OperationKind::RemoveBarrier {
        page: 0,
        from,
        to,
    };

    // Add two barriers.
    append(&dir, Actor::User, add([10.0, 20.0], [30.0, 40.0]), None).unwrap();
    append(&dir, Actor::User, add([50.0, 60.0], [70.0, 80.0]), None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 2);
    assert_eq!(h.barriers_for_page(1), Vec::<[f64; 4]>::new());

    // Round-trip: re-read from disk.
    let h = load_history(&dir).unwrap();
    assert_eq!(
        h.get(OpId(1)).unwrap().kind,
        add([10.0, 20.0], [30.0, 40.0])
    );
    let text = fs::read_to_string(dir.join(HISTORY)).unwrap();
    assert!(text.contains(r#""type":"add_barrier""#), "{text}");

    // Remove one barrier.
    append(
        &dir,
        Actor::User,
        remove([10.0, 20.0], [30.0, 40.0]),
        None,
    )
    .unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 1);
    assert_eq!(h.barriers_for_page(0)[0], [50.0, 60.0, 70.0, 80.0]);

    // Undo the remove: barrier comes back.
    undo(&dir, None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 2);

    // Redo the remove.
    redo(&dir, None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 1);

    // Clear all barriers on page 0.
    append(
        &dir,
        Actor::User,
        OperationKind::ClearBarriers { page: 0 },
        None,
    )
    .unwrap();
    let h = load_history(&dir).unwrap();
    assert!(h.barriers_for_page(0).is_empty());

    // Undo the clear: barrier comes back.
    undo(&dir, None).unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 1);

    // Agents can also add and remove barriers.
    append(
        &dir,
        Actor::Agent,
        add([100.0, 200.0], [300.0, 400.0]),
        None,
    )
    .unwrap();
    let h = load_history(&dir).unwrap();
    assert_eq!(h.barriers_for_page(0).len(), 2);

    // Invalid coordinates are refused.
    assert!(append(
        &dir,
        Actor::User,
        add([f64::NAN, 0.0], [1.0, 1.0]),
        None,
    )
    .is_err());
    assert!(append(
        &dir,
        Actor::User,
        add([2e7, 0.0], [1.0, 1.0]),
        None,
    )
    .is_err());

    fs::remove_dir_all(&dir).unwrap();
}
