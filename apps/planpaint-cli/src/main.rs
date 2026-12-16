//! `planpaint` command-line interface (task 1.7). Depends only on the facade
//! (ADR 0005).
//!
//! Pages are 1-based on the command line, like PDF viewers; the engine is
//! 0-based. Every command accepts `--json` for agents: one JSON object on
//! stdout, `{"error": {"kind", "message"}}` on failure.

use planpaint::{DEFAULT_BUDGET_BYTES, Engine, ErrorKind, Layout, RenderProfile};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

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

options:
  --json        machine-readable output
  --page N      1-based page number (default 1)
  --dpi D       render resolution (default 150)
  --tile CORE   render in CORE x CORE pixel tiles (default: whole page)
  --pdfium P    absolute path to pdfium.dll (default: PLANPAINT_PDFIUM_DLL)";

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
        other => Err(usage(format!("unknown command {other:?}"))),
    }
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
