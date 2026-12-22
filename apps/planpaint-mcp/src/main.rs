//! `planpaint-mcp`: the thin MCP slice (task 2.12, D-025, ADR 0006).
//!
//! A synchronous MCP server over stdio: newline-delimited JSON-RPC 2.0 with
//! `initialize`, `ping`, `tools/list` and `tools/call`. It works only
//! inside the root given with `--root`. Tools name projects by plain
//! directory names directly under that root and report project-relative
//! paths. Pages are 1-based, as in the CLI. Depends only on the facade
//! (ADR 0005).

use planpaint::{
    AnalysisReport, BarrierSource, DEFAULT_BUDGET_BYTES, Engine, ErrorKind, Preview, RegionKind,
    RegionState,
};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

mod inbox;
mod paint;

/// Tool contract version, in every tool result.
const CONTRACT: &str = "planpaint.v1";
/// Supported MCP protocol versions, newest first.
// 2025-03-26 is left out: it requires JSON-RPC batches, which this server
// does not accept (Codex 2E review).
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2024-11-05"];
/// Longest accepted request line.
const MAX_LINE: usize = 1 << 20;
/// Highest analysis dpi over MCP (bounds memory per call).
const MAX_DPI: u64 = 600;
const MAX_BARRIERS: usize = 1000;
const DEFAULT_LIMIT: u64 = 100;
const MAX_LIMIT: u64 = 500;
const MAX_PROPOSALS: usize = 500;
const MAX_PROJECTS: usize = 1000;
const MAX_NAME: usize = 100;

const USAGE: &str = "\
usage: planpaint-mcp [--root <projects-dir>] [--pdfium <pdfium.dll>]

Serves MCP over stdio. Projects are directories directly under the root
(create them with `planpaint create`). Without --root, defaults to
~/PlanPaint (created if missing). PDFium comes from --pdfium or
PLANPAINT_PDFIUM_DLL and is started on the first tool that needs it.";

/// A failed tool call, reported to the client as `isError` with this kind.
#[derive(Debug)]
struct ToolError {
    kind: &'static str,
    message: String,
}

fn input(message: impl Into<String>) -> ToolError {
    ToolError {
        kind: "input",
        message: message.into(),
    }
}

impl From<planpaint::Error> for ToolError {
    fn from(e: planpaint::Error) -> Self {
        let kind = match e.kind {
            ErrorKind::Engine => "engine",
            ErrorKind::Pdf => "pdf",
            ErrorKind::Project => "project",
            ErrorKind::Input => "input",
            ErrorKind::Io => "io",
            ErrorKind::Conflict => "conflict",
            ErrorKind::Approval => "approval",
            ErrorKind::Cancelled => "cancelled",
        };
        let message = match e.page_out_of_range {
            Some((page, count)) => format!(
                "page {} does not exist; the document has {count} page(s)",
                page + 1
            ),
            None => e.message,
        };
        Self { kind, message }
    }
}

type ToolResult = Result<(Value, Option<Vec<u8>>), ToolError>;

/// A plain project name (ADR 0006): ASCII letters, digits, `-`, `_` and
/// `.`, not starting with a dot, at most 100 characters.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= c.len() {
                out.push(char::from(T[(n >> shift) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Arguments of one tool call, with strict key checking.
struct Args<'a>(&'a serde_json::Map<String, Value>);

impl<'a> Args<'a> {
    fn new(v: &'a Value, allowed: &[&str]) -> Result<Self, ToolError> {
        let map = v
            .as_object()
            .ok_or_else(|| input("arguments must be an object"))?;
        if let Some(k) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(input(format!("unknown argument {k:?}")));
        }
        Ok(Self(map))
    }

    fn uint(
        &self,
        key: &str,
        default: Option<u64>,
        min: u64,
        max: u64,
    ) -> Result<Option<u64>, ToolError> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => match v.as_u64() {
                Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
                _ => Err(input(format!("{key} must be an integer in {min}..={max}"))),
            },
        }
    }

    fn project(&self) -> Result<&'a str, ToolError> {
        self.0
            .get("project")
            .and_then(Value::as_str)
            .ok_or_else(|| input("project (a project directory name) is required"))
    }
}

struct Server {
    root: PathBuf,
    pdfium: Option<PathBuf>,
    engine: Option<Engine>,
}

impl Server {
    fn engine(&mut self) -> Result<&Engine, ToolError> {
        if self.engine.is_none() {
            self.engine = Some(Engine::start(self.pdfium.clone())?);
        }
        Ok(self.engine.as_ref().expect("just started"))
    }

    /// The project directory for a name: canonical and directly under the
    /// root, so names cannot escape it, and free of links (ADR 0006).
    fn dir(&self, name: &str) -> Result<PathBuf, ToolError> {
        let dir = self.locate(name)?;
        // The whole tree, for the one project a tool works on.
        planpaint::check_project_links(&dir)?;
        Ok(dir)
    }

    /// The project directory without scanning its tree: canonical, directly
    /// under the root, and not itself a link (no aliases of other projects).
    fn locate(&self, name: &str) -> Result<PathBuf, ToolError> {
        if !valid_name(name) {
            return Err(input(format!(
                "invalid project name {name:?}: use a plain directory name under the root"
            )));
        }
        let dir = self
            .root
            .join(name)
            .canonicalize()
            .map_err(|_| input(format!("no project {name:?} under the root")))?;
        if dir.parent() != Some(self.root.as_path())
            || !dir.is_dir()
            || planpaint::is_link(&self.root.join(name))
        {
            return Err(input(format!("project {name:?} is outside the root")));
        }
        Ok(dir)
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Option<ToolResult> {
        Some(match tool {
            "list_projects" => self.list_projects(arguments),
            "inspect_project" => self.inspect_project(arguments),
            "analyze_page" => self.analyze_page(arguments),
            "list_regions" => self.list_regions(arguments),
            "get_overview" => self.get_overview(arguments),
            "get_region_preview" => self.get_region_preview(arguments),
            "get_detail_view" => self.get_detail_view(arguments),
            "paint_solid" => self.paint_solid(arguments),
            "paint_material" => self.paint_material(arguments),
            "paint_shape_solid" => self.paint_shape_solid(arguments),
            "paint_shape_material" => self.paint_shape_material(arguments),
            "paint_batch" => self.paint_batch(arguments),
            "list_shapes" => self.list_shapes(arguments),
            "protect_shapes" => self.protect_shapes(arguments),
            "list_styles" => self.list_styles(arguments),
            "apply_style" => self.apply_style(arguments),
            "check_delivery" => self.check_delivery(arguments),
            "protect" => self.protect(arguments),
            "list_inbox" => self.list_inbox(arguments),
            "define_material" => self.define_material(arguments),
            "undo" => self.undo_redo(arguments, false),
            "redo" => self.undo_redo(arguments, true),
            "get_history" => self.get_history(arguments),
            "list_materials" => self.list_materials(arguments),
            "get_scale" => self.get_scale(arguments),
            "set_scale" => self.set_scale(arguments),
            "get_painted_preview" => self.get_painted_preview(arguments),
            "export" => self.export(arguments),
            _ => return None,
        })
    }

    fn list_projects(&mut self, arguments: &Value) -> ToolResult {
        Args::new(arguments, &[])?;
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .map_err(|e| ToolError {
                kind: "io",
                message: e.to_string(),
            })?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| valid_name(n))
            .collect();
        names.sort();
        let mut projects = Vec::new();
        let mut truncated = false;
        for name in names {
            // Listing reads manifests only, so it does not scan project trees
            // (Codex 2E fix check); a linked manifest is skipped.
            let Ok(dir) = self.locate(&name) else {
                continue;
            };
            if planpaint::is_link(&dir.join("project.json")) {
                continue;
            }
            if let Ok(p) = planpaint::open_project(&dir) {
                if projects.len() == MAX_PROJECTS {
                    truncated = true;
                    break;
                }
                projects.push(json!({"project": name, "name": p.name, "revision": p.revision}));
            }
        }
        Ok((
            json!({"contract": CONTRACT, "projects": projects, "truncated": truncated}),
            None,
        ))
    }

    fn inspect_project(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project"])?;
        let name = args.project()?;
        let dir = self.dir(name)?;
        let info = self.engine()?.inspect(&dir)?;
        let pages: Vec<Value> = info
            .pages
            .iter()
            .map(|p| {
                json!({"page": p.index + 1, "size_pt": p.size_pt,
                    "rotation_degrees": p.rotation_degrees, "user_unit": p.user_unit,
                    "error": p.error})
            })
            .collect();
        Ok((
            json!({"contract": CONTRACT, "project": name, "name": info.name,
                "revision": info.revision, "source_sha256": info.source_sha256,
                "source_bytes": info.source_bytes, "original_name": info.original_name,
                "pages": pages}),
            None,
        ))
    }

    fn analyze_page(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &["project", "page", "dpi", "barriers", "min_area_pt2"],
        )?;
        let name = args.project()?;
        let page = args
            .uint("page", Some(1), 1, u64::from(u32::MAX))?
            .unwrap_or(1);
        let dpi = args.uint("dpi", Some(150), 1, MAX_DPI)?.unwrap_or(150);
        let range = planpaint::MIN_AREA_PT2_RANGE;
        let min_area = args
            .uint(
                "min_area_pt2",
                None,
                u64::from(*range.start()),
                u64::from(*range.end()),
            )?
            .map(|a| a as u32);
        let barriers = match args.0.get("barriers") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(list)) if list.len() <= MAX_BARRIERS => list
                .iter()
                .map(|b| {
                    let v: Option<Vec<f64>> = b
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_f64).collect());
                    match v {
                        Some(v) if v.len() == 4 && b.as_array().is_some_and(|a| a.len() == 4) => {
                            Ok([v[0], v[1], v[2], v[3]])
                        }
                        _ => Err(input(
                            "each barrier must be [x0, y0, x1, y1] in page points",
                        )),
                    }
                })
                .collect::<Result<_, _>>()?,
            _ => {
                return Err(input(format!(
                    "barriers must be an array of at most {MAX_BARRIERS} lines"
                )));
            }
        };
        let dir = self.dir(name)?;
        let analysis = self.engine()?.analyze_with(
            &dir,
            page as usize - 1,
            dpi as u32,
            &barriers,
            BarrierSource::Agent,
            min_area,
            DEFAULT_BUDGET_BYTES,
        )?;
        // The overview is not written: MCP never replaces files in exports/
        // (ADR 0006); get_overview returns it from memory.
        let report = &analysis.report;
        let mut v = header(name, report);
        let o = v.as_object_mut().expect("header is an object");
        proposals_into(o, report);
        o.insert(
            "next".into(),
            json!("list_regions for the region table; get_overview for the annotated image"),
        );
        Ok((v, None))
    }

    fn list_regions(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &["project", "revision", "states", "kinds", "offset", "limit"],
        )?;
        let name = args.project()?;
        let revision = args.uint("revision", None, 1, u64::MAX)?;
        let offset = args.uint("offset", Some(0), 0, u64::MAX)?.unwrap_or(0);
        let limit = args
            .uint("limit", Some(DEFAULT_LIMIT), 1, MAX_LIMIT)?
            .unwrap_or(DEFAULT_LIMIT);
        let states: Vec<RegionState> = match args.0.get("states") {
            None | Some(Value::Null) => vec![
                RegionState::Candidate,
                RegionState::Fragment,
                RegionState::Merged,
                RegionState::Ink,
            ],
            Some(Value::Array(list)) => list
                .iter()
                .map(|s| match s.as_str() {
                    Some("candidate") => Ok(RegionState::Candidate),
                    Some("fragment") => Ok(RegionState::Fragment),
                    Some("merged") => Ok(RegionState::Merged),
                    Some("ink") => Ok(RegionState::Ink),
                    _ => Err(input("states may hold candidate, fragment, merged and ink")),
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(input("states must be an array")),
        };
        let kinds: Vec<RegionKind> = match args.0.get("kinds") {
            None | Some(Value::Null) => RegionKind::ALL.to_vec(),
            Some(Value::Array(list)) => list
                .iter()
                .map(|s| {
                    RegionKind::ALL
                        .into_iter()
                        .find(|k| s.as_str() == Some(k.name()))
                        .ok_or_else(|| {
                            input("kinds may hold room, stair, furniture, strip, wall and symbol")
                        })
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(input("kinds must be an array")),
        };
        let dir = self.dir(name)?;
        let report = self.engine()?.regions(&dir, revision)?;
        let matching: Vec<_> = report
            .regions
            .iter()
            .filter(|r| states.contains(&r.state) && kinds.contains(&r.kind))
            .collect();
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(matching.len());
        let end = start.saturating_add(limit as usize).min(matching.len());
        let mut v = header(name, &report);
        let o = v.as_object_mut().expect("header is an object");
        o.insert("total".into(), json!(matching.len()));
        o.insert("offset".into(), json!(start));
        o.insert("regions".into(), json!(matching[start..end]));
        o.insert(
            "next_offset".into(),
            if end < matching.len() {
                json!(end)
            } else {
                Value::Null
            },
        );
        let shapes = planpaint::shapes(&dir, None).unwrap_or_default();
        if !shapes.is_empty() {
            o.insert("shapes".into(), json!(shapes));
        }
        proposals_into(o, &report);
        Ok((v, None))
    }

    fn get_overview(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "revision"])?;
        let name = args.project()?;
        let revision = args.uint("revision", None, 1, u64::MAX)?;
        let dir = self.dir(name)?;
        let preview = self
            .engine()?
            .overview(&dir, revision, DEFAULT_BUDGET_BYTES)?;
        image(&preview, json!({"contract": CONTRACT, "project": name}))
    }

    fn get_region_preview(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "revision", "region"])?;
        let name = args.project()?;
        let revision = args.uint("revision", None, 1, u64::MAX)?;
        let region = args
            .uint("region", None, 1, u64::from(u32::MAX))?
            .ok_or_else(|| input("region (an id from list_regions) is required"))?;
        let dir = self.dir(name)?;
        let preview =
            self.engine()?
                .region_preview(&dir, revision, region as u32, DEFAULT_BUDGET_BYTES)?;
        image(
            &preview,
            json!({"contract": CONTRACT, "project": name, "region": region}),
        )
    }
}

impl Server {
    fn get_detail_view(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "revision", "bbox"])?;
        let name = args.project()?;
        let revision = args.uint("revision", None, 1, u64::MAX)?;
        let err = || input("bbox must be [x0, y0, x1, y1] in page points");
        let list = args
            .0
            .get("bbox")
            .and_then(Value::as_array)
            .ok_or_else(err)?;
        let bbox: Vec<f64> = list
            .iter()
            .map(Value::as_f64)
            .collect::<Option<_>>()
            .ok_or_else(err)?;
        let bbox: [f64; 4] = bbox.try_into().map_err(|_| err())?;
        let dir = self.dir(name)?;
        let (preview, shown) =
            self.engine()?
                .detail_view(&dir, revision, bbox, DEFAULT_BUDGET_BYTES)?;
        let px_per_pt = preview.dpi / 72.0;
        image(
            &preview,
            json!({"contract": CONTRACT, "project": name, "bbox": shown, "px_per_pt": px_per_pt}),
        )
    }
}

/// A preview returned from memory: nothing is written (ADR 0006).
fn image(preview: &Preview, mut meta: Value) -> ToolResult {
    let bytes = preview.png()?;
    meta.as_object_mut()
        .expect("meta is an object")
        .insert("revision".into(), json!(preview.revision));
    Ok((meta, Some(bytes)))
}

fn header(project: &str, r: &AnalysisReport) -> Value {
    let count = |s| r.regions.iter().filter(|f| f.state == s).count();
    json!({
        "contract": CONTRACT,
        "project": project,
        "revision": r.revision,
        "page": r.page + 1,
        "dpi": r.dpi,
        "width": r.width,
        "height": r.height,
        "algorithm": r.algorithm,
        "parameters": r.parameters,
        "assessment": r.assessment,
        "barriers": r.barriers,
        "counts": {
            "candidate": count(RegionState::Candidate),
            "fragment": count(RegionState::Fragment),
            "merged": count(RegionState::Merged),
            "ink": count(RegionState::Ink),
        },
        "kinds": RegionKind::ALL
            .iter()
            .map(|&k| {
                (
                    k.name().to_owned(),
                    json!(r.regions.iter().filter(|f| f.kind == k).count()),
                )
            })
            .collect::<serde_json::Map<String, Value>>(),
    })
}

fn proposals_into(o: &mut serde_json::Map<String, Value>, r: &AnalysisReport) {
    let shown = r.proposals.len().min(MAX_PROPOSALS);
    o.insert("proposals".into(), json!(r.proposals[..shown]));
    o.insert("proposals_total".into(), json!(r.proposals.len()));
}

fn tools() -> Value {
    let project = json!({"type": "string", "description": "Project directory name under the server root (see list_projects)."});
    let revision = json!({"type": "integer", "minimum": 1, "description": "Analysis revision; default: the latest."});
    let mut all = analysis_tools(&project, &revision);
    if let Some(list) = all.as_array_mut() {
        list.extend(paint::tools(&project));
        list.extend(inbox::tools(&project));
    }
    all
}

fn analysis_tools(project: &Value, revision: &Value) -> Value {
    json!([
        {
            "name": "list_projects",
            "description": "List the PlanPaint projects under the server root.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "inspect_project",
            "description": "Verify a project's source PDF and list its pages (1-based) with their size in points.",
            "inputSchema": {"type": "object", "properties": {"project": project},
                "required": ["project"], "additionalProperties": false}
        },
        {
            "name": "analyze_page",
            "description": "Segment a page into regions and store the analysis as a new revision (an identical analysis keeps its revision). Returns region counts and gap proposals. To approve a proposal, call again with its barrier added to barriers.",
            "inputSchema": {"type": "object", "properties": {
                "project": project,
                "page": {"type": "integer", "minimum": 1, "default": 1},
                "dpi": {"type": "integer", "minimum": 1, "maximum": MAX_DPI, "default": 150},
                "min_area_pt2": {"type": "integer", "minimum": 4, "maximum": 10000, "default": 20,
                    "description": "Smallest enclosed shape kept as a region, in square points. Lower it (for example 20) when stair treads, chairs or fixtures are missing from get_detail_view; smaller shapes are left unpainted."},
                "barriers": {"type": "array", "maxItems": MAX_BARRIERS,
                    "description": "Lines [x0, y0, x1, y1] in page points that close openings.",
                    "items": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4}}
            }, "required": ["project"], "additionalProperties": false}
        },
        {
            "name": "list_regions",
            "description": "Page through the regions of an analysis: id, state, kind (room, stair, furniture, strip, wall, symbol: a hint), parent (children are furniture, fixtures, stair treads and other shapes drawn inside a region), area, bbox and anchor in page points, words, proposals. States are hints from the segmenter; you decide what each region is. Also lists manual shapes (rectangles and polygons) when any exist.",
            "inputSchema": {"type": "object", "properties": {
                "project": project,
                "revision": revision,
                "states": {"type": "array", "items": {"enum": ["candidate", "fragment", "merged", "ink"]},
                    "default": ["candidate", "fragment", "merged", "ink"]},
                "kinds": {"type": "array", "items": {"enum": ["room", "stair", "furniture", "strip", "wall", "symbol"]},
                    "default": ["room", "stair", "furniture", "strip", "wall", "symbol"]},
                "offset": {"type": "integer", "minimum": 0, "default": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": DEFAULT_LIMIT}
            }, "required": ["project"], "additionalProperties": false}
        },
        {
            "name": "get_overview",
            "description": "The annotated overview image of an analysis: regions tinted, ids at their anchors, fragments grey, proposals red. At most 1600 px.",
            "inputSchema": {"type": "object", "properties": {"project": project, "revision": revision},
                "required": ["project"], "additionalProperties": false}
        },
        {
            "name": "get_region_preview",
            "description": "One region with its descendants, cropped and highlighted. At most 512 px.",
            "inputSchema": {"type": "object", "properties": {
                "project": project, "revision": revision,
                "region": {"type": "integer", "minimum": 1}
            }, "required": ["project", "region"], "additionalProperties": false}
        },
        {
            "name": "get_detail_view",
            "description": "A close-up of part of the page: every region inside bbox, including children (chairs, tables, fixtures) and fragments (stair treads, door-swing slivers), gets its own tint and id. Use it to see what each small region is before deciding how to paint it. Small boxes are enlarged up to 4x; at most 1600 px.",
            "inputSchema": {"type": "object", "properties": {
                "project": project, "revision": revision,
                "bbox": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4,
                    "description": "[x0, y0, x1, y1] in page points (origin top-left, y down)."}
            }, "required": ["project", "bbox"], "additionalProperties": false}
        }
    ])
}

/// How an agent should work with PlanPaint (D-024 amendment, 2026-12-18).
const INSTRUCTIONS: &str = "PlanPaint finds the enclosed shapes of architectural plan PDFs and paints them. You are the designer: look at the plan, decide what every region is (room, terrace, stair, landing, door swing, furniture, fixture, planter, shaft) and paint the whole plan consistently, as you would in an image editor. Region states (candidate, fragment, merged, ink) and kinds (room, stair, furniture, strip, wall, symbol) are only hints from the segmenter; you may paint any region. Use the kinds to be consistent: every stair one light grey, every wall 48,48,48, every piece of furniture its own material, no room left white. An ink region is thick drawing ink, not free space: cut walls with their hatch and columns (paint them 48,48,48; the hatch stays visible), but also dense symbols such as planters, bar posts or people figures, which you usually leave alone. Workflow: list_projects; analyze_page; get_overview for the whole page, then get_detail_view on each part to read the ids of small regions (stair treads, chairs, tables, counters, fixtures); the default min_area_pt2 of 20 makes stools and stair treads regions; list_regions for areas and parents. Paint floors and stairs together with their fragments so a space reads as one surface; a stair is painted as a whole, tread by tread. Furniture and fixtures are children of the floor they stand on: paint them deliberately (exclude them with children to keep them white, or give them their own colour). paint_batch paints many targets in one revision; undo with count reverses a whole batch. apply_style paints a whole plan in a style profile in one call (list_styles shows the surfaces): rooms, stairs and walls by kind, and the furniture, strips and special rooms you assign region by region (floor-hall, floor-wc, table, chair, counter, shelf, sanitary, glazing, ...); textures are shown in the profile's tone, wood along each table's long side, and a texture not yet defined is painted flat and listed as missing, so define it (ids marble019, wood068, ...) and apply again. Check its unassigned list: no furniture left white by accident. Before export, run check_delivery: it lists unpainted rooms, stairs, walls and furniture and stairs painted in more than one fill; fix them until ok is true. Hollow double-line walls and glazing lines are strip regions: assign them wall-interior or glazing. Lift shafts and cars are dark grey (lift-shaft, lift-car) or unpainted, never wood; WC pans and basins are sanitary (near white) even when they are ink regions. Materials need set_scale; to add one, save a texture into the project's inbox/ with your own tools, then define_material. Check get_painted_preview's quality report, then export. Style (docs/PAINTING_STYLE.md): the user's instructions, approved references and the project's last approved palette come first; otherwise use Style 3, a coloured presentation with photo textures at real scale (greyscale only when the user chooses it). Style 3 targets (sRGB): terraces, corridors and halls light marble in an 80 x 80 cm checker of 232,232,229 and 211,211,208; closed rooms marble 222,222,219 (60 cm); WC marble 214,214,212 in 30 cm tiles; kitchens 208,208,205 in 30 cm tiles; service rooms concrete 176-182; tables light oak 150,133,108; bar bodies and counters warm oak 186,166,134; shelves and dark benches dark wood 84,74,60; stone counter tops 240,240,238; chairs dark navy 52,56,64; interior walls 52,54,54; columns and concrete walls 48,48,48 with the hatch visible (their ink regions); exterior walls and parapets 69,69,69; lift cars and shafts dark grey 96,99,101; glazing light blue 200,216,226 at 85 % opacity; sanitary fixtures stay white. Every stair (treads, landings, side strips) is one flat light grey 226,227,226. A door swing takes the floor of the room it opens into: analyze_page closes every doorway whose swing and leaf are drawn along the wall line, so the swing already belongs to that room; for an opening without a drawn door pass a barrier yourself. Keep the texture colour (do not convert textures to grey), use CC0 sources such as ambientCG and record origin_url and license. Dark fills hide lines under them by design; check that the lines of floors stay readable. Deliverables are PlanPaint's own exports only. Never add text, titles, labels, legends, scale bars, logos or extra sheets to a drawing, and never make your own copy or presentation of the plan with other tools: the drawing stays exactly as drawn, only painted. Pass expected_revision on writes. Coordinates are page points (origin top-left of the crop box, y down). Accept a gap proposal by passing its barrier back to analyze_page. Protected regions are the user's and are never painted.";

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// Handles one request line; `None` for notifications.
fn handle(server: &mut Server, line: &[u8]) -> Option<Value> {
    let Ok(msg) = serde_json::from_slice::<Value>(line) else {
        return Some(rpc_error(Value::Null, -32700, "parse error"));
    };
    let Some(obj) = msg.as_object() else {
        return Some(rpc_error(
            Value::Null,
            -32600,
            "invalid request (batches are not supported)",
        ));
    };
    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        // A response from the client, or garbage: nothing to answer.
        return id.map(|id| rpc_error(id, -32600, "invalid request"));
    };
    let id = id?; // Notifications (initialized, cancelled) need no answer.
    let params = obj.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            let version = requested
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "planpaint", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(id, -32602, "tools/call needs a tool name"));
            };
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match server.call(name, &arguments) {
                None => return Some(rpc_error(id, -32602, format!("unknown tool {name:?}"))),
                Some(Ok((value, png))) => {
                    let mut content = vec![json!({"type": "text", "text": value.to_string()})];
                    if let Some(bytes) = png {
                        content.push(json!({"type": "image", "mimeType": "image/png", "data": base64(&bytes)}));
                    }
                    json!({"content": content, "structuredContent": value, "isError": false})
                }
                Some(Err(e)) => {
                    let value = json!({"contract": CONTRACT, "error": {"kind": e.kind, "message": e.message}});
                    json!({"content": [{"type": "text", "text": value.to_string()}],
                        "structuredContent": value, "isError": true})
                }
            }
        }
        other => return Some(rpc_error(id, -32601, format!("method {other:?} not found"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Reads one line of at most `MAX_LINE` bytes. `Ok(None)` at end of input;
/// `Ok(Some(None))` for an over-long line, which is skipped.
fn read_line(input: &mut impl BufRead) -> std::io::Result<Option<Option<Vec<u8>>>> {
    let mut buf = Vec::new();
    let n = input
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_LINE && buf.last() != Some(&b'\n') {
        // Discard the rest of the line.
        let mut rest = Vec::new();
        loop {
            rest.clear();
            let n = input.by_ref().take(1 << 16).read_until(b'\n', &mut rest)?;
            if n == 0 || rest.last() == Some(&b'\n') {
                break;
            }
        }
        return Ok(Some(None));
    }
    Ok(Some(Some(buf)))
}

fn main() -> ExitCode {
    let mut raw = std::env::args().skip(1);
    let (mut root, mut pdfium) = (None, None);
    while let Some(a) = raw.next() {
        match a.as_str() {
            "--root" => root = raw.next().map(PathBuf::from),
            "--pdfium" => pdfium = raw.next().map(PathBuf::from),
            "--help" | "-h" => {
                eprintln!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unexpected argument {other:?}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let root = match root {
        Some(r) => r,
        None => {
            let home = std::env::var("USERPROFILE")
                .or_else(|_| std::env::var("HOME"))
                .unwrap_or_else(|_| ".".into());
            PathBuf::from(home).join("PlanPaint")
        }
    };
    if !root.is_dir() {
        if let Err(e) = std::fs::create_dir_all(&root) {
            eprintln!("cannot create root {}: {e}", root.display());
            return ExitCode::from(2);
        }
    }
    let root = match root.canonicalize() {
        Ok(r) if r.is_dir() => r,
        _ => {
            eprintln!("--root {} is not a directory", root.display());
            return ExitCode::from(2);
        }
    };
    eprintln!("planpaint-mcp: serving {} over stdio", root.display());
    let mut server = Server {
        root,
        pdfium,
        engine: None,
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout().lock();
    loop {
        let reply = match read_line(&mut input) {
            Ok(None) => return ExitCode::SUCCESS,
            Ok(Some(None)) => Some(rpc_error(Value::Null, -32600, "request line too long")),
            Ok(Some(Some(line))) => {
                if line.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                handle(&mut server, &line)
            }
            Err(e) => {
                eprintln!("planpaint-mcp: stdin: {e}");
                return ExitCode::from(1);
            }
        };
        if let Some(v) = reply
            && writeln!(out, "{v}").and_then(|()| out.flush()).is_err()
        {
            return ExitCode::from(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        for (raw, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(raw.as_bytes()), enc);
        }
    }

    #[test]
    fn names_are_plain() {
        for ok in ["p", "my-plan_2.v1", &"a".repeat(100)] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            "a\\b",
            "C:",
            "a b",
            &"a".repeat(101),
            "ü",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn long_lines_are_skipped() {
        let mut data = vec![b'x'; MAX_LINE + 10];
        data.push(b'\n');
        data.extend_from_slice(b"{}\n");
        let mut input = std::io::Cursor::new(data);
        assert_eq!(read_line(&mut input).unwrap(), Some(None));
        assert_eq!(read_line(&mut input).unwrap(), Some(Some(b"{}\n".to_vec())));
        assert_eq!(read_line(&mut input).unwrap(), None);
    }
}
