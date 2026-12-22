//! `planpaint` command-line interface (task 1.7). Depends only on the facade
//! (ADR 0005).
//!
//! Pages are 1-based on the command line, like PDF viewers; the engine is
//! 0-based. Every command accepts `--json` for agents: one JSON object on
//! stdout, `{"error": {"kind", "message"}}` on failure.

use planpaint::{
    AnalysisReport, BarrierSource, DEFAULT_BUDGET_BYTES, Engine, ErrorKind, Layout, RenderProfile,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

mod paint;

const USAGE: &str = "\
usage: planpaint [--pdfium <pdfium.dll>] <command> [options]

commands:
  create <project-dir> <file.pdf> [--name <name>]
      Import a PDF into a new project (directory must be missing or empty).
  inspect <project-dir>
      Verify the project and list its pages.
  render <project-dir> [--page N] [--dpi D] [--tile CORE] [--budget-mib M]
      Render a page into the project's cache.
  export-png <project-dir> [--page N] [--dpi D] [--tile CORE] [--budget-mib M] [--out STEM]
      Render a page and write exports/<STEM>.png (default page-NNNN-<dpi>dpi).
  analyze <project-dir> [--page N] [--dpi D] [--barrier X0,Y0,X1,Y1]... [--min-area A]
          [--budget-mib M]
      Segment a page into regions, store the analysis as a new revision and
      write exports/analysis-<REV>-overview.png. Barriers are lines in page
      points (copy a proposal's barrier to approve it). --min-area (pt2,
      default 20) is the smallest free-space region (stools, treads); ink
      regions keep at least 100.
  regions <project-dir> [--revision R] [--preview ID] [--budget-mib M]
      List the regions of an analysis (default: the latest); --preview writes
      exports/analysis-<REV>-region-<ID>.png.
  scale <project-dir> [--page N] [--ratio N [--source declared|manual] | --calibrate X0,Y0,X1,Y1 --length-m L]
      Show or set the page's drawing scale (needed for materials). Points
      are page points.
  material <project-dir> [--id ID --texture FILE --tile-m W,H [--category C] [--license L]]
      List materials, or define one from a PNG/JPEG texture whose tile is
      W x H metres.
  paint <project-dir> --region ID[,ID...] (--color #RRGGBB | --material ID)
        [--opacity O] [--children include|exclude|ID,...] [--analysis REV]
        [--rotation DEG] [--scale-percent P] [--blend multiply|normal]
        [--tone #RRGGBB] [--grain] [--offset DX,DY]
      Paint regions of an analysis (default: the latest). Enclosed regions
      (furniture) are painted too unless --children says otherwise.
      --rotation, --scale-percent, --blend, --tone (move the texture's mean
      colour to this tone, keeping its grain) and --grain (texture width
      along the area's long side) and --offset (shift of the pattern in
      metres) override a material's defaults.
  styles
      List the built-in painting profiles and their surfaces.
  check <project-dir> [--page N] [--budget-mib M]
      Delivery check against the newest analysis: unpainted rooms, stairs,
      walls and furniture, and kinds painted with several fills where one
      is expected (stairs). Exit code 0 either way; see ok.
  style <project-dir> [--profile style-3|style-2] [--kind KIND=SURFACE|none]...
        [--region ID=SURFACE|none]... [--material ASSET=ID]... [--analysis REV]
        [--dry-run]
      Paint an analysis in a style profile in one batch: rooms, stairs and
      walls by kind, other regions as assigned. A texture not defined as a
      material (id: the asset name in lower case, or --material) is painted
      in its flat target colour and reported as missing.
  protect <project-dir> --region ID[,ID...] [--children ...] [--analysis REV]
  unprotect <project-dir> --region ID[,ID...] [--children ...] [--analysis REV]
      Protect regions from every paint, earlier or later (stairs, wet
      areas, details), or lift that protection.
  barrier <project-dir> (add X0,Y0,X1,Y1 | remove X0,Y0,X1,Y1 | clear | list)
          [--page N]
      Manage barriers in the history. Coordinates are page points.
  undo <project-dir> / redo <project-dir>
      Undo the newest active operation, or redo the newest undone one.
  history <project-dir>
      List every operation; * marks the active ones.
  export <project-dir> [--format png|tiff|pdf] [--page N] [--dpi D]
         [--layers drawing,solid,material,annotations] [--out STEM]
      png/tiff: the painted page with its legend and quality report, to
      exports/<STEM>.<ext> (default layers: drawing,solid,material).
      pdf: the source PDF with every page's paint as a vector overlay,
      reopened and checked, to exports/<STEM>.pdf (default STEM painted).
      Without --dpi, export uses 300 dpi, lowered to fit the memory budget
      (about 260 for A1) but never below the analysis resolution.

options:
  --json        machine-readable output
  --page N      1-based page number (default 1)
  --dpi D       render resolution (default 150; a whole number for analyze)
  --tile CORE   render in CORE x CORE pixel tiles (default: whole page)
  --pdfium P    absolute path to pdfium.dll (default: PLANPAINT_PDFIUM_DLL)
  --budget-mib M          memory budget (default 1024)
  --expect-revision R     refuse a write unless the project is at revision R
                          (scale, material, paint, style, protect,
                          undo, redo)";

/// Parsed command line. Options are `--key value` except the flag `--json`.
struct Args {
    command: String,
    positional: Vec<String>,
    options: Vec<(String, String)>,
    json: bool,
}

fn parse(raw: Vec<String>) -> Result<Args, String> {
    let mut it = raw.into_iter();
    let mut positional = Vec::new();
    let mut options = Vec::new();
    let mut json = false;
    while let Some(a) = it.next() {
        if a == "--json" {
            json = true;
        } else if a == "--dry-run" || a == "--grain" {
            options.push((a[2..].to_string(), "true".into()));
        } else if a == "--help" || a == "-h" {
            return Err(String::new());
        } else if let Some(key) = a.strip_prefix("--") {
            let v = it.next().ok_or(format!("--{key} needs a value"))?;
            options.push((key.to_string(), v));
        } else {
            positional.push(a);
        }
    }
    if positional.is_empty() {
        return Err(String::new());
    }
    let command = positional.remove(0);
    Ok(Args {
        command,
        positional,
        options,
        json,
    })
}

impl Args {
    fn take(&mut self, key: &str) -> Option<String> {
        let i = self.options.iter().position(|(k, _)| k == key)?;
        Some(self.options.remove(i).1)
    }

    fn number<T: std::str::FromStr>(&mut self, key: &str, default: T) -> Result<T, String> {
        match self.take(key) {
            None => Ok(default),
            Some(v) => v
                .parse()
                .map_err(|_| format!("--{key}: invalid value {v:?}")),
        }
    }

    fn dir(&self, i: usize, what: &str) -> Result<PathBuf, String> {
        self.positional
            .get(i)
            .map(PathBuf::from)
            .ok_or(format!("missing <{what}>"))
    }

    fn finish(&self, positional: usize) -> Result<(), String> {
        if let Some((k, _)) = self.options.first() {
            return Err(format!("unknown option --{k}"));
        }
        if self.positional.len() > positional {
            return Err(format!(
                "unexpected argument {:?}",
                self.positional[positional]
            ));
        }
        Ok(())
    }

    /// (0-based page, profile, budget bytes) from --page/--dpi/--tile/--budget-mib.
    fn render_options(&mut self) -> Result<(usize, RenderProfile, u64), String> {
        let page: usize = self.number("page", 1)?;
        if page == 0 {
            return Err("--page is 1-based".into());
        }
        let dpi: f64 = self.number("dpi", 150.0)?;
        let layout = match self.take("tile") {
            None => Layout::Whole,
            Some(v) => Layout::Tiled {
                core: v
                    .parse()
                    .map_err(|_| format!("--tile: invalid value {v:?}"))?,
            },
        };
        let budget_mib: u64 = self.number("budget-mib", DEFAULT_BUDGET_BYTES >> 20)?;
        let profile = RenderProfile::new(dpi, layout).map_err(|e| format!("{e:?}"))?;
        Ok((page - 1, profile, budget_mib.saturating_mul(1 << 20)))
    }
}

/// An error with its category, for exit codes and JSON output.
struct Failure {
    kind: &'static str,
    message: String,
}

impl From<planpaint::Error> for Failure {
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
            Some((page, count)) => {
                format!(
                    "page {} does not exist; the document has {count} page(s)",
                    page + 1
                )
            }
            None => e.message,
        };
        Self { kind, message }
    }
}

fn usage(message: String) -> Failure {
    Failure {
        kind: "usage",
        message,
    }
}

fn run(mut args: Args, pdfium: Option<PathBuf>) -> Result<(Value, String), Failure> {
    let start = |p| Engine::start(p).map_err(Failure::from);
    match args.command.as_str() {
        "create" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            let pdf = args.dir(1, "file.pdf").map_err(usage)?;
            let name = args.take("name");
            args.finish(2).map_err(usage)?;
            let info = start(pdfium)?.create_project(&dir, &pdf, name.as_deref())?;
            let text = format!(
                "created {} ({} pages, sha256 {})",
                dir.display(),
                info.pages.len(),
                info.source_sha256
            );
            Ok((json!(info), text))
        }
        "inspect" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            args.finish(1).map_err(usage)?;
            let info = start(pdfium)?.inspect(&dir)?;
            let mut text = format!(
                "{} (revision {}), source {} ({} bytes, sha256 {})",
                info.name, info.revision, info.original_name, info.source_bytes, info.source_sha256
            );
            for p in &info.pages {
                text.push('\n');
                text.push_str(&match (&p.size_pt, &p.error) {
                    (Some([w, h]), _) => format!(
                        "  page {}: {w:.2} x {h:.2} pt, rotate {}, UserUnit {}",
                        p.index + 1,
                        p.rotation_degrees.unwrap_or(0),
                        p.user_unit.unwrap_or(1.0)
                    ),
                    (_, Some(e)) => format!("  page {}: INVALID ({e})", p.index + 1),
                    _ => format!("  page {}: unknown", p.index + 1),
                });
            }
            Ok((json!(info), text))
        }
        "render" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            let (page, profile, budget) = args.render_options().map_err(usage)?;
            args.finish(1).map_err(usage)?;
            let image = start(pdfium)?.render(&dir, page, profile, budget)?;
            let v = json!({"page": page + 1, "dpi": profile.dpi(),
                "width": image.width(), "height": image.height()});
            let text = format!(
                "rendered page {} at {} dpi: {} x {} px (cached)",
                page + 1,
                profile.dpi(),
                image.width(),
                image.height()
            );
            Ok((v, text))
        }
        "export-png" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            let (page, profile, budget) = args.render_options().map_err(usage)?;
            let stem = args
                .take("out")
                .unwrap_or_else(|| format!("page-{:04}-{}dpi", page + 1, profile.dpi()));
            args.finish(1).map_err(usage)?;
            let path = start(pdfium)?.export_png(&dir, page, profile, budget, &stem)?;
            let text = format!("wrote {}", path.display());
            Ok((
                json!({"path": path, "page": page + 1, "dpi": profile.dpi()}),
                text,
            ))
        }
        "analyze" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            let page: usize = args.number("page", 1).map_err(usage)?;
            if page == 0 {
                return Err(usage("--page is 1-based".into()));
            }
            let dpi: u32 = args.number("dpi", 150).map_err(usage)?;
            let budget_mib: u64 = args
                .number("budget-mib", DEFAULT_BUDGET_BYTES >> 20)
                .map_err(usage)?;
            let mut barriers = Vec::new();
            while let Some(v) = args.take("barrier") {
                barriers.push(parse_barrier(&v).map_err(usage)?);
            }
            let min_area: Option<u32> = match args.take("min-area") {
                None => None,
                Some(v) => Some(
                    v.parse()
                        .map_err(|_| usage(format!("--min-area: invalid value {v:?}")))?,
                ),
            };
            args.finish(1).map_err(usage)?;
            let analysis = start(pdfium)?.analyze_with(
                &dir,
                page - 1,
                dpi,
                &barriers,
                BarrierSource::User,
                min_area,
                budget_mib.saturating_mul(1 << 20),
            )?;
            let report = analysis.report;
            let path = analysis
                .overview
                .export(&dir, &format!("analysis-{}-overview", report.revision))?;
            let text = format!(
                "{}
  overview {}",
                summary(&report),
                path.display()
            );
            let mut v = public(report);
            if let Some(o) = v.as_object_mut() {
                o.insert("overview".into(), json!(path));
            }
            Ok((v, text))
        }
        "regions" => {
            let dir = args.dir(0, "project-dir").map_err(usage)?;
            let revision = match args.take("revision") {
                None => None,
                Some(v) => Some(
                    v.parse::<u64>()
                        .map_err(|_| usage(format!("--revision: invalid value {v:?}")))?,
                ),
            };
            let preview = match args.take("preview") {
                None => None,
                Some(v) => Some(
                    v.parse::<u32>()
                        .map_err(|_| usage(format!("--preview: invalid value {v:?}")))?,
                ),
            };
            let budget_mib: u64 = args
                .number("budget-mib", DEFAULT_BUDGET_BYTES >> 20)
                .map_err(usage)?;
            args.finish(1).map_err(usage)?;
            let engine = start(pdfium)?;
            match preview {
                Some(id) => {
                    let preview = engine.region_preview(
                        &dir,
                        revision,
                        id,
                        budget_mib.saturating_mul(1 << 20),
                    )?;
                    let path = preview
                        .export(&dir, &format!("analysis-{}-region-{id}", preview.revision))?;
                    let text = format!("wrote {}", path.display());
                    Ok((json!({"path": path, "region": id}), text))
                }
                None => {
                    let report = engine.regions(&dir, revision)?;
                    let text = summary(&report);
                    Ok((json!(public(report)), text))
                }
            }
        }
        "scale" => paint::scale(args, || start(pdfium)),
        "material" => paint::material(args),
        "paint" => paint::paint(args, || start(pdfium)),
        "styles" => paint::styles(args),
        "check" => paint::check(args, || start(pdfium)),
        "style" => paint::style(args, || start(pdfium)),
        "protect" => paint::protect(args, true),
        "unprotect" => paint::protect(args, false),
        "barrier" => barrier_cmd(args),
        "undo" => paint::undo_redo(args, false),
        "redo" => paint::undo_redo(args, true),
        "history" => paint::history(args),
        "export" => paint::export(args, || start(pdfium)),
        other => Err(usage(format!("unknown command {other:?}"))),
    }
}

fn barrier_cmd(mut args: Args) -> Result<(Value, String), Failure> {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let page: usize = args.number("page", 1).map_err(usage)?;
    if page == 0 {
        return Err(usage("--page is 1-based".into()));
    }
    let page = page - 1;
    let sub = args
        .positional
        .get(1)
        .cloned()
        .ok_or_else(|| usage("barrier needs a sub-command: add, remove, clear, list".into()))?;
    match sub.as_str() {
        "list" => {
            args.finish(2).map_err(usage)?;
            let barriers = planpaint::page_barriers(&dir, page)?;
            if barriers.is_empty() {
                let empty: Vec<[f64; 4]> = Vec::new();
                return Ok((json!({ "page": page + 1, "barriers": empty }), "no barriers".into()));
            }
            let lines: Vec<String> = barriers
                .iter()
                .map(|b| format!("{:.1},{:.1},{:.1},{:.1}", b[0], b[1], b[2], b[3]))
                .collect();
            Ok((
                json!({ "page": page + 1, "barriers": barriers }),
                lines.join("\n"),
            ))
        }
        "add" => {
            let coords_str = args
                .positional
                .get(2)
                .cloned()
                .ok_or_else(|| usage("add needs X0,Y0,X1,Y1".into()))?;
            args.finish(3).map_err(usage)?;
            let b = parse_barrier(&coords_str).map_err(usage)?;
            planpaint::add_barrier(
                &dir,
                planpaint::Actor::User,
                page,
                [b[0], b[1]],
                [b[2], b[3]],
                None,
            )?;
            let text = format!("barrier added on page {}", page + 1);
            Ok((json!({ "ok": true }), text))
        }
        "remove" => {
            let coords_str = args
                .positional
                .get(2)
                .cloned()
                .ok_or_else(|| usage("remove needs X0,Y0,X1,Y1".into()))?;
            args.finish(3).map_err(usage)?;
            let b = parse_barrier(&coords_str).map_err(usage)?;
            planpaint::remove_barrier(
                &dir,
                planpaint::Actor::User,
                page,
                [b[0], b[1]],
                [b[2], b[3]],
                None,
            )?;
            let text = format!("barrier removed on page {}", page + 1);
            Ok((json!({ "ok": true }), text))
        }
        "clear" => {
            args.finish(2).map_err(usage)?;
            planpaint::clear_barriers(
                &dir,
                planpaint::Actor::User,
                page,
                None,
            )?;
            let text = format!("barriers cleared on page {}", page + 1);
            Ok((json!({ "ok": true }), text))
        }
        other => Err(usage(format!("unknown barrier sub-command {other:?}"))),
    }
}

/// `X0,Y0,X1,Y1` in page points.
fn parse_barrier(v: &str) -> Result<[f64; 4], String> {
    let parts: Vec<f64> = v
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("--barrier: invalid value {v:?}"))?;
    <[f64; 4]>::try_from(parts).map_err(|_| format!("--barrier needs X0,Y0,X1,Y1, got {v:?}"))
}

/// JSON form: 1-based page.
fn public(report: AnalysisReport) -> Value {
    let page = report.page + 1;
    let mut v = json!(report);
    if let Some(o) = v.as_object_mut() {
        o.insert("page".into(), json!(page));
    }
    v
}

fn summary(r: &AnalysisReport) -> String {
    let count = |s| r.regions.iter().filter(|f| f.state == s).count();
    let mut text = format!(
        "analysis revision {} of page {} at {} dpi: {} regions ({} candidate, {} fragment, {} merged, {} ink), {} proposals",
        r.revision,
        r.page + 1,
        r.dpi,
        r.regions.len(),
        count(planpaint::RegionState::Candidate),
        count(planpaint::RegionState::Fragment),
        count(planpaint::RegionState::Merged),
        count(planpaint::RegionState::Ink),
        r.proposals.len()
    );
    for f in r
        .regions
        .iter()
        .filter(|f| f.state != planpaint::RegionState::Fragment)
    {
        text.push_str(&format!(
            "
  region {:>5}: {:<9} {:<9} {:>10.1} pt2  bbox {:?}  words {:?}",
            f.id,
            format!("{:?}", f.state).to_lowercase(),
            f.kind.name(),
            f.area_pt2,
            f.bbox_pt,
            f.words
        ));
    }
    for p in &r.proposals {
        text.push_str(&format!(
            "
  proposal in region {}: --barrier {},{},{},{} (width {} pt{})",
            p.region,
            p.barrier[0],
            p.barrier[1],
            p.barrier[2],
            p.barrier[3],
            p.width_pt,
            if p.open { ", open to the outside" } else { "" }
        ));
    }
    text
}

fn main() -> ExitCode {
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    // --pdfium is global and may appear anywhere.
    let pdfium = raw.iter().position(|a| a == "--pdfium").and_then(|i| {
        let v = raw.get(i + 1).cloned();
        raw.drain(i..(i + 2).min(raw.len()));
        v.map(PathBuf::from)
    });
    let json_flag = raw.iter().any(|a| a == "--json");
    let result = match parse(raw) {
        Ok(args) => {
            let json = args.json;
            run(args, pdfium).map(|ok| (ok, json))
        }
        Err(m) if m.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(m) => Err(usage(m)),
    };
    match result {
        Ok(((value, text), json)) => {
            if json {
                println!("{value}");
            } else {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(f) => {
            if json_flag {
                println!(
                    "{}",
                    json!({"error": {"kind": f.kind, "message": f.message}})
                );
            } else {
                eprintln!("error ({}): {}", f.kind, f.message);
                if f.kind == "usage" {
                    eprintln!("\n{USAGE}");
                }
            }
            ExitCode::from(if f.kind == "usage" { 2 } else { 1 })
        }
    }
}
