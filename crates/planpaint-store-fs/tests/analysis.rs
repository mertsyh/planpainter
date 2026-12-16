//! Task 2.4: immutable, content-addressed analysis revisions.

use planpaint_domain::{
    AnalysisIdentity, Layout, PageGeometry, Region, Regions, RenderIdentity, RenderProfile,
    Rotation, Sha256, UserRect,
};
use planpaint_raster::LabelMap;
use planpaint_store_fs::{Error, list_analyses, load_analysis, save_analysis};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const W: u32 = 20;
const H: u32 = 10;

fn identity(params: &str) -> AnalysisIdentity {
    let rect = UserRect::from_corners([0.0, 0.0, f64::from(W), f64::from(H)]).unwrap();
    let geometry = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
    let profile = RenderProfile::new(72.0, Layout::Whole).unwrap();
    let render = RenderIdentity::new("fake".into(), Sha256([7; 32]), 0, geometry, profile).unwrap();
    AnalysisIdentity::new(render, "seg/1".into(), params.into(), vec![])
}

fn project(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "planpaint-analysis-{tag}-{}-{nanos}",
        std::process::id()
    ));
    planpaint_store_fs::create(&dir, "t", b"%PDF-1.7\n", "t.pdf").unwrap();
    dir
}

fn region(id: u32, area: u64, bbox: [u32; 4], parent: Option<u32>) -> Region {
    Region {
        id,
        area,
        bbox,
        touches_border: false,
        kept: true,
        parent,
    }
}

/// Label 1: rectangle [2,2)-[8,6); label 2 inside it at [4,3)-[6,5) (child);
/// region 3 dropped (no pixels).
fn sample() -> (LabelMap, Regions) {
    let mut data = vec![0u32; (W * H) as usize];
    for y in 2..6 {
        for x in 2..8 {
            data[(y * W + x) as usize] = 1;
        }
    }
    for y in 3..5 {
        for x in 4..6 {
            data[(y * W + x) as usize] = 2;
        }
    }
    let mut dropped = region(3, 3, [10, 1, 13, 2], None);
    dropped.kept = false;
    let regions = Regions::new(
        W,
        H,
        vec![
            region(1, 20, [2, 2, 8, 6], None),
            region(2, 4, [4, 3, 6, 5], Some(1)),
            dropped,
        ],
    )
    .unwrap();
    (LabelMap::new(W, H, data).unwrap(), regions)
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for sub in ["analyses", "assets"] {
        let Ok(rd) = fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in rd {
            let p = e.unwrap().path();
            out.push((p.clone(), fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

fn is_invalid(r: Result<impl std::fmt::Debug, Error>) -> bool {
    matches!(r, Err(Error::InvalidAnalysis(_)))
}

#[test]
fn round_trip_dedupe_and_immutability() {
    let dir = project("roundtrip");
    let (labels, regions) = sample();
    let a = identity("thr32");
    assert_eq!(save_analysis(&dir, 0, &a, &labels, &regions).unwrap(), 1);
    let before = files(&dir);
    assert_eq!(before.len(), 3, "record + label map + regions");

    // Same identity: same revision, nothing written or rewritten.
    assert_eq!(save_analysis(&dir, 0, &a, &labels, &regions).unwrap(), 1);
    assert_eq!(files(&dir), before);

    let loaded = load_analysis(&dir, 1).unwrap();
    assert_eq!(loaded.revision, 1);
    assert_eq!(loaded.page, 0);
    assert_eq!(loaded.labels, labels);
    assert_eq!(loaded.regions, regions);
    assert_eq!(loaded.parameters, "thr32");

    // New parameters: new revision; assets are shared by content address.
    assert_eq!(
        save_analysis(&dir, 0, &identity("thr64"), &labels, &regions).unwrap(),
        2
    );
    let after = files(&dir);
    assert_eq!(after.len(), 4, "one new record, assets reused");
    for (p, bytes) in &before {
        assert!(after.contains(&(p.clone(), bytes.clone())), "{p:?} changed");
    }
    let list = list_analyses(&dir).unwrap();
    assert_eq!(
        list.iter().map(|s| s.revision).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_ne!(list[0].identity, list[1].identity);
    assert_eq!(list[1].region_count, 3);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn inconsistent_inputs_are_rejected_before_writing() {
    let dir = project("inconsistent");
    let (labels, regions) = sample();
    let a = identity("x");
    let mut cases = Vec::new();

    let mut d = labels.data().to_vec();
    d[0] = 4; // label with no region
    cases.push(LabelMap::new(W, H, d).unwrap());
    let mut d = labels.data().to_vec();
    d[0] = 1; // area and bbox of region 1 no longer match
    cases.push(LabelMap::new(W, H, d).unwrap());
    let mut d = labels.data().to_vec();
    d[(W + 10) as usize] = 3; // dropped region with pixels
    cases.push(LabelMap::new(W, H, d).unwrap());

    for bad in cases {
        assert!(is_invalid(save_analysis(&dir, 0, &a, &bad, &regions)));
    }
    let wrong_size = LabelMap::new(W + 1, H, vec![0; ((W + 1) * H) as usize]).unwrap();
    assert!(is_invalid(save_analysis(
        &dir,
        0,
        &a,
        &wrong_size,
        &regions
    )));
    assert!(files(&dir).is_empty(), "nothing written");

    let not_project = std::env::temp_dir().join("planpaint-analysis-not-a-project");
    let _ = fs::create_dir(&not_project);
    assert!(matches!(
        save_analysis(&not_project, 0, &a, &labels, &regions),
        Err(Error::NotAProject(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tampering_is_detected_on_load() {
    let (labels, regions) = sample();
    let a = identity("x");

    // 1. Flip one byte of each asset: digest mismatch.
    for ext in ["png", "json"] {
        let dir = project(&format!("tamper-{ext}"));
        save_analysis(&dir, 0, &a, &labels, &regions).unwrap();
        let asset = files(&dir)
            .into_iter()
            .find(|(p, _)| p.extension().unwrap() == ext && p.parent().unwrap().ends_with("assets"))
            .unwrap();
        let mut bytes = asset.1;
        let last = bytes.len() - 2;
        bytes[last] ^= 1;
        fs::write(&asset.0, bytes).unwrap();
        match load_analysis(&dir, 1) {
            Err(Error::InvalidAnalysis(m)) => assert!(m.contains("corrupt"), "{ext}: {m}"),
            other => panic!("{ext}: expected corruption, got {other:?}"),
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    // 2. Edit the record: wrong count, wrong size, wrong revision, unknown field.
    let edits: [(&str, &str); 4] = [
        ("\"region_count\": 3", "\"region_count\": 2"),
        ("\"width\": 20", "\"width\": 21"),
        ("\"revision\": 1", "\"revision\": 2"),
        ("\"page\": 0", "\"page\": 0, \"extra\": 1"),
    ];
    for (from, to) in edits {
        let dir = project("tamper-record");
        save_analysis(&dir, 0, &a, &labels, &regions).unwrap();
        let rec = dir.join("analyses/1.json");
        let text = fs::read_to_string(&rec).unwrap();
        assert!(text.contains(from), "{from}");
        fs::write(&rec, text.replace(from, to)).unwrap();
        assert!(is_invalid(load_analysis(&dir, 1)), "{from} -> {to}");
        fs::remove_dir_all(&dir).unwrap();
    }

    // 3. A newer schema version is reported as such, never guessed at.
    let dir = project("tamper-version");
    save_analysis(&dir, 0, &a, &labels, &regions).unwrap();
    let rec = dir.join("analyses/1.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(
        &rec,
        text.replace("\"schema_version\": 1", "\"schema_version\": 2"),
    )
    .unwrap();
    assert!(matches!(
        load_analysis(&dir, 1),
        Err(Error::UnsupportedVersion(2))
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn label_png_of_another_size_is_rejected() {
    // A valid, correctly addressed PNG of a different size: the record's
    // dimensions win and the decoder refuses it.
    let dir = project("png-size");
    let (labels, regions) = sample();
    save_analysis(&dir, 0, &identity("x"), &labels, &regions).unwrap();

    let other_dir = project("png-size-other");
    let big = LabelMap::new(W, H + 1, vec![0; (W * (H + 1)) as usize]).unwrap();
    let big_regions = Regions::new(W, H + 1, Vec::new()).unwrap();
    let rect = UserRect::from_corners([0.0, 0.0, f64::from(W), f64::from(H + 1)]).unwrap();
    let geometry = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
    let render = RenderIdentity::new(
        "fake".into(),
        Sha256([7; 32]),
        0,
        geometry,
        RenderProfile::new(72.0, Layout::Whole).unwrap(),
    )
    .unwrap();
    let big_id = AnalysisIdentity::new(render, "seg/1".into(), "x".into(), vec![]);
    save_analysis(&other_dir, 0, &big_id, &big, &big_regions).unwrap();
    let (big_png, big_bytes) = files(&other_dir)
        .into_iter()
        .find(|(p, _)| p.extension().unwrap() == "png")
        .unwrap();
    let name = big_png.file_name().unwrap().to_owned();
    fs::write(dir.join("assets").join(&name), big_bytes).unwrap();

    let rec = dir.join("analyses/1.json");
    let text = fs::read_to_string(&rec).unwrap();
    let old = files(&dir)
        .into_iter()
        .find(|(p, _)| p.extension().unwrap() == "png")
        .map(|(p, _)| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .unwrap();
    let new = Path::new(&name).file_stem().unwrap().to_str().unwrap();
    // `files` sorts by path, so pick the original by excluding the new name.
    let old = if old == new {
        files(&dir)
            .into_iter()
            .filter(|(p, _)| p.extension().unwrap() == "png")
            .map(|(p, _)| p.file_stem().unwrap().to_str().unwrap().to_owned())
            .find(|s| s != new)
            .unwrap()
    } else {
        old
    };
    fs::write(&rec, text.replace(&old, new)).unwrap();
    match load_analysis(&dir, 1) {
        Err(Error::InvalidAnalysis(m)) => assert!(m.contains("recorded size"), "{m}"),
        other => panic!("expected a size rejection, got {other:?}"),
    }
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other_dir).unwrap();
}

#[test]
fn only_canonical_record_names_count_as_revisions() {
    let dir = project("names");
    fs::create_dir_all(dir.join("analyses")).unwrap();
    for junk in ["0.json", "01.json", "+3.json", "x.json", "5.json.tmp", "7"] {
        fs::write(dir.join("analyses").join(junk), b"junk").unwrap();
    }
    assert!(list_analyses(&dir).unwrap().is_empty());
    let (labels, regions) = sample();
    assert_eq!(
        save_analysis(&dir, 0, &identity("x"), &labels, &regions).unwrap(),
        1
    );
    assert_eq!(fs::read(dir.join("analyses/01.json")).unwrap(), b"junk");
    assert!(matches!(load_analysis(&dir, 3), Err(Error::Io { .. })));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn valid_but_mismatched_assets_are_rejected() {
    // Both assets are valid and correctly addressed, but belong to different
    // analyses: only the label-map consistency check can catch this.
    let dir = project("mismatch");
    let (labels, regions) = sample();
    save_analysis(&dir, 0, &identity("x"), &labels, &regions).unwrap();
    let rec = dir.join("analyses/1.json");
    let text = fs::read_to_string(&rec).unwrap();
    let old_json = files(&dir)
        .into_iter()
        .find(|(p, _)| p.extension().unwrap() == "json" && p.parent().unwrap().ends_with("assets"))
        .map(|(p, _)| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .unwrap();

    // Same shapes moved one pixel right.
    let other = project("mismatch-other");
    let shifted: Vec<u32> = (0..(W * H))
        .map(|i| {
            let (x, y) = (i % W, i / W);
            if x == 0 {
                0
            } else {
                labels.get(x - 1, y).unwrap()
            }
        })
        .collect();
    let mut dropped = region(3, 3, [10, 1, 13, 2], None);
    dropped.kept = false;
    let shifted_regions = Regions::new(
        W,
        H,
        vec![
            region(1, 20, [3, 2, 9, 6], None),
            region(2, 4, [5, 3, 7, 5], Some(1)),
            dropped,
        ],
    )
    .unwrap();
    let shifted = LabelMap::new(W, H, shifted).unwrap();
    save_analysis(&other, 0, &identity("x"), &shifted, &shifted_regions).unwrap();
    let (src, bytes) = files(&other)
        .into_iter()
        .find(|(p, _)| p.extension().unwrap() == "json" && p.parent().unwrap().ends_with("assets"))
        .unwrap();
    let name = src.file_name().unwrap().to_owned();
    fs::write(dir.join("assets").join(&name), bytes).unwrap();
    let new_json = Path::new(&name).file_stem().unwrap().to_str().unwrap();
    assert_ne!(old_json, new_json);
    fs::write(&rec, text.replace(&old_json, new_json)).unwrap();

    match load_analysis(&dir, 1) {
        Err(Error::InvalidAnalysis(m)) => assert!(m.contains("does not match"), "{m}"),
        other => panic!("expected a consistency rejection, got {other:?}"),
    }
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other).unwrap();
}
