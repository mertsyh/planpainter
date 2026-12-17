//! Task 3.5: materials through the facade (no PDFium needed).

use planpaint::{
    Actor, ErrorKind, MaterialRequest, PatternSettings, define_material, materials, undo,
};
use std::path::PathBuf;

fn texture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../planpaint-store-fs/tests/data/two-colours-16x8.jpg")
}

fn oak() -> MaterialRequest {
    MaterialRequest {
        id: "light-oak".into(),
        category: "wood".into(),
        tile_size_m: [1.2, 0.2],
        origin_url: Some("https://example.com/oak.jpg".into()),
        license: Some("CC0-1.0".into()),
        defaults: PatternSettings::default(),
    }
}

#[test]
fn define_list_redefine_and_undo() {
    let dir = std::env::temp_dir().join(format!("planpaint-material-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    planpaint_store_fs::create(&dir, "p", b"%PDF-1.7\n%%EOF\n", "a.pdf").unwrap();
    let revision = |d: &std::path::Path| planpaint::open_project(d).unwrap().revision;

    let m = define_material(&dir, Actor::Agent, &texture(), oak(), Some(0)).unwrap();
    assert_eq!((m.source, m.license.as_str()), ("agent", "CC0-1.0"));
    assert_eq!(m.texture_px, [16, 8]);
    assert!(
        dir.join("assets")
            .join(format!("{}.png", m.texture_sha256))
            .is_file()
    );

    let mut tile = oak();
    tile.id = "tile-60".into();
    tile.category = "tile".into();
    tile.tile_size_m = [0.6, 0.6];
    tile.origin_url = None;
    tile.license = None;
    tile.defaults.rotation_degrees = 45.0;
    let t = define_material(&dir, Actor::User, &texture(), tile, None).unwrap();
    assert_eq!((t.source, t.license.as_str()), ("user", "unknown"));
    assert_eq!(t.texture_sha256, m.texture_sha256, "same image, one asset");
    assert_eq!(t.defaults.rotation_degrees, 45.0);

    // Redefining an id replaces it; undo brings the old one back.
    let mut bigger = oak();
    bigger.tile_size_m = [2.4, 0.2];
    define_material(&dir, Actor::User, &texture(), bigger, None).unwrap();
    let list = materials(&dir).unwrap();
    assert_eq!(
        list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["light-oak", "tile-60"]
    );
    assert_eq!(list[0].tile_size_m, [2.4, 0.2]);
    undo(&dir, None).unwrap();
    assert_eq!(materials(&dir).unwrap()[0].tile_size_m, [1.2, 0.2]);

    // Invalid requests write nothing, not even the asset.
    let before = revision(&dir);
    let assets = std::fs::read_dir(dir.join("assets")).unwrap().count();
    type Change = Box<dyn Fn(&mut MaterialRequest)>;
    let bad: Vec<Change> = vec![
        Box::new(|r| r.id = "Light Oak".into()),
        Box::new(|r| r.tile_size_m = [0.0, 1.0]),
        Box::new(|r| r.origin_url = Some("ftp://x".into())),
        Box::new(|r| r.defaults.scale_percent = 0.0),
    ];
    for f in bad {
        let mut r = oak();
        f(&mut r);
        let e = define_material(&dir, Actor::User, &texture(), r, None).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Input, "{e}");
    }
    let not_image = dir.join("project.json");
    let e = define_material(&dir, Actor::User, &not_image, oak(), None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Input, "{e}");
    let e = define_material(&dir, Actor::User, &dir.join("missing.png"), oak(), None).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Io, "{e}");
    assert_eq!(revision(&dir), before);
    assert_eq!(
        std::fs::read_dir(dir.join("assets")).unwrap().count(),
        assets
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
