//! Task 4.3: agents import textures from the project's inbox/ folder only.
//! Needs `PLANPAINT_PDFIUM_DLL` to create the project; prints SKIP without.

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

fn png() -> Vec<u8> {
    let img = planpaint::Rgb8::new(4, 4, vec![[180, 140, 100]; 16]).unwrap();
    planpaint::Preview {
        revision: 0,
        image: img,
        dpi: 72.0,
    }
    .png()
    .unwrap()
}

#[test]
fn agent_imports_textures_from_the_inbox_only() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-mcp-inbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let root = work.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "basic-two-rooms")
        .unwrap();
    let pdf = work.join("plan.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    let dir = root.join("plan");
    planpaint::Engine::start(None)
        .unwrap()
        .create_project(&dir, &pdf, None)
        .unwrap();

    // No inbox yet: an empty list, not an error.
    let r = session(&root, &[call(1, "list_inbox", json!({"project": "plan"}))]);
    assert_eq!(ok(&r, 1)["files"], json!([]));

    std::fs::create_dir_all(dir.join("inbox")).unwrap();
    std::fs::write(dir.join("inbox/oak.png"), png()).unwrap();
    std::fs::write(dir.join("inbox/notes.txt"), b"not a texture").unwrap();
    std::fs::write(work.join("outside.png"), png()).unwrap();
    let tile = json!([0.5, 0.5]);
    let r = session(
        &root,
        &[
            call(1, "list_inbox", json!({"project": "plan"})),
            call(
                2,
                "define_material",
                json!({"project": "plan", "file": "../../outside.png", "id": "x", "tile_size_m": tile}),
            ),
            call(
                3,
                "define_material",
                json!({"project": "plan", "file": "missing.png", "id": "x", "tile_size_m": tile}),
            ),
            call(
                4,
                "define_material",
                json!({"project": "plan", "file": "notes.txt", "id": "x", "tile_size_m": tile}),
            ),
            call(
                5,
                "define_material",
                json!({"project": "plan", "file": "oak.png", "id": "x", "tile_size_m": [0.5]}),
            ),
            call(
                6,
                "define_material",
                json!({"project": "plan", "file": "oak.png", "id": "oak",
                "category": "wood", "tile_size_m": tile,
                "origin_url": "https://example.org/oak", "license": "CC0-1.0"}),
            ),
            call(7, "list_materials", json!({"project": "plan"})),
            call(8, "get_history", json!({"project": "plan"})),
        ],
    );
    assert_eq!(
        ok(&r, 1)["files"],
        json!([{"file": "oak.png", "bytes": png().len()}])
    );
    for id in 2..=5 {
        assert_eq!(failed(&r, id), "input", "call {id}");
    }
    let m = ok(&r, 6);
    assert_eq!(
        (
            m["id"].as_str(),
            m["source"].as_str(),
            m["license"].as_str()
        ),
        (Some("oak"), Some("agent"), Some("CC0-1.0"))
    );
    assert_eq!(m["origin_url"], "https://example.org/oak");
    assert_eq!(ok(&r, 7)["materials"][0]["id"], "oak");
    assert_eq!(ok(&r, 8)["operations"][0]["actor"], "agent");
    assert!(dir.join("inbox/oak.png").exists(), "the inbox file stays");

    // A linked inbox is refused with the rest of the project (ADR 0006).
    std::fs::remove_dir_all(dir.join("inbox")).unwrap();
    std::fs::create_dir_all(work.join("elsewhere")).unwrap();
    std::fs::write(work.join("elsewhere/oak.png"), png()).unwrap();
    let st = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("inbox"))
        .arg(work.join("elsewhere"))
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "{}",
        String::from_utf8_lossy(&st.stderr)
    );
    let r = session(
        &root,
        &[call(
            1,
            "define_material",
            json!({"project": "plan", "file": "oak.png", "id": "oak2", "tile_size_m": tile}),
        )],
    );
    assert_ne!(r[&1]["isError"], false);
    std::fs::remove_dir(dir.join("inbox")).unwrap();
    std::fs::remove_dir_all(&work).unwrap();
}
