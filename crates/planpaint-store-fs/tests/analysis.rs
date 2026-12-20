//! Task 2.4: immutable, content-addressed analysis revisions, including the
//! Codex 2B review regressions.

use planpaint_domain::{
    AnalysisIdentity, Barrier, BarrierSource, Layout, PageGeometry, Point, Region, Regions,
    RenderIdentity, RenderProfile, Rotation, Sha256, UserRect,
};
use planpaint_raster::LabelMap;
use planpaint_store_fs::{Error, list_analyses, load_analysis, save_analysis};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const W: u32 = 20;
const H: u32 = 10;

fn source(dir: &Path) -> Sha256 {
    planpaint_store_fs::open(dir).unwrap().source.sha256
}

fn render(source: Sha256, page: usize, w: f64, h: f64) -> RenderIdentity {
    let rect = UserRect::from_corners([0.0, 0.0, w, h]).unwrap();
    let geometry = PageGeometry::new(rect, None, Rotation::R0, 1.0).unwrap();
    let profile = RenderProfile::new(72.0, Layout::Whole).unwrap();
    RenderIdentity::new("fake".into(), source, page, geometry, profile).unwrap()
}

fn identity_with(dir: &Path, params: &str, barriers: Vec<Barrier>) -> AnalysisIdentity {
    let r = render(source(dir), 0, f64::from(W), f64::from(H));
    AnalysisIdentity::new(r, "seg/1".into(), params.into(), barriers)
}

fn identity(dir: &Path, params: &str) -> AnalysisIdentity {
    identity_with(dir, params, vec![])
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
        ink: false,
        stair: false,
    }
}

/// Label 1: rectangle [2,2)-[8,6); label 2 inside it at [4,3)-[6,5) (child);
/// region 3 dropped (no pixels). `dx` shifts both shapes right.
fn sample_shifted(dx: u32) -> (LabelMap, Regions) {
    let mut data = vec![0u32; (W * H) as usize];
    for y in 2..6 {
        for x in 2 + dx..8 + dx {
            data[(y * W + x) as usize] = 1;
        }
    }
    for y in 3..5 {
        for x in 4 + dx..6 + dx {
            data[(y * W + x) as usize] = 2;
        }
    }
    let mut dropped = region(3, 3, [10, 1, 13, 2], None);
    dropped.kept = false;
    let regions = Regions::new(
        W,
        H,
        vec![
            region(1, 20, [2 + dx, 2, 8 + dx, 6], None),
            region(2, 4, [4 + dx, 3, 6 + dx, 5], Some(1)),
            dropped,
        ],
    )
    .unwrap();
    (LabelMap::new(W, H, data).unwrap(), regions)
}

fn sample() -> (LabelMap, Regions) {
    sample_shifted(0)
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

fn asset(dir: &Path, ext: &str) -> PathBuf {
    files(dir)
        .into_iter()
        .map(|(p, _)| p)
        .find(|p| {
            p.extension().is_some_and(|e| e == ext) && p.parent().unwrap().ends_with("assets")
        })
        .unwrap()
}

fn stem(p: &Path) -> String {
    p.file_stem().unwrap().to_str().unwrap().to_owned()
}

fn invalid_msg<T: std::fmt::Debug>(r: Result<T, Error>) -> String {
    match r {
        Err(Error::InvalidAnalysis(m)) => m,
        other => panic!("expected InvalidAnalysis, got {other:?}"),
    }
}

fn edit_record(dir: &Path, revision: u64, from: &str, to: &str) {
    let rec = dir.join(format!("analyses/{revision}.json"));
    let text = fs::read_to_string(&rec).unwrap();
    assert!(text.contains(from), "{from}");
    fs::write(&rec, text.replacen(from, to, 1)).unwrap();
}

fn hex(b: Vec<u8>) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha_hex(b: &[u8]) -> String {
    use sha2::Digest;
    hex(sha2::Sha256::digest(b).to_vec())
}

/// Re-points a record at another identity, updating the stored digest too,
/// so only the checks after the digest are exercised.
fn swap_identity(dir: &Path, revision: u64, from: &AnalysisIdentity, to: &AnalysisIdentity) {
    let (a, b) = (from.canonical_bytes(), to.canonical_bytes());
    edit_record(dir, revision, &sha_hex(&a), &sha_hex(&b));
    edit_record(dir, revision, &hex(a), &hex(b));
}

#[test]
fn round_trip_dedupe_and_immutability() {
    let dir = project("roundtrip");
    let (labels, regions) = sample();
    let a = identity(&dir, "thr32");
    assert_eq!(save_analysis(&dir, &a, &labels, &regions).unwrap(), 1);
    let before = files(&dir);
    assert_eq!(before.len(), 4, "record, counter, label map, regions");

    // Same identity: same revision, nothing written or rewritten.
    assert_eq!(save_analysis(&dir, &a, &labels, &regions).unwrap(), 1);
    assert_eq!(files(&dir), before);

    let loaded = load_analysis(&dir, 1).unwrap();
    assert_eq!(loaded.revision, 1);
    assert_eq!(loaded.page, 0);
    assert_eq!(loaded.labels, labels);
    assert_eq!(loaded.regions, regions);
    assert_eq!(loaded.parameters, "thr32");
    assert_eq!(loaded.algorithm, "seg/1");

    // New parameters: new revision; assets are shared by content address.
    let b = identity(&dir, "thr64");
    assert_eq!(save_analysis(&dir, &b, &labels, &regions).unwrap(), 2);
    let after = files(&dir);
    assert_eq!(after.len(), 5, "one new record, assets reused");
    for (p, bytes) in &before {
        if !p.ends_with("counter") {
            assert!(after.contains(&(p.clone(), bytes.clone())), "{p:?} changed");
        }
    }
    let list = list_analyses(&dir).unwrap();
    assert_eq!(
        list.iter().map(|s| s.revision).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_ne!(list[0].identity, list[1].identity);
    assert_eq!(list[1].region_count, 3);
    assert_eq!(list[1].source, source(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

/// Task 4.12: the ink flag round-trips and is written only when set, so
/// records without ink regions keep their bytes.
#[test]
fn ink_regions_round_trip() {
    let dir = project("ink");
    let (mut labels, regions) = sample();
    let plain = asset_bytes_of_regions(&dir, &labels, &regions, "plain");
    assert!(!plain.contains("ink"), "{plain}");
    let mut list = regions.into_vec();
    list[0].stair = true;
    let mut wall = region(4, 2, [0, 0, 2, 1], None);
    wall.touches_border = true;
    wall.ink = true;
    list.push(wall);
    let mut data = labels.into_data();
    data[0] = 4;
    data[1] = 4;
    labels = LabelMap::new(W, H, data).unwrap();
    let regions = Regions::new(W, H, list).unwrap();
    let text = asset_bytes_of_regions(&dir, &labels, &regions, "ink");
    assert_eq!(text.matches("\"ink\":true").count(), 1, "{text}");
    assert_eq!(text.matches("\"stair\":true").count(), 1, "{text}");
    assert!(
        !text.contains("\"ink\":false") && !text.contains("\"stair\":false"),
        "flags are written only when set"
    );
    let loaded = load_analysis(&dir, 2).unwrap();
    assert_eq!(loaded.regions, regions);
    assert!(loaded.regions.get(4).unwrap().ink);
    assert!(loaded.regions.get(1).unwrap().stair);
    fs::remove_dir_all(&dir).unwrap();
}

/// Saves an analysis with parameters `params` and returns its regions asset.
fn asset_bytes_of_regions(
    dir: &Path,
    labels: &LabelMap,
    regions: &Regions,
    params: &str,
) -> String {
    let rev = save_analysis(dir, &identity(dir, params), labels, regions).unwrap();
    let record = fs::read_to_string(dir.join("analyses").join(format!("{rev}.json"))).unwrap();
    let v: serde_json::Value = serde_json::from_str(&record).unwrap();
    let sha = v["regions_sha256"].as_str().unwrap();
    fs::read_to_string(dir.join("assets").join(format!("{sha}.json"))).unwrap()
}

#[test]
fn barriers_round_trip_with_provenance() {
    let dir = project("barriers");
    let (labels, regions) = sample();
    let p = |x, y| Point::new(x, y);
    let barriers = vec![
        Barrier::new(p(1.5, 2.0), p(1.5, 8.0), BarrierSource::User).unwrap(),
        Barrier::new(p(-0.0, 3.25), p(9.0, 3.25), BarrierSource::Agent).unwrap(),
    ];
    let a = identity_with(&dir, "x", barriers.clone());
    assert_eq!(save_analysis(&dir, &a, &labels, &regions).unwrap(), 1);
    let loaded = load_analysis(&dir, 1).unwrap();
    assert_eq!(loaded.barriers.len(), 2);
    assert_eq!(loaded.barriers[1].source(), BarrierSource::Agent);
    assert_eq!(loaded.barriers[0].from(), barriers[0].from());

    // Provenance that no longer describes the identity's geometry is rejected.
    edit_record(&dir, 1, "1.5", "1.75");
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("barriers do not match"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn inconsistent_inputs_are_rejected_before_writing() {
    let dir = project("inconsistent");
    let (labels, regions) = sample();
    let a = identity(&dir, "x");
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
        invalid_msg(save_analysis(&dir, &a, &bad, &regions));
    }
    let wrong_size = LabelMap::new(W + 1, H, vec![0; ((W + 1) * H) as usize]).unwrap();
    invalid_msg(save_analysis(&dir, &a, &wrong_size, &regions));

    // Codex 2B: an identity for another PDF must not be stored here.
    let foreign = AnalysisIdentity::new(
        render(Sha256([7; 32]), 0, f64::from(W), f64::from(H)),
        "seg/1".into(),
        "x".into(),
        vec![],
    );
    let m = invalid_msg(save_analysis(&dir, &foreign, &labels, &regions));
    assert!(m.contains("another source"), "{m}");
    assert!(files(&dir).is_empty(), "nothing written");

    let not_project = std::env::temp_dir().join("planpaint-analysis-not-a-project");
    let _ = fs::create_dir(&not_project);
    assert!(matches!(
        save_analysis(&not_project, &a, &labels, &regions),
        Err(Error::NotAProject(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn page_comes_from_the_identity() {
    let dir = project("page");
    let (labels, regions) = sample();
    let r = render(source(&dir), 4, f64::from(W), f64::from(H));
    let a = AnalysisIdentity::new(r, "seg/1".into(), "x".into(), vec![]);
    save_analysis(&dir, &a, &labels, &regions).unwrap();
    assert_eq!(load_analysis(&dir, 1).unwrap().page, 4);
    assert_eq!(list_analyses(&dir).unwrap()[0].page, 4);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tampering_is_detected_on_load() {
    let (labels, regions) = sample();

    // 1. Flip one byte of each asset: digest mismatch.
    for ext in ["png", "json"] {
        let dir = project(&format!("tamper-{ext}"));
        save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
        let path = asset(&dir, ext);
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 2;
        bytes[last] ^= 1;
        fs::write(&path, bytes).unwrap();
        let m = invalid_msg(load_analysis(&dir, 1));
        assert!(m.contains("corrupt"), "{ext}: {m}");
        fs::remove_dir_all(&dir).unwrap();
    }

    // 2. Edit the record: count, revision, unknown field, identity prefix.
    let edits: [(&str, &str); 4] = [
        ("\"region_count\": 3", "\"region_count\": 2"),
        ("\"revision\": 1", "\"revision\": 2"),
        ("\"region_count\"", "\"extra\": 1, \"region_count\""),
        ("\"identity\": \"706c", "\"identity\": \"716c"),
    ];
    for (from, to) in edits {
        let dir = project("tamper-record");
        save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
        edit_record(&dir, 1, from, to);
        invalid_msg(load_analysis(&dir, 1));
        fs::remove_dir_all(&dir).unwrap();
    }

    // 3. Versions: newer is reported as such, the obsolete v1 is rejected.
    let dir = project("tamper-version");
    save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
    edit_record(&dir, 1, "\"schema_version\": 2", "\"schema_version\": 3");
    assert!(matches!(
        load_analysis(&dir, 1),
        Err(Error::UnsupportedVersion(3))
    ));
    edit_record(&dir, 1, "\"schema_version\": 3", "\"schema_version\": 1");
    invalid_msg(load_analysis(&dir, 1));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn identity_with_another_canvas_is_rejected() {
    // Re-point the record at a valid identity for a wider page: the region
    // list no longer fits, so loading fails.
    let dir = project("canvas");
    let (labels, regions) = sample();
    let a = identity(&dir, "x");
    save_analysis(&dir, &a, &labels, &regions).unwrap();
    let wider = AnalysisIdentity::new(
        render(source(&dir), 0, f64::from(W + 1), f64::from(H)),
        "seg/1".into(),
        "x".into(),
        vec![],
    );
    // Without updating the digest, the digest check catches it first.
    edit_record(
        &dir,
        1,
        &hex(a.canonical_bytes()),
        &hex(wider.canonical_bytes()),
    );
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("does not match its digest"));
    edit_record(
        &dir,
        1,
        &hex(wider.canonical_bytes()),
        &hex(a.canonical_bytes()),
    );
    swap_identity(&dir, 1, &a, &wider);
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("disagree"));

    // Codex 2B: a huge canvas is refused before any asset is read.
    let huge = AnalysisIdentity::new(
        render(source(&dir), 0, 100_000.0, 100_000.0),
        "seg/1".into(),
        "x".into(),
        vec![],
    );
    swap_identity(&dir, 1, &wider, &huge);
    for (p, _) in files(&dir) {
        if p.parent().unwrap().ends_with("assets") {
            fs::remove_file(p).unwrap();
        }
    }
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("exceeds"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn oversized_files_are_refused_before_reading() {
    let dir = project("oversize");
    let (labels, regions) = sample();
    save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
    let rec = dir.join("analyses/1.json");
    let mut text = fs::read(&rec).unwrap();
    text.resize(17 << 20, b' ');
    fs::write(&rec, text).unwrap();
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("more than"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn label_png_of_another_size_is_rejected() {
    // A valid, correctly addressed PNG of a different size: the identity's
    // dimensions win and the decoder refuses it.
    let dir = project("png-size");
    let (labels, regions) = sample();
    save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
    let old = stem(&asset(&dir, "png"));

    let other = project("png-size-other");
    let big = LabelMap::new(W, H + 1, vec![0; (W * (H + 1)) as usize]).unwrap();
    let big_regions = Regions::new(W, H + 1, Vec::new()).unwrap();
    let big_id = AnalysisIdentity::new(
        render(source(&other), 0, f64::from(W), f64::from(H + 1)),
        "seg/1".into(),
        "x".into(),
        vec![],
    );
    save_analysis(&other, &big_id, &big, &big_regions).unwrap();
    let src = asset(&other, "png");
    fs::copy(&src, dir.join("assets").join(src.file_name().unwrap())).unwrap();
    edit_record(&dir, 1, &old, &stem(&src));
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("recorded size"));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other).unwrap();
}

#[test]
fn valid_but_mismatched_assets_are_rejected() {
    // Both assets are valid and correctly addressed, but belong to different
    // analyses: only the label-map consistency check can catch this.
    let dir = project("mismatch");
    let (labels, regions) = sample();
    save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap();
    let old = stem(&asset(&dir, "json"));

    let other = project("mismatch-other");
    let (shifted, shifted_regions) = sample_shifted(1);
    save_analysis(&other, &identity(&other, "x"), &shifted, &shifted_regions).unwrap();
    let src = asset(&other, "json");
    fs::copy(&src, dir.join("assets").join(src.file_name().unwrap())).unwrap();
    assert_ne!(old, stem(&src));
    edit_record(&dir, 1, &old, &stem(&src));
    assert!(invalid_msg(load_analysis(&dir, 1)).contains("does not match"));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&other).unwrap();
}

#[test]
fn dedupe_verifies_the_existing_revision() {
    let (labels, regions) = sample();

    // Codex 2B: a damaged existing revision is an error, not a silent success.
    let dir = project("dedupe-corrupt");
    let a = identity(&dir, "x");
    save_analysis(&dir, &a, &labels, &regions).unwrap();
    fs::remove_file(asset(&dir, "png")).unwrap();
    assert!(save_analysis(&dir, &a, &labels, &regions).is_err());
    fs::remove_dir_all(&dir).unwrap();

    // Same identity, different results: a conflict, not a dedupe.
    let dir = project("dedupe-conflict");
    let a = identity(&dir, "x");
    save_analysis(&dir, &a, &labels, &regions).unwrap();
    let (shifted, shifted_regions) = sample_shifted(1);
    let m = invalid_msg(save_analysis(&dir, &a, &shifted, &shifted_regions));
    assert!(m.contains("different results"), "{m}");
    assert_eq!(list_analyses(&dir).unwrap().len(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn revision_numbers_are_never_reused() {
    let dir = project("reuse");
    let (labels, regions) = sample();
    let save = |p: &str| save_analysis(&dir, &identity(&dir, p), &labels, &regions);
    assert_eq!(save("a").unwrap(), 1);
    assert_eq!(save("b").unwrap(), 2);
    // Codex 2B: deleting the highest record must not free its number.
    fs::remove_file(dir.join("analyses/2.json")).unwrap();
    assert_eq!(save("c").unwrap(), 3);
    // A counter at u64::MAX overflows with an error instead of wrapping.
    fs::write(dir.join("analyses/counter"), format!("{}\n", u64::MAX)).unwrap();
    assert!(invalid_msg(save("d")).contains("overflow"));
    fs::write(dir.join("analyses/counter"), "12x\n").unwrap();
    assert!(invalid_msg(save("e")).contains("counter"));
    fs::remove_dir_all(&dir).unwrap();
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
        save_analysis(&dir, &identity(&dir, "x"), &labels, &regions).unwrap(),
        1
    );
    assert_eq!(fs::read(dir.join("analyses/01.json")).unwrap(), b"junk");
    assert!(matches!(load_analysis(&dir, 3), Err(Error::Io { .. })));
    fs::remove_dir_all(&dir).unwrap();
}

/// Codex 2C review: a coordinate whose shortest decimal form is not the
/// nearest double under a fast parser still reloads to the exact bits.
#[test]
fn barrier_coordinates_round_trip_exactly() {
    let dir = project("floats");
    let (labels, regions) = sample();
    let x = 7.4399999999999995_f64;
    assert_ne!(x, 7.44);
    let b = Barrier::new(
        Point::new(x, 0.1 + 0.2),
        Point::new(x, 8.0),
        BarrierSource::User,
    )
    .unwrap();
    save_analysis(&dir, &identity_with(&dir, "x", vec![b]), &labels, &regions).unwrap();
    let loaded = load_analysis(&dir, 1).unwrap();
    assert_eq!(loaded.barriers[0].from().x.to_bits(), x.to_bits());
    assert_eq!(
        loaded.barriers[0].from().y.to_bits(),
        (0.1_f64 + 0.2).to_bits()
    );
    fs::remove_dir_all(&dir).unwrap();
}

/// Codex 2C review: analyses copied into a project for another PDF are
/// refused on load (they were already refused on save).
#[test]
fn analysis_of_another_project_is_refused_on_load() {
    let a = project("own");
    let (labels, regions) = sample();
    save_analysis(&a, &identity(&a, "x"), &labels, &regions).unwrap();
    let b = std::env::temp_dir().join(format!(
        "{}-other",
        a.file_name().unwrap().to_string_lossy()
    ));
    planpaint_store_fs::create(&b, "t", b"%PDF-1.7\n%other\n", "t.pdf").unwrap();
    assert_ne!(source(&a), source(&b));
    for sub in ["analyses", "assets"] {
        fs::create_dir_all(b.join(sub)).unwrap();
        for e in fs::read_dir(a.join(sub)).unwrap() {
            let e = e.unwrap();
            fs::copy(e.path(), b.join(sub).join(e.file_name())).unwrap();
        }
    }
    assert!(load_analysis(&a, 1).is_ok(), "negative control");
    assert!(invalid_msg(load_analysis(&b, 1)).contains("another source PDF"));
    fs::remove_dir_all(&a).unwrap();
    fs::remove_dir_all(&b).unwrap();
}

/// Codex 2C review: a parent must really enclose its child. Label 1 is a U
/// open at the top; label 2 sits in the opening, inside the U's bbox, so the
/// bbox rules alone accept the link. Saving and loading must refuse it.
#[test]
fn parent_that_does_not_enclose_is_rejected() {
    let dir = project("open-u");
    let mut data = vec![0u32; (W * H) as usize];
    for y in 2..6 {
        for x in 2..8 {
            let opening = (4..6).contains(&x) && y < 5;
            if !opening {
                data[(y * W + x) as usize] = 1;
            }
        }
    }
    for y in 3..5 {
        for x in 4..6 {
            data[(y * W + x) as usize] = 2;
        }
    }
    let labels = LabelMap::new(W, H, data).unwrap();
    let with_parent = |parent| {
        Regions::new(
            W,
            H,
            vec![
                region(1, 18, [2, 2, 8, 6], None),
                region(2, 4, [4, 3, 6, 5], parent),
            ],
        )
        .unwrap()
    };
    let msg = invalid_msg(save_analysis(
        &dir,
        &identity(&dir, "x"),
        &labels,
        &with_parent(Some(1)),
    ));
    assert!(msg.contains("not enclosed"), "{msg}");
    // Negative control: without the false link the same analysis saves.
    save_analysis(&dir, &identity(&dir, "x"), &labels, &with_parent(None)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
