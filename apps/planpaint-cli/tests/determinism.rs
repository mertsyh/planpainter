//! Task 1.9: determinism. The same PDF, page and render profile must give
//! byte-identical PNG exports across separate projects and separate processes
//! (each CLI call starts its own PDFium worker). Needs PDFium; prints SKIP and
//! passes without `PLANPAINT_PDFIUM_DLL`.
//!
//! Whole and tiled profiles are different render identities (spike 0.4 R4); their
//! pixel difference is measured and printed, not asserted equal.

use std::path::{Path, PathBuf};
use std::process::Command;

fn cli(args: &[&str]) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_planpaint"))
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn pixels(path: &Path) -> Vec<u8> {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    buf
}

fn export(project: &Path, extra: &[&str]) -> PathBuf {
    let p = project.to_str().unwrap();
    let mut args = vec!["export-png", p];
    args.extend_from_slice(extra);
    PathBuf::from(cli(&args)["path"].as_str().unwrap())
}

#[test]
fn exports_are_byte_identical_across_projects_and_processes() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-determinism-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    for name in ["basic-two-rooms", "apartment", "apartment-combined"] {
        let spec = planpaint_testkit::catalog()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap();
        let pdf = work.join(format!("{name}.pdf"));
        std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
        let projects: Vec<PathBuf> = (0..2).map(|i| work.join(format!("{name}-{i}"))).collect();
        for p in &projects {
            cli(&["create", p.to_str().unwrap(), pdf.to_str().unwrap()]);
        }
        for profile in [
            vec!["--dpi", "150", "--out", "whole"],
            vec!["--dpi", "150", "--tile", "256", "--out", "tiled"],
        ] {
            let a = std::fs::read(export(&projects[0], &profile)).unwrap();
            let b = std::fs::read(export(&projects[1], &profile)).unwrap();
            assert_eq!(a, b, "{name} {profile:?}: exports differ between projects");
        }
        let whole = pixels(&projects[0].join("exports/whole.png"));
        let tiled = pixels(&projects[0].join("exports/tiled.png"));
        assert_eq!(whole.len(), tiled.len());
        let diff = whole.iter().zip(&tiled).filter(|(x, y)| x != y).count();
        eprintln!(
            "{name}: whole vs tiled(256) at 150 dpi: {diff} of {} pixels differ",
            whole.len()
        );
    }
    std::fs::remove_dir_all(&work).unwrap();
}
