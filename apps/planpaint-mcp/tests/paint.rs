//! Task 4.1: painting tools over MCP. Needs `PLANPAINT_PDFIUM_DLL`; prints
//! SKIP without it.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn session(root: &Path, lines: &[Value]) -> BTreeMap<u64, Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_planpaint-mcp"))
        .args(["--root", root.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            writeln!(stdin, "{l}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            (v["id"].as_u64().unwrap(), v["result"].clone())
        })
        .collect()
}

fn call(id: u64, tool: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}})
}

fn ok(r: &BTreeMap<u64, Value>, id: u64) -> &Value {
    assert_eq!(r[&id]["isError"], false, "call {id}: {}", r[&id]);
    &r[&id]["structuredContent"]
}

fn failed(r: &BTreeMap<u64, Value>, id: u64) -> &str {
    assert_eq!(r[&id]["isError"], true, "call {id}: {}", r[&id]);
    r[&id]["structuredContent"]["error"]["kind"]
        .as_str()
        .unwrap()
}

#[test]
fn tools_are_listed_with_strict_schemas() {
    let root =
        std::env::temp_dir().join(format!("planpaint-mcp-paint-list-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let r = session(
        &root,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            call(
                2,
                "paint_solid",
                json!({"project": "x", "regions": [1], "color": "red"}),
            ),
            call(
                3,
                "paint_solid",
                json!({"project": "x", "regions": [], "color": "#FF0000"}),
            ),
            call(4, "export", json!({"project": "x", "stem": "../escape"})),
            call(
                5,
                "export",
                json!({"project": "x", "stem": "a", "format": "pdf", "page": 1}),
            ),
            call(
                6,
                "set_scale",
                json!({"project": "x", "ratio": 50, "source": "declared"}),
            ),
            call(
                7,
                "paint_solid",
                json!({"project": "x", "regions": [1], "color": "#FF0000", "extra": 1}),
            ),
        ],
    );
    let names: Vec<&str> = r[&1]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for t in [
        "paint_solid",
        "paint_material",
        "paint_batch",
        "undo",
        "redo",
        "get_history",
        "list_materials",
        "get_scale",
        "set_scale",
        "get_painted_preview",
        "export",
    ] {
        assert!(names.contains(&t), "{t} missing from {names:?}");
    }
    assert!(names.contains(&"protect"));
    assert!(
        !names.contains(&"approve_regions"),
        "approval is the user's"
    );
    assert!(
        !names.contains(&"unprotect"),
        "lifting protection is the user's"
    );
    for t in r[&1]["tools"].as_array().unwrap() {
        assert_eq!(
            t["inputSchema"]["additionalProperties"], false,
            "{}",
            t["name"]
        );
    }
    for id in 2..=7 {
        assert_eq!(failed(&r, id), "input", "call {id}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn agent_paints_previews_exports_and_undoes() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-mcp-paint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let root = work.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "apartment")
        .unwrap();
    let source = planpaint_testkit::pdf::write_pdf(&spec.scene);
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, &source).unwrap();
    let dir = root.join("plan");
    planpaint::Engine::start(None)
        .unwrap()
        .create_project(&dir, &pdf, None)
        .unwrap();
    // The user defines a material (agents cannot import textures yet).
    let tex = work.join("tex.png");
    let img = planpaint::Rgb8::new(
        8,
        8,
        (0..64)
            .map(|i| {
                if i % 2 == 0 {
                    [200, 170, 130]
                } else {
                    [230, 210, 180]
                }
            })
            .collect(),
    )
    .unwrap();
    std::fs::write(
        &tex,
        planpaint::Preview {
            revision: 0,
            image: img,
            dpi: 72.0,
        }
        .png()
        .unwrap(),
    )
    .unwrap();
    planpaint::define_material(
        &dir,
        planpaint::Actor::User,
        &tex,
        planpaint::MaterialRequest {
            id: "oak".into(),
            category: "wood".into(),
            tile_size_m: [0.5, 0.5],
            origin_url: None,
            license: None,
            defaults: planpaint::PatternSettings::default(),
        },
        None,
    )
    .unwrap();

    let r = session(
        &root,
        &[
            call(1, "analyze_page", json!({"project": "plan"})),
            call(
                2,
                "list_regions",
                json!({"project": "plan", "states": ["candidate"]}),
            ),
            call(
                3,
                "list_regions",
                json!({"project": "plan", "states": ["fragment", "merged"]}),
            ),
            call(4, "get_history", json!({"project": "plan"})),
        ],
    );
    ok(&r, 1);
    let mut rooms: Vec<(f64, u64)> = ok(&r, 2)["regions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["parent"].is_null())
        .map(|g| (g["area_pt2"].as_f64().unwrap(), g["id"].as_u64().unwrap()))
        .collect();
    rooms.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (a, b) = (rooms[0].1, rooms[1].1);
    let unapproved = ok(&r, 3)["regions"][0]["id"].as_u64().unwrap();
    let rev = ok(&r, 4)["revision"].as_u64().unwrap();

    let r = session(
        &root,
        &[
            call(
                1,
                "paint_solid",
                json!({"project": "plan", "regions": [a],
                "color": "#E0B080", "expected_revision": rev}),
            ),
            call(
                2,
                "paint_solid",
                json!({"project": "plan", "regions": [999_999],
                "color": "#E0B080"}),
            ),
            call(
                3,
                "paint_material",
                json!({"project": "plan", "regions": [b], "material": "oak"}),
            ),
            call(
                4,
                "set_scale",
                json!({"project": "plan", "ratio": 50, "expected_revision": rev}),
            ),
            call(
                5,
                "set_scale",
                json!({"project": "plan", "ratio": 50, "source": "detected"}),
            ),
            call(6, "get_scale", json!({"project": "plan"})),
            call(
                7,
                "paint_material",
                json!({"project": "plan", "regions": [b], "material": "oak",
                "rotation_degrees": 30, "opacity": 0.8}),
            ),
            call(8, "list_materials", json!({"project": "plan"})),
            call(9, "get_painted_preview", json!({"project": "plan"})),
            call(10, "export", json!({"project": "plan", "stem": "agent"})),
            call(11, "export", json!({"project": "plan", "stem": "agent"})),
            call(
                12,
                "export",
                json!({"project": "plan", "stem": "agent", "format": "pdf"}),
            ),
            call(13, "undo", json!({"project": "plan"})),
            call(14, "get_history", json!({"project": "plan"})),
            call(15, "redo", json!({"project": "plan"})),
            call(
                16,
                "paint_batch",
                json!({"project": "plan", "paints": [
                {"type": "solid", "regions": [a], "color": "#C0D0E0"},
                {"type": "solid", "regions": [999_999], "color": "#C0D0E0"}]}),
            ),
            call(
                17,
                "paint_batch",
                json!({"project": "plan", "expected_revision": rev + 5, "paints": [
                {"type": "solid", "regions": [b], "color": "#C0D0E0", "opacity": 0.5},
                {"type": "material", "regions": [a], "material": "oak", "rotation_degrees": 10}]}),
            ),
            call(18, "get_history", json!({"project": "plan"})),
            call(
                20,
                "protect",
                json!({"project": "plan", "regions": [unapproved]}),
            ),
            call(21, "get_history", json!({"project": "plan"})),
            call(
                22,
                "paint_solid",
                json!({"project": "plan", "regions": [unapproved], "color": "#E0B080"}),
            ),
            call(
                19,
                "paint_batch",
                json!({"project": "plan", "paints": [
                {"type": "solid", "regions": [a], "color": "#C0D0E0", "expected_revision": 1}]}),
            ),
        ],
    );
    let p = ok(&r, 1);
    assert!(p["pixels"].as_u64().unwrap() > 10_000);
    assert_eq!(p["revision"], rev + 1);
    assert_eq!(failed(&r, 2), "input", "unknown region");
    assert_eq!(failed(&r, 3), "input", "no scale yet");
    assert_eq!(failed(&r, 4), "conflict", "stale expected_revision");
    assert_eq!(ok(&r, 6)["scale"]["source"], "detected");
    let m = ok(&r, 7)["op"].clone();
    assert_eq!(ok(&r, 8)["materials"][0]["id"], "oak");

    let preview = &r[&9];
    assert_eq!(preview["isError"], false, "{preview}");
    assert_eq!(preview["content"][1]["type"], "image");
    let v = &preview["structuredContent"];
    assert!(
        v["width"]
            .as_u64()
            .unwrap()
            .max(v["height"].as_u64().unwrap())
            <= 1600
    );
    assert_eq!(v["legend"].as_array().unwrap().len(), 2);
    assert_eq!(
        v["layers"]["annotations"], false,
        "the preview shows the export"
    );
    assert_eq!(v["quality"]["safe"], true, "{}", v["quality"]);

    let png = ok(&r, 10);
    assert_eq!(png["path"], "exports/agent.png");
    assert_eq!(png["quality"]["changed_outside_paint"], 0);
    assert_eq!(failed(&r, 11), "conflict", "never replaces a file");
    let out = ok(&r, 12);
    assert_eq!(out["path"], "exports/agent.pdf");
    assert_eq!(out["aligned"], true);
    assert!(
        std::fs::read(dir.join("exports/agent.pdf"))
            .unwrap()
            .starts_with(&source)
    );
    // No absolute paths in results (ADR 0006).
    for id in [10, 12] {
        assert!(
            !r[&id]
                .to_string()
                .contains(&*root.to_string_lossy().replace('\\', "\\\\"))
        );
    }

    let h = ok(&r, 14);
    let ops = h["operations"].as_array().unwrap();
    assert!(
        ops.iter()
            .all(|o| o["actor"] == "agent" || o["type"] == "define_material")
    );
    assert_eq!(h["redo"], m);
    assert_eq!(ok(&r, 15)["head"], m);

    // Batches: one refused item records nothing; otherwise one revision.
    assert_eq!(failed(&r, 16), "input");
    let msg = r[&16]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(msg.starts_with("paint 2:"), "{msg}");
    let b2 = ok(&r, 17);
    assert_eq!(b2["revision"], rev + 6);
    assert_eq!(b2["paints"].as_array().unwrap().len(), 2);
    let h = ok(&r, 18);
    let ops = h["operations"].as_array().unwrap();
    assert_eq!(
        ops.len(),
        6,
        "define, paint, scale, material, two batch items"
    );
    assert_eq!(ops[4]["type"], "paint_solid");
    assert_eq!(ops[5]["type"], "paint_material");
    assert_eq!(ops[5]["parent"], ops[4]["op"]);
    assert_eq!(failed(&r, 19), "input", "no expected_revision per item");
    assert!(
        ok(&r, 20)["pixels"].as_u64().unwrap() > 0,
        "agents may protect any region"
    );
    assert_eq!(ok(&r, 21)["operations"][6]["type"], "protect");
    // Agents paint fragment and merged regions too (D-024 amendment).
    ok(&r, 22);
    std::fs::remove_dir_all(&work).unwrap();
}
