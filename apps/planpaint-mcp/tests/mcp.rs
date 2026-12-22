//! Task 2.12: the MCP server over stdio. Protocol and scope checks run
//! without PDFium; the workflow test needs `PLANPAINT_PDFIUM_DLL` and prints
//! SKIP without it.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("planpaint-mcp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Sends `lines` to a fresh server and returns its replies by id (plus the
/// ones without an id under `null`).
fn session(root: &Path, lines: &[Value]) -> BTreeMap<String, Value> {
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
        // Raw lines: not JSON, and an array (batch).
        writeln!(stdin, "not json").unwrap();
        writeln!(stdin, "[1, 2]").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut replies = BTreeMap::new();
    let mut anonymous = Vec::new();
    for line in String::from_utf8(out.stdout).unwrap().lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["jsonrpc"], "2.0");
        match &v["id"] {
            Value::Null => anonymous.push(v),
            id => {
                assert!(replies.insert(id.to_string(), v).is_none(), "duplicate id");
            }
        }
    }
    replies.insert("null".into(), Value::Array(anonymous));
    replies
}

fn call(id: u64, tool: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}})
}

/// The structured result of a successful tool call.
fn ok(replies: &BTreeMap<String, Value>, id: u64) -> &Value {
    let r = &replies[&id.to_string()]["result"];
    assert_eq!(r["isError"], false, "call {id}: {r}");
    let text: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, r["structuredContent"]);
    assert_eq!(r["structuredContent"]["contract"], "planpaint.v1");
    &r["structuredContent"]
}

/// The error kind of a failed tool call.
fn failed(replies: &BTreeMap<String, Value>, id: u64) -> String {
    let r = &replies[&id.to_string()]["result"];
    assert_eq!(r["isError"], true, "call {id}: {r}");
    r["structuredContent"]["error"]["kind"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn protocol_and_scope() {
    let work = scratch("protocol");
    let root = work.join("root");
    std::fs::create_dir_all(root.join("not-a-project")).unwrap();
    std::fs::create_dir_all(work.join("outside")).unwrap();
    std::fs::write(root.join("file.txt"), b"x").unwrap();
    // A junction (Windows) or symlink with a plain name that leads outside
    // the root must be refused by the canonical-parent check.
    std::fs::write(work.join("outside/project.json"), b"{}").unwrap();
    #[cfg(windows)]
    let linked = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join("escape"))
        .arg(work.join("outside"))
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(work.join("outside"), root.join("escape")).is_ok();
    assert!(linked, "could not create the escape link");
    // A project directory whose exports/ is a link out of the root (Codex 2E
    // review): refused before any tool touches it.
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(root.join("nested/project.json"), b"{}").unwrap();
    #[cfg(windows)]
    let nested = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join("nested").join("exports"))
        .arg(work.join("outside"))
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let nested =
        std::os::unix::fs::symlink(work.join("outside"), root.join("nested/exports")).is_ok();
    assert!(nested, "could not create the nested link");
    // A root-level alias of a directory inside the root (Codex 2E fix
    // check): refused, so aliases cannot multiply tree scans.
    std::fs::create_dir_all(root.join("plain")).unwrap();
    #[cfg(windows)]
    let alias = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join("alias"))
        .arg(root.join("plain"))
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let alias = std::os::unix::fs::symlink(root.join("plain"), root.join("alias")).is_ok();
    assert!(alias, "could not create the alias");
    let r = session(
        &root,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "test", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list"}),
            call(5, "bogus", json!({})),
            call(6, "list_projects", json!({})),
            call(7, "list_projects", json!({"extra": 1})),
            call(8, "inspect_project", json!({"project": "../outside"})),
            call(9, "inspect_project", json!({"project": "root/../outside"})),
            call(10, "inspect_project", json!({"project": ".."})),
            call(11, "inspect_project", json!({"project": "missing"})),
            call(12, "inspect_project", json!({})),
            call(13, "analyze_page", json!({"project": "x", "dpi": 601})),
            call(
                14,
                "analyze_page",
                json!({"project": "x", "barriers": [[1, 2, 3]]}),
            ),
            call(
                15,
                "list_regions",
                json!({"project": "x", "states": ["room"]}),
            ),
            call(16, "list_regions", json!({"project": "x", "limit": 501})),
            call(17, "get_region_preview", json!({"project": "x"})),
            call(19, "inspect_project", json!({"project": "escape"})),
            json!({"jsonrpc": "2.0", "id": 18, "method": "initialize",
                "params": {"protocolVersion": "1999-01-01"}}),
            call(20, "get_overview", json!({"project": "nested"})),
            call(22, "inspect_project", json!({"project": "alias"})),
            // 2025-03-26 requires batches, which are refused: not negotiated.
            json!({"jsonrpc": "2.0", "id": 21, "method": "initialize",
                "params": {"protocolVersion": "2025-03-26"}}),
        ],
    );
    let init = &r["1"]["result"];
    assert_eq!(init["protocolVersion"], "2025-06-18");
    assert_eq!(init["serverInfo"]["name"], "planpaint");
    assert!(init["capabilities"]["tools"].is_object());
    assert_eq!(
        r["18"]["result"]["protocolVersion"], "2025-06-18",
        "newest supported"
    );
    assert_eq!(r["21"]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(failed(&r, 20), "project", "nested link");
    assert_eq!(failed(&r, 22), "input", "root-level alias");
    assert_eq!(r["2"]["result"], json!({}));
    let names: Vec<&str> = r["3"]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list_projects",
            "inspect_project",
            "analyze_page",
            "list_regions",
            "get_overview",
            "get_region_preview",
            "get_detail_view",
            "paint_solid",
            "paint_material",
            "paint_batch",
            "list_styles",
            "apply_style",
            "check_delivery",
            "protect",
            "undo",
            "redo",
            "get_history",
            "list_materials",
            "get_scale",
            "set_scale",
            "list_shapes",
            "paint_shape_solid",
            "paint_shape_material",
            "protect_shapes",
            "get_painted_preview",
            "export",
            "list_inbox",
            "define_material"
        ]
    );
    assert_eq!(r["4"]["error"]["code"], -32601);
    assert_eq!(r["5"]["error"]["code"], -32602);
    // Directories that are not projects, and files, are not listed.
    assert_eq!(ok(&r, 6)["projects"], json!([]));
    // Scope: separators, dot names and missing projects never reach the
    // engine (no PDFium is configured here, so they would fail as "engine").
    for id in (7..=17).chain([19]) {
        assert_eq!(failed(&r, id), "input", "call {id}");
    }
    // The notification got no reply; the raw lines got parse and batch errors.
    let anonymous = r["null"].as_array().unwrap();
    let codes: Vec<i64> = anonymous
        .iter()
        .map(|v| v["error"]["code"].as_i64().unwrap())
        .collect();
    assert_eq!(codes, [-32700, -32600]);
    assert_eq!(r.len(), 22 + 1);
    std::fs::remove_dir_all(&work).unwrap();
}

#[test]
fn analyze_list_and_preview_workflow() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = scratch("workflow");
    let root = work.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let spec = planpaint_testkit::catalog()
        .into_iter()
        .find(|s| s.name == "basic-two-rooms")
        .unwrap();
    let pdf = work.join("fixture.pdf");
    std::fs::write(&pdf, planpaint_testkit::pdf::write_pdf(&spec.scene)).unwrap();
    {
        let engine = planpaint::Engine::start(None).unwrap();
        engine
            .create_project(&root.join("plan"), &pdf, Some("Two rooms"))
            .unwrap();
    }
    // A user export with the name the CLI would use must survive (ADR 0006).
    let user_export = root.join("plan/exports/analysis-1-overview.png");
    std::fs::write(&user_export, b"user file").unwrap();

    let r = session(
        &root,
        &[
            call(1, "list_projects", json!({})),
            call(2, "inspect_project", json!({"project": "plan"})),
            call(3, "list_regions", json!({"project": "plan"})),
            call(4, "analyze_page", json!({"project": "plan"})),
            call(5, "list_regions", json!({"project": "plan"})),
            call(6, "get_overview", json!({"project": "plan"})),
            call(7, "analyze_page", json!({"project": "plan", "page": 2})),
        ],
    );
    assert_eq!(
        ok(&r, 1)["projects"],
        json!([{"project": "plan", "name": "Two rooms", "revision": 0}])
    );
    assert_eq!(ok(&r, 2)["pages"][0]["page"], 1);
    assert_eq!(failed(&r, 3), "input", "no analysis yet");
    let first = ok(&r, 4);
    assert_eq!(first["revision"], 1);
    assert_eq!(first["page"], 1);
    assert_eq!(
        first["counts"],
        json!({"candidate": 0, "fragment": 0, "merged": 1, "ink": 1})
    );
    assert!(first.get("overview").is_none(), "MCP writes no overview");
    assert_eq!(first["proposals_total"], 1);
    let barrier = first["proposals"][0]["barrier"].clone();
    let listed = ok(&r, 5);
    assert_eq!(listed["total"], 2, "the room and the walls (ink)");
    assert_eq!(listed["regions"][0]["words"], json!(["LEFT", "RIGHT"]));
    assert_eq!(listed["next_offset"], Value::Null);
    let overview = &r["6"]["result"]["content"][1];
    assert_eq!(overview["type"], "image");
    assert!(
        overview["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBORw0KGgo"),
        "PNG signature"
    );
    assert_eq!(std::fs::read(&user_export).unwrap(), b"user file");
    assert_eq!(failed(&r, 7), "input", "page 2 does not exist");

    // Approve the proposal (an agent barrier), then page through the result.
    let r = session(
        &root,
        &[
            call(
                1,
                "analyze_page",
                json!({"project": "plan", "barriers": [barrier]}),
            ),
            call(
                2,
                "list_regions",
                json!({"project": "plan", "states": ["candidate"], "limit": 1}),
            ),
            call(
                3,
                "list_regions",
                json!({"project": "plan", "states": ["candidate"], "limit": 1, "offset": 1}),
            ),
            call(
                4,
                "list_regions",
                json!({"project": "plan", "states": ["fragment"]}),
            ),
            call(5, "list_regions", json!({"project": "plan", "revision": 1})),
            call(
                6,
                "get_region_preview",
                json!({"project": "plan", "region": 99999}),
            ),
        ],
    );
    let second = ok(&r, 1);
    assert_eq!(second["revision"], 2);
    assert_eq!(
        second["counts"],
        json!({"candidate": 2, "fragment": 0, "merged": 0, "ink": 1})
    );
    assert_eq!(second["barriers"], json!([barrier]));
    let page1 = ok(&r, 2);
    assert_eq!(
        (page1["total"].as_u64(), page1["next_offset"].as_u64()),
        (Some(2), Some(1))
    );
    let page2 = ok(&r, 3);
    assert_eq!(page2["next_offset"], Value::Null);
    assert_ne!(page1["regions"][0]["id"], page2["regions"][0]["id"]);
    assert_eq!(ok(&r, 4)["total"], 0);
    assert_eq!(ok(&r, 5)["revision"], 1);
    assert_eq!(failed(&r, 6), "input");

    let id = page2["regions"][0]["id"].as_u64().unwrap();
    let r = session(
        &root,
        &[call(
            1,
            "get_region_preview",
            json!({"project": "plan", "region": id}),
        )],
    );
    let meta = ok(&r, 1);
    assert_eq!(meta["revision"], 2);
    assert!(meta.get("path").is_none(), "previews come from memory");
    assert_eq!(r["1"]["result"]["content"][1]["mimeType"], "image/png");

    // The barrier is stored with agent provenance.
    let record = std::fs::read_to_string(root.join("plan/analyses/2.json")).unwrap();
    assert!(record.contains("\"agent\""), "{record}");
    std::fs::remove_dir_all(&work).unwrap();
}
