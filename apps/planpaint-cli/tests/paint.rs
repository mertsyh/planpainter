//! Task 3.11: the painting workflow through the CLI — analyze, scale,
//! material, paint, history, undo/redo, export (PNG, TIFF, PDF), all with
//! `--json`. Needs PDFium; prints SKIP and passes without it.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

/// Runs a command that must succeed and returns its JSON.
fn ok(args: &[&str]) -> Value {
    let out = cli(args);
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    json(&out)
}

/// Runs a command that must fail and returns its error kind.
fn fails(args: &[&str]) -> String {
    let out = cli(args);
    assert!(!out.status.success(), "{args:?} succeeded");
    json(&out)["error"]["kind"].as_str().unwrap().to_string()
}

/// 8 x 8 two-colour texture.
fn texture(work: &Path) -> PathBuf {
    let path = work.join("tex.png");
    let file = std::fs::File::create(&path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 8, 8);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (0..64)
        .flat_map(|i| {
            if (i % 8 + i / 8) % 2 == 0 {
                [190, 140, 90]
            } else {
                [230, 200, 160]
            }
        })
        .collect();
    enc.write_header().unwrap().write_image_data(&data).unwrap();
    path
}

#[test]
fn usage_errors_of_painting_commands() {
    assert_eq!(fails(&["paint", "x", "--json"]), "usage");
    assert_eq!(
        fails(&["paint", "x", "--region", "1", "--json"]),
        "usage",
        "needs --color or --material"
    );
    assert_eq!(
        fails(&["paint", "x", "--region", "1", "--color", "red", "--json"]),
        "usage"
    );
    assert_eq!(
        fails(&[
            "paint", "x", "--region", "1", "--color", "#FF0000", "--blend", "normal", "--json"
        ]),
        "usage"
    );
    for bad in ["1", "a,b", "1,2,3", "inf,0"] {
        assert_eq!(
            fails(&[
                "paint",
                "x",
                "--region",
                "1",
                "--material",
                "m",
                "--offset",
                bad,
                "--json"
            ]),
            "usage",
            "--offset {bad}"
        );
    }
    assert_eq!(
        fails(&[
            "paint", "x", "--region", "1", "--color", "#FF0000", "--offset", "0.1,0", "--json"
        ]),
        "usage",
        "--offset needs a material"
    );
    assert_eq!(
        fails(&["export", "x", "--format", "gif", "--json"]),
        "usage"
    );
    assert_eq!(
        fails(&["export", "x", "--format", "pdf", "--page", "2", "--json"]),
        "usage"
    );
    assert_eq!(
        fails(&["export", "x", "--format", "pdf", "--page", "1", "--json"]),
        "usage"
    );
    assert_eq!(
        fails(&["export", "x", "--layers", "ink", "--json"]),
        "usage"
    );
    assert_eq!(
        fails(&[
            "scale",
            "x",
            "--calibrate",
            "1,2,3",
            "--length-m",
            "1",
            "--json"
        ]),
        "usage"
    );
}

#[test]
fn paint_history_undo_redo_export() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-cli-paint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment")
        .unwrap();
    let source = planpaint_testkit::pdf::write_pdf(&spec.scene);
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, &source).unwrap();
    let proj = work.join("project");
    let p = proj.to_str().unwrap();
    ok(&["create", p, pdf.to_str().unwrap(), "--json"]);

    // Nothing painted yet.
    assert_eq!(fails(&["undo", p, "--json"]), "input");
    assert_eq!(fails(&["export", p, "--format", "pdf", "--json"]), "input");

    let a = ok(&["analyze", p, "--json"]);
    let mut rooms: Vec<(f64, u64)> = a["regions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["parent"].is_null() && r["state"] != "fragment")
        .map(|r| (r["area_pt2"].as_f64().unwrap(), r["id"].as_u64().unwrap()))
        .collect();
    rooms.sort_by(|x, y| y.0.total_cmp(&x.0));
    let (r1, r2) = (rooms[0].1.to_string(), rooms[1].1.to_string());

    let painted = ok(&["paint", p, "--region", &r1, "--color", "#E0B080", "--json"]);
    assert!(painted["pixels"].as_u64().unwrap() > 10_000);
    let rev = painted["project_revision"].as_u64().unwrap();

    // A material needs a scale; a stale revision is a conflict.
    let tex = texture(&work);
    ok(&[
        "material",
        p,
        "--id",
        "tiles",
        "--texture",
        tex.to_str().unwrap(),
        "--tile-m",
        "0.4,0.4",
        "--json",
    ]);
    assert_eq!(
        fails(&["paint", p, "--region", &r2, "--material", "tiles", "--json"]),
        "input"
    );
    assert_eq!(
        fails(&[
            "scale",
            p,
            "--ratio",
            "50",
            "--expect-revision",
            &rev.to_string(),
            "--json"
        ]),
        "conflict"
    );
    let s = ok(&[
        "scale", p, "--ratio", "50", "--source", "declared", "--json",
    ]);
    assert_eq!(s["denominator"], 50.0);
    assert_eq!(ok(&["scale", p, "--json"])["scale"]["source"], "declared");
    let m = ok(&[
        "paint",
        p,
        "--region",
        &r2,
        "--material",
        "tiles",
        "--rotation",
        "45",
        "--offset",
        "0.15,-0.05",
        "--opacity",
        "0.8",
        "--json",
    ]);
    let materials = ok(&["material", p, "--json"]);
    assert_eq!(materials["materials"][0]["id"], "tiles");

    // History lists all four operations, all active.
    let h = ok(&["history", p, "--json"]);
    let ops = h["operations"].as_array().unwrap();
    let kinds: Vec<&str> = ops.iter().map(|o| o["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "paint_solid",
            "define_material",
            "set_scale",
            "paint_material"
        ]
    );
    assert!(ops.iter().all(|o| o["active"] == true));
    assert_eq!(h["head"], m["op"]);
    assert!(ops[3]["summary"].as_str().unwrap().contains("45 deg"));

    // Undo the material paint, then redo it.
    let u = ok(&["undo", p, "--json"]);
    assert_eq!(u["head"], ops[2]["op"]);
    let h = ok(&["history", p, "--json"]);
    assert_eq!(h["operations"][3]["active"], false);
    assert_eq!(h["redo"], m["op"]);
    let r = ok(&["redo", p, "--json"]);
    assert_eq!(r["head"], m["op"]);
    assert_eq!(fails(&["redo", p, "--json"]), "input");

    // PNG with annotations, TIFF, PDF.
    let png = ok(&[
        "export",
        p,
        "--layers",
        "drawing,solid,material,annotations",
        "--out",
        "annotated",
        "--json",
    ]);
    assert!(png["path"].as_str().unwrap().ends_with("annotated.png"));
    assert_eq!(png["legend"].as_array().unwrap().len(), 2);
    assert_eq!(png["quality"]["safe"], true);
    assert_eq!(png["quality"]["changed_outside_paint"], 0);
    let tiff = ok(&["export", p, "--format", "tiff", "--json"]);
    let tiff_path = tiff["path"].as_str().unwrap();
    assert!(tiff_path.ends_with(".tiff"), "{tiff_path}");
    assert!(std::fs::read(tiff_path).unwrap().starts_with(b"II*\0"));
    let out = ok(&["export", p, "--format", "pdf", "--json"]);
    assert_eq!(out["aligned"], true);
    assert_eq!(out["pages"][0]["fills"], 1);
    assert_eq!(out["pages"][0]["images"], 1);
    let written = std::fs::read(out["path"].as_str().unwrap()).unwrap();
    assert!(written.starts_with(&source));

    // Protection hides the solid paint; lifting it brings it back.
    let pr = ok(&["protect", p, "--region", &r1, "--json"]);
    assert!(pr["pixels"].as_u64().unwrap() > 0);
    let shown = ok(&["export", p, "--out", "protected", "--json"]);
    assert_eq!(shown["legend"][0]["visible_pixels"], 0);
    ok(&["unprotect", p, "--region", &r1, "--json"]);
    let shown = ok(&["export", p, "--out", "unprotected", "--json"]);
    assert!(shown["legend"][0]["visible_pixels"].as_u64().unwrap() > 0);

    // Human-readable output.
    let text = cli(&["history", p]);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("paint_material"), "{text}");
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        std::fs::copy(
            png["path"].as_str().unwrap(),
            PathBuf::from(keep).join("cli-annotated.png"),
        )
        .unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
}
