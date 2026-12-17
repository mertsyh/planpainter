//! Create/open round trips and every rejection path of the v1 project format.

use planpaint_store_fs::{Error, MANIFEST, create, open, source_path};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// A fresh, unique directory under the system temp dir (no tempfile dependency).
fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(
        format!(
            "planpaint-store-fs-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        )
        .replace([':', ' '], "_"),
    );
    let _ = fs::remove_dir_all(&d);
    d
}

const PDF: &[u8] = b"%PDF-1.7\n% not a real document; the store never parses it\n%%EOF\n";

fn edit_manifest(dir: &std::path::Path, f: impl FnOnce(&mut Value)) {
    let p = dir.join(MANIFEST);
    let mut v: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    f(&mut v);
    fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
}

#[test]
fn create_then_open_round_trips_and_is_relocatable() {
    let dir = scratch("roundtrip");
    let created = create(&dir, "Roof plan", PDF, "plan.pdf").unwrap();
    assert_eq!(created.revision, 0);
    assert_eq!(created.source.byte_len, PDF.len() as u64);
    assert_eq!(created.source.sha256.to_hex().len(), 64);
    for d in ["source", "assets", "cache", "exports"] {
        assert!(dir.join(d).is_dir(), "{d}");
    }
    assert_eq!(fs::read(source_path(&dir)).unwrap(), PDF);
    assert!(!dir.join("project.tmp").exists());

    let moved = scratch("moved");
    fs::rename(&dir, &moved).unwrap();
    assert_eq!(open(&moved).unwrap(), created);

    let v: Value = serde_json::from_slice(&fs::read(moved.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(v["format"], "planpaint-project");
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["source"]["path"], "source/original.pdf");
    fs::remove_dir_all(&moved).unwrap();
}

#[test]
fn sha256_matches_known_vector() {
    let dir = scratch("sha");
    let p = create(&dir, "x", b"abc", "abc.pdf").unwrap();
    assert_eq!(
        p.source.sha256.to_hex(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn create_refuses_non_empty_directory() {
    let dir = scratch("nonempty");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("keep.txt"), b"user data").unwrap();
    assert!(matches!(
        create(&dir, "x", PDF, "a.pdf"),
        Err(Error::NotEmpty(_))
    ));
    assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"user data");
    fs::remove_dir_all(&dir).unwrap();
}

/// (name, damage applied after create, expected error).
type Case = (
    &'static str,
    Box<dyn Fn(&std::path::Path)>,
    fn(&Error) -> bool,
);

#[test]
fn open_rejects_missing_tampered_and_invalid_projects() {
    let empty = scratch("empty");
    fs::create_dir_all(&empty).unwrap();
    assert!(matches!(open(&empty), Err(Error::NotAProject(_))));
    fs::remove_dir_all(&empty).unwrap();

    let cases: Vec<Case> = vec![
        (
            "tampered",
            Box::new(|d| fs::write(source_path(d), b"changed").unwrap()),
            |e| matches!(e, Error::SourceMismatch { .. }),
        ),
        (
            "future",
            Box::new(|d| edit_manifest(d, |v| v["schema_version"] = json!(2))),
            |e| matches!(e, Error::UnsupportedVersion(2)),
        ),
        (
            "zero-version",
            Box::new(|d| edit_manifest(d, |v| v["schema_version"] = json!(0))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "format",
            Box::new(|d| edit_manifest(d, |v| v["format"] = json!("other"))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "unknown-field",
            Box::new(|d| edit_manifest(d, |v| v["surprise"] = json!(1))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "unknown-source-field",
            Box::new(|d| edit_manifest(d, |v| v["source"]["extra"] = json!(1))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "traversal",
            Box::new(|d| edit_manifest(d, |v| v["source"]["path"] = json!("../evil.pdf"))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "bad-hash",
            Box::new(|d| edit_manifest(d, |v| v["source"]["sha256"] = json!("xyz"))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "bare-extension",
            Box::new(|d| edit_manifest(d, |v| v["extensions"] = json!({"nodot": 1}))),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            // Codex 2E review: a size mismatch is refused before reading.
            "longer-source",
            Box::new(|d| fs::write(source_path(d), [PDF, b"x"].concat()).unwrap()),
            |e| matches!(e, Error::SourceMismatch { .. }),
        ),
        (
            "oversized-claim",
            Box::new(|d| edit_manifest(d, |v| v["source"]["bytes"] = json!(1u64 << 40))),
            |e| matches!(e, Error::SourceMismatch { .. }),
        ),
        (
            "huge-manifest",
            Box::new(|d| fs::write(d.join(MANIFEST), vec![b' '; (1 << 20) + 1]).unwrap()),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
        (
            "truncated",
            Box::new(|d| fs::write(d.join(MANIFEST), b"{\"format\":").unwrap()),
            |e| matches!(e, Error::InvalidManifest(_)),
        ),
    ];
    for (tag, damage, expected) in cases {
        let dir = scratch(tag);
        create(&dir, "x", PDF, "a.pdf").unwrap();
        damage(&dir);
        let err = open(&dir).unwrap_err();
        assert!(expected(&err), "{tag}: {err:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn read_manifest_skips_the_source() {
    let dir = scratch("manifest-only");
    let p = create(&dir, "x", PDF, "a.pdf").unwrap();
    fs::write(source_path(&dir), b"changed").unwrap();
    assert_eq!(planpaint_store_fs::read_manifest(&dir).unwrap(), p);
    assert!(open(&dir).is_err());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn namespaced_extensions_are_accepted() {
    let dir = scratch("ext");
    let p = create(&dir, "x", PDF, "a.pdf").unwrap();
    edit_manifest(&dir, |v| v["extensions"] = json!({"acme.note": {"k": "v"}}));
    assert_eq!(open(&dir).unwrap(), p);
    fs::remove_dir_all(&dir).unwrap();
}
