//! Task 2.10: `analyze` and `regions` end to end on basic-two-rooms. Needs
//! PDFium (`PLANPAINT_PDFIUM_DLL`); prints SKIP and passes without it.

use serde_json::Value;
use std::path::PathBuf;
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

fn ok(args: &[&str]) -> Value {
    let out = cli(args);
    let v = json(&out);
    assert!(out.status.success(), "{args:?}: {v}");
    v
}

fn states(report: &Value) -> Vec<&str> {
    report["regions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["state"].as_str().unwrap())
        .collect()
}

#[test]
fn usage_errors() {
    for args in [
        &["analyze", "x", "--dpi", "150.5"][..],
        &["analyze", "x", "--barrier", "1,2,3"],
        &["analyze", "x", "--barrier", "1,2,3,a"],
        &["analyze", "x", "--page", "0"],
        &["regions", "x", "--revision", "-1"],
        &["regions", "x", "--preview", "a"],
        &["regions", "x", "--bogus", "1"],
    ] {
        let out = cli(&[args, &["--json"]].concat());
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(json(&out)["error"]["kind"], "usage", "{args:?}");
    }
}

#[test]
fn analyze_approve_and_list() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-cli-analyze-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "basic-two-rooms")
        .unwrap();
    let pdf = work.join("fixture.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let proj = work.join("project");
    let p = proj.to_str().unwrap();
    ok(&["create", p, pdf.to_str().unwrap(), "--json"]);

    // No analysis yet.
    let out = cli(&["regions", p, "--json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&out)["error"]["kind"], "input");

    // 1. The two rooms are one merged region with both words and one
    //    proposal across the opening.
    let first = ok(&["analyze", p, "--json"]);
    assert_eq!(first["revision"], 1);
    assert_eq!(first["page"], 1, "1-based like the command line");
    assert_eq!(first["dpi"], 150.0);
    assert_eq!(
        states(&first),
        ["merged", "ink"],
        "the walls are one ink region"
    );
    assert_eq!(
        first["regions"][0]["words"],
        serde_json::json!(["LEFT", "RIGHT"])
    );
    let proposals = first["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1);
    let barrier: Vec<f64> = proposals[0]["barrier"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let opening = spec.scene.openings[0].polygon.bounds();
    assert!(barrier[0] > opening.min_x - 6.0 && barrier[0] < opening.max_x + 6.0);
    let overview = PathBuf::from(first["overview"].as_str().unwrap());
    assert!(
        overview.ends_with("exports/analysis-1-overview.png")
            || overview.ends_with("exports\\analysis-1-overview.png")
    );
    assert!(overview.is_file());

    // The same analysis again keeps its revision.
    assert_eq!(ok(&["analyze", p, "--json"])["revision"], 1);

    // 2. Approving the proposal: a new revision with two candidate rooms,
    //    one word each, and no proposals.
    let arg = barrier
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let second = ok(&["analyze", p, "--barrier", &arg, "--json"]);
    assert_eq!(second["revision"], 2);
    assert_eq!(states(&second), ["candidate", "candidate", "ink"]);
    assert_eq!(second["proposals"], serde_json::json!([]));
    assert_eq!(second["barriers"], serde_json::json!([barrier]));
    let words: Vec<&Value> = second["regions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["words"])
        .collect();
    assert_eq!(
        words,
        [
            &serde_json::json!(["LEFT"]),
            &serde_json::json!(["RIGHT"]),
            &serde_json::json!([])
        ]
    );

    // The same barrier reversed and given twice is the same analysis, and
    // reports the same canonical geometry (Codex 2E review).
    let reversed = [barrier[2], barrier[3], barrier[0], barrier[1]]
        .iter()
        .map(f64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let again = ok(&[
        "analyze",
        p,
        "--barrier",
        &reversed,
        "--barrier",
        &arg,
        "--json",
    ]);
    assert_eq!(again, second);

    // 3. `regions` reproduces each stored analysis exactly (without the
    //    overview path) and defaults to the latest.
    let mut expect = first.clone();
    expect.as_object_mut().unwrap().remove("overview");
    assert_eq!(ok(&["regions", p, "--revision", "1", "--json"]), expect);
    let mut expect = second.clone();
    expect.as_object_mut().unwrap().remove("overview");
    assert_eq!(ok(&["regions", p, "--json"]), expect);

    // 4. Region previews; unknown ids and revisions are input errors.
    let id = second["regions"][1]["id"].as_u64().unwrap().to_string();
    let out = ok(&["regions", p, "--preview", &id, "--json"]);
    assert!(PathBuf::from(out["path"].as_str().unwrap()).is_file());
    for args in [
        &["regions", p, "--preview", "99999", "--json"][..],
        &["regions", p, "--revision", "9", "--json"],
    ] {
        let out = cli(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_ne!(json(&out)["error"]["kind"], "usage", "{args:?}");
    }
    let out = cli(&["regions", p, "--preview", "99999", "--json"]);
    assert_eq!(json(&out)["error"]["kind"], "input");

    // Text output names the proposal as a ready-to-use option.
    let out = cli(&["regions", p, "--revision", "1"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("proposal in region") && text.contains("--barrier "),
        "{text}"
    );

    std::fs::remove_dir_all(&work).unwrap();
}
