//! Task 4.6: the Phase 4 exit criterion. A scripted agent drives one live
//! server session through the sample workflow of docs/MCP.md, choosing each
//! step from the previous replies, without touching pixels or files.
//! Needs `PLANPAINT_PDFIUM_DLL`; prints SKIP without it.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// One live server: each call waits for its reply.
struct Agent {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Agent {
    fn start(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_planpaint-mcp"))
            .args(["--root", root.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut a = Self {
            child,
            stdin,
            stdout,
            next: 1,
        };
        let init = a.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "scripted-agent", "version": "0"}}),
        );
        assert_eq!(init["protocolVersion"], "2025-06-18");
        writeln!(
            a.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        )
        .unwrap();
        a
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id);
        v["result"].clone()
    }

    /// A tool call: `Ok(structured)` or `Err(error kind)`, plus whether an
    /// image came with it.
    fn tool(&mut self, name: &str, arguments: Value) -> (Result<Value, String>, bool) {
        let r = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        let image = r["content"]
            .as_array()
            .is_some_and(|c| c.iter().any(|p| p["type"] == "image"));
        let s = r["structuredContent"].clone();
        assert_eq!(s["contract"], "planpaint.v1", "{name}: {r}");
        if r["isError"] == true {
            (Err(s["error"]["kind"].as_str().unwrap().to_string()), image)
        } else {
            (Ok(s), image)
        }
    }

    fn ok(&mut self, name: &str, arguments: Value) -> Value {
        match self.tool(name, arguments.clone()).0 {
            Ok(v) => v,
            Err(kind) => panic!("{name} {arguments}: {kind}"),
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn agent_colours_a_plan_end_to_end() {
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_none() {
        eprintln!("SKIP: PLANPAINT_PDFIUM_DLL is unset");
        return;
    }
    let work = std::env::temp_dir().join(format!("planpaint-mcp-workflow-{}", std::process::id()));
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
    // The user creates the project (MCP cannot import PDFs) and drops a
    // texture into its inbox, as an agent with web tools would.
    let dir = root.join("apartment");
    planpaint::Engine::start(None)
        .unwrap()
        .create_project(&dir, &pdf, Some("Apartment"))
        .unwrap();
    std::fs::create_dir_all(dir.join("inbox")).unwrap();
    let tile = planpaint::Rgb8::new(
        8,
        8,
        (0..64)
            .map(|i| {
                if (i / 8 + i % 8) % 2 == 0 {
                    [235, 215, 185]
                } else {
                    [215, 190, 155]
                }
            })
            .collect(),
    )
    .unwrap();
    let png = planpaint::Preview {
        revision: 0,
        image: tile,
        dpi: 72.0,
    }
    .png()
    .unwrap();
    std::fs::write(dir.join("inbox/oak.png"), png).unwrap();

    let mut agent = Agent::start(&root);
    let p = json!("apartment");

    // 1. Find the project.
    let projects = agent.ok("list_projects", json!({}));
    assert_eq!(projects["projects"][0]["project"], "apartment");
    let info = agent.ok("inspect_project", json!({"project": p}));
    assert_eq!(info["pages"].as_array().unwrap().len(), 1);

    // 2. Analyse and look.
    agent.ok("analyze_page", json!({"project": p}));
    let (overview, image) = agent.tool("get_overview", json!({"project": p}));
    assert!(overview.is_ok() && image);
    let regions = agent.ok(
        "list_regions",
        json!({"project": p, "states": ["candidate", "merged", "fragment"], "limit": 500}),
    );
    let list = regions["regions"].as_array().unwrap();
    let mut rooms: Vec<&Value> = list
        .iter()
        .filter(|r| r["state"] == "candidate" && r["parent"].is_null())
        .collect();
    rooms.sort_by(|a, b| {
        b["area_pt2"]
            .as_f64()
            .unwrap()
            .total_cmp(&a["area_pt2"].as_f64().unwrap())
    });
    assert!(rooms.len() >= 3, "{} candidate rooms", rooms.len());
    let id = |r: &Value| r["id"].as_u64().unwrap();
    let (living, second, third) = (id(rooms[0]), id(rooms[1]), id(rooms[2]));
    let unsure = list.iter().find(|r| r["state"] != "candidate").map(id);
    // A close-up shows every region with its own id, children included.
    let living_box = rooms[0]["bbox_pt"].clone();
    let (detail, image) = agent.tool("get_detail_view", json!({"project": p, "bbox": living_box}));
    let detail = detail.unwrap();
    assert!(image);
    assert!(detail["px_per_pt"].as_f64().unwrap() > 0.0, "{detail}");
    let (bad, _) = agent.tool(
        "get_detail_view",
        json!({"project": p, "bbox": [10, 10, 5, 20]}),
    );
    assert_eq!(bad.unwrap_err(), "input");
    let (preview, image) = agent.tool(
        "get_region_preview",
        json!({"project": p, "region": living}),
    );
    assert!(preview.is_ok() && image);

    // 3. Scale from the page (the fixture is drawn at 1:50).
    agent.ok(
        "set_scale",
        json!({"project": p, "ratio": 50, "source": "detected"}),
    );
    assert_eq!(
        agent.ok("get_scale", json!({"project": p}))["scale"]["denominator"],
        50.0
    );

    // 4. A texture from the inbox, with its provenance.
    let inbox = agent.ok("list_inbox", json!({"project": p}));
    let file = inbox["files"][0]["file"].clone();
    agent.ok(
        "define_material",
        json!({"project": p, "file": file, "id": "oak", "category": "wood",
            "tile_size_m": [0.4, 0.4], "origin_url": "https://example.org/oak", "license": "CC0-1.0"}),
    );

    // 5. Protect one room, then paint in one batch at a known revision. An
    //    unknown region is refused and nothing is recorded.
    agent.ok("protect", json!({"project": p, "regions": [third]}));
    let rev = agent.ok("get_history", json!({"project": p}))["revision"].clone();
    if let Some(u) = unsure {
        let (r, _) = agent.tool(
            "paint_batch",
            json!({"project": p, "expected_revision": rev, "paints": [
                {"type": "solid", "regions": [living], "color": "#E8C9A0"},
                {"type": "solid", "regions": [u + 1_000_000], "color": "#E8C9A0"}]}),
        );
        assert_eq!(r.unwrap_err(), "input");
    }
    let batch = agent.ok(
        "paint_batch",
        json!({"project": p, "expected_revision": rev, "paints": [
            {"type": "solid", "regions": [living], "color": "#E8C9A0"},
            {"type": "material", "regions": [second], "material": "oak", "rotation_degrees": 45},
            {"type": "solid", "regions": [third], "color": "#A8C8E8"}]}),
    );
    assert_eq!(batch["paints"].as_array().unwrap().len(), 3);

    // A style profile planned in one call (task Q3): nothing recorded.
    let styles = agent.ok("list_styles", json!({"project": p}));
    assert_eq!(styles["profiles"][0]["id"], "style-3");
    let plan = agent.ok(
        "apply_style",
        json!({"project": p, "dry_run": true, "kinds": {"wall": null},
            "regions": {living.to_string(): "table"}, "materials": {"Wood068": "oak"}}),
    );
    assert_eq!(plan["dry_run"], true);
    let table = plan["paints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["surface"] == "table")
        .unwrap();
    assert_eq!(table["material"], "oak");
    assert_eq!(table["regions"], json!([living]));
    assert_eq!(
        agent.ok("get_history", json!({"project": p}))["revision"],
        batch["revision"]
    );
    let (bad, _) = agent.tool(
        "apply_style",
        json!({"project": p, "dry_run": true, "regions": {"x": "table"}}),
    );
    assert_eq!(bad.unwrap_err(), "input");

    // 6. Check the result before exporting.
    let (preview, image) = agent.tool("get_painted_preview", json!({"project": p}));
    let preview = preview.unwrap();
    assert!(image);
    let q = &preview["quality"];
    assert_eq!(q["safe"], true, "{q}");
    assert_eq!(q["changed_outside_paint"], 0);
    let legend = preview["legend"].as_array().unwrap();
    assert_eq!(legend.len(), 3);
    assert_eq!(
        legend[2]["visible_pixels"], 0,
        "the protected room stays unpainted"
    );
    assert!(legend[0]["visible_pixels"].as_u64().unwrap() > 10_000);

    // A darker try is undone (each batch item undoes on its own).
    let dark = agent.ok(
        "paint_solid",
        json!({"project": p, "regions": [living], "color": "#303030"}),
    );
    let (preview, _) = agent.tool("get_painted_preview", json!({"project": p}));
    let q = preview.unwrap()["quality"].clone();
    assert_eq!(q["safe"], false, "lines hidden by a dark paint: {q}");
    let undone = agent.ok("undo", json!({"project": p}));
    assert_ne!(undone["head"], dark["op"]);
    // A whole batch is undone and redone with one call each.
    let undone = agent.ok("undo", json!({"project": p, "count": 3}));
    assert_eq!(undone["count"], 3);
    let (preview, _) = agent.tool("get_painted_preview", json!({"project": p}));
    assert!(preview.unwrap()["legend"].as_array().unwrap().is_empty());
    let redone = agent.ok("redo", json!({"project": p, "count": 3}));
    assert_eq!(redone["count"], 3);
    let (preview, _) = agent.tool("get_painted_preview", json!({"project": p}));
    assert_eq!(preview.unwrap()["legend"].as_array().unwrap().len(), 3);

    // 7. Export: the vector PDF and a PNG; exports never carry labels.
    let out = agent.ok(
        "export",
        json!({"project": p, "stem": "apartment", "format": "pdf"}),
    );
    assert_eq!(out["aligned"], true);
    assert_eq!(out["path"], "exports/apartment.pdf");
    let (labelled, _) = agent.tool(
        "export",
        json!({"project": p, "stem": "apartment-numbered",
            "layers": ["drawing", "solid", "material", "annotations"]}),
    );
    assert_eq!(labelled.unwrap_err(), "input");
    let sheet = agent.ok("export", json!({"project": p, "stem": "apartment"}));
    assert_eq!(sheet["quality"]["safe"], true);
    let (again, _) = agent.tool(
        "export",
        json!({"project": p, "stem": "apartment", "format": "pdf"}),
    );
    assert_eq!(again.unwrap_err(), "conflict");
    // ink is an accepted argument (DESKTOP_GUI_PLAN G0): original keeps the pens.
    let original = agent.ok(
        "export",
        json!({"project": p, "stem": "apartment-pens", "format": "pdf", "ink": "original"}),
    );
    assert_eq!(original["aligned"], true);
    let (bad, _) = agent.tool(
        "export",
        json!({"project": p, "stem": "apartment-bad", "format": "pdf", "ink": "blue"}),
    );
    assert_eq!(bad.unwrap_err(), "input");
    drop(agent);

    // The source is untouched and a byte prefix of the export.
    assert!(
        std::fs::read(dir.join("exports/apartment.pdf"))
            .unwrap()
            .starts_with(&source)
    );
    assert_eq!(
        std::fs::read(dir.join("source/original.pdf")).unwrap(),
        source
    );
    if let Some(keep) = std::env::var_os("PLANPAINT_KEEP_EXPORTS") {
        let keep = std::path::PathBuf::from(keep);
        std::fs::copy(dir.join("exports/apartment.png"), keep.join("agent.png")).unwrap();
    }
    std::fs::remove_dir_all(&work).unwrap();
}
