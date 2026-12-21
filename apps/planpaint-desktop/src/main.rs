//! PlanPaint desktop (Phase 6, `docs/DESKTOP_GUI_PLAN.md`; egui + wgpu,
//! ADR 0007). Depends only on the `planpaint` facade.
//!
//! Usage: `planpaint-desktop [<project-dir> [--page N]] [--pdfium <pdfium.dll>]
//! [--warp] [--bench [--frames N]] [--size W,H]`.
//! - `--warp` uses the software adapter, as over remote desktop.
//! - `--bench` zooms in, pans and zooms out over N vsynced frames (default
//!   720) once the page is drawn, prints frame times and closes.

mod app;
mod engine;
mod selection;
mod settings;
mod viewport;

use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

/// The UI font: Segoe UI from Windows (covers Turkish), with Segoe UI
/// Symbol and Arial as fallbacks. Using the system's fonts keeps the egui
/// default fonts (OFL and Ubuntu Font Licence, outside D-016) out of the
/// binary.
fn install_fonts(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    let mut fonts = egui::FontDefinitions::empty();
    let mut names = Vec::new();
    for file in ["segoeui.ttf", "seguisym.ttf", "arial.ttf"] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(
                file.to_string(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            names.push(file.to_string());
        }
    }
    if names.is_empty() {
        eprintln!("no system font found in {}", dir.display());
        return;
    }
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.insert(family, names.clone());
    }
    ctx.set_fonts(fonts);
}

fn pdfium_path(arg: Option<PathBuf>) -> Option<PathBuf> {
    if arg.is_some() {
        return arg;
    }
    if std::env::var_os("PLANPAINT_PDFIUM_DLL").is_some() {
        return None;
    }
    // Shipped next to the executable (G7 package layout).
    let local = std::env::current_exe().ok()?.with_file_name("pdfium.dll");
    local.is_file().then_some(local)
}

fn usage(message: &str) -> ! {
    eprintln!("{message}");
    eprintln!(
        "usage: planpaint-desktop [<project-dir> [--page N]] [--pdfium <pdfium.dll>] [--warp] [--bench [--frames N]] [--size W,H]"
    );
    std::process::exit(2);
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut page = 0usize;
    let mut pdfium = None;
    let (mut warp, mut bench, mut frames) = (false, false, 720u32);
    let mut size = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--page" => {
                page = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&n| n >= 1)
                    .unwrap_or_else(|| usage("--page takes a page number from 1"))
                    - 1
            }
            "--pdfium" => pdfium = args.next().map(PathBuf::from),
            "--warp" => warp = true,
            "--bench" => bench = true,
            "--frames" => {
                frames = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage("--frames takes a number"))
            }
            "--size" => {
                let v = args.next().unwrap_or_default();
                let parsed = v
                    .split_once(',')
                    .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                size = Some(parsed.unwrap_or_else(|| usage("--size takes W,H")));
            }
            flag if flag.starts_with("--") => usage(&format!("unknown option {flag}")),
            _ if dir.is_some() => usage("only one project directory"),
            _ => dir = Some(PathBuf::from(a)),
        }
    }
    if bench && dir.is_none() {
        usage("--bench needs a project directory");
    }
    let pdfium = pdfium_path(pdfium);
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if warp {
        let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.native_adapter_selector = Some(Arc::new(|adapters, _surface| {
            adapters
                .iter()
                .find(|a| a.get_info().device_type == eframe::wgpu::DeviceType::Cpu)
                .cloned()
                .ok_or_else(|| "no software adapter".to_string())
        }));
        wgpu_options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(setup);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PlanPaint")
            .with_inner_size(size.unwrap_or([1400.0, 900.0]))
            .with_min_inner_size([900.0, 560.0])
            .with_maximized(size.is_none())
            .with_drag_and_drop(true),
        wgpu_options,
        ..Default::default()
    };
    let open = dir.map(|d| (d, page));
    let bench = bench.then(|| app::Bench::new(frames));
    eframe::run_native(
        "PlanPaint",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, pdfium, open, bench)))
        }),
    )
}
