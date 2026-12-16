//! End-to-end CLI test on a testkit fixture. Needs PDFium (`PLANPAINT_PDFIUM_DLL`);
//! prints SKIP and passes without it, like the adapter tests.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("planpaint-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_planpaint"))
        .args(args)
        .output()
        .unwrap()
}

fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "not JSON: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn png_size(path: &Path) -> (u32, u32) {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let r = dec.read_info().unwrap();
    (r.info().width, r.info().height)
}

#[test]
fn usage_errors_need_no_engine() {
    let out = cli(&["bogus"]);
    assert_eq!(out.status.code(), Some(2));
    let out = cli(&["bogus", "--json"]);
    assert_eq!(json(&out)["error"]["kind"], "usage");
    assert_eq!(cli(&["--help"]).status.code(), Some(0));
    assert_eq!(
        cli(&["export-png", "x", "--page", "0"]).status.code(),
        Some(2)
    );
}

#[test]
fn create_inspect_render_export_round_trip() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = scratch("e2e");
    std::fs::create_dir_all(&work).unwrap();
    // A rotated, cropped, UserUnit fixture exercises the whole geometry path.
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment-combined")
        .unwrap();
    let pdf = work.join("fixture.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let proj = work.join("project");
    let p = proj.to_str().unwrap();

    let out = cli(&[
        "create",
        p,
        pdf.to_str().unwrap(),
        "--name",
        "Fixture",
        "--json",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let created = json(&out);
    assert_eq!(created["pages"].as_array().unwrap().len(), 1);

    let info = json(&cli(&["inspect", p, "--json"]));
    assert_eq!(info, created);
    let page = &info["pages"][0];
    let (w, h) = (spec.scene.page.width_pt, spec.scene.page.height_pt);
    assert!((page["size_pt"][0].as_f64().unwrap() - w).abs() < 1e-3);
    assert!((page["size_pt"][1].as_f64().unwrap() - h).abs() < 1e-3);

    // Canvas = round(size · dpi / 72) (ADR 0001).
    let expect = (
        (w * 100.0 / 72.0).round() as u32,
        (h * 100.0 / 72.0).round() as u32,
    );
    let out = json(&cli(&["export-png", p, "--dpi", "100", "--json"]));
    let png = PathBuf::from(out["path"].as_str().unwrap());
    assert_eq!(png_size(&png), expect);
    let first = std::fs::read(&png).unwrap();

    // Second export comes from the cache: same bytes, still one cache entry.
    json(&cli(&["export-png", p, "--dpi", "100", "--json"]));
    assert_eq!(std::fs::read(&png).unwrap(), first);
    assert_eq!(
        std::fs::read_dir(proj.join("cache/renders"))
            .unwrap()
            .count(),
        1
    );

    // Tiled at another dpi: a new cache identity.
    let out = json(&cli(&[
        "export-png",
        p,
        "--dpi",
        "150",
        "--tile",
        "256",
        "--out",
        "tiled",
        "--json",
    ]));
    assert!(out["path"].as_str().unwrap().ends_with("tiled.png"));
    assert_eq!(
        std::fs::read_dir(proj.join("cache/renders"))
            .unwrap()
            .count(),
        2
    );

    let out = cli(&["render", p, "--page", "2", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        json(&out)["error"]["message"],
        "page 2 does not exist; the document has 1 page(s)"
    );

    let out = cli(&["create", p, pdf.to_str().unwrap(), "--json"]);
    assert_eq!(json(&out)["error"]["kind"], "project");

    std::fs::write(proj.join("source/original.pdf"), b"tampered").unwrap();
    let out = cli(&["inspect", p, "--json"]);
    assert_eq!(json(&out)["error"]["kind"], "project");

    let not_pdf = work.join("not.pdf");
    std::fs::write(&not_pdf, b"hello").unwrap();
    let out = cli(&[
        "create",
        work.join("p2").to_str().unwrap(),
        not_pdf.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(json(&out)["error"]["kind"], "pdf");
    assert!(
        !work.join("p2").exists(),
        "a failed import must not leave a project"
    );

    std::fs::remove_dir_all(&work).unwrap();
}
