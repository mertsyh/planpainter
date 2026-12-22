//! Painting, styles, scale, protection, history, the delivery check and
//! export (task G3). Every write runs on the engine thread as a task; when
//! it is done the history, materials, scale and the painted layer reload.

use super::{App, Project, Tool, kind_tr};
use crate::engine::{Cmd, Outcome, Task};
use eframe::egui::{self, Color32, RichText, vec2};
use planpaint::{
    Actor, BlendMode, ChildPolicy, DeliveryReport, ExportFormat, HistoryReport, Job, Layers,
    MaterialPaint, MaterialReport, MaterialRequest, Opacity, PROFILES, PaintRequest,
    PatternSettings, Protection, RatioSource, Rgb, ScaleHint, ScaleReport, ShapeFill, ShapePaint,
    SolidPaint, StyleReport, StyleRequest,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

static BUDGET: std::sync::LazyLock<u64> = std::sync::LazyLock::new(planpaint::system_budget_bytes);

fn decode_png_thumb(bytes: &[u8], max_side: u32) -> Option<egui::ColorImage> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..frame.buffer_size()];
    let rgb: Vec<[u8; 3]> = match frame.color_type {
        png::ColorType::Rgb => data.as_chunks::<3>().0.to_vec(),
        png::ColorType::Rgba => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| [c[0], c[1], c[2]])
            .collect(),
        png::ColorType::Grayscale => data.iter().map(|&g| [g, g, g]).collect(),
        _ => return None,
    };
    if rgb.len() != (w * h) as usize {
        return None;
    }
    let scale = (max_side as f64 / w.max(h) as f64).min(1.0);
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    let mut pixels = Vec::with_capacity((tw * th) as usize);
    for ty in 0..th {
        let sy = ((ty as f64 / scale) as u32).min(h - 1);
        for tx in 0..tw {
            let sx = ((tx as f64 / scale) as u32).min(w - 1);
            let [r, g, b] = rgb[(sy * w + sx) as usize];
            pixels.push(egui::Color32::from_rgb(r, g, b));
        }
    }
    Some(egui::ColorImage::new([tw as usize, th as usize], pixels))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RightTab {
    Regions,
    Paint,
    Style,
    History,
    Check,
    Shapes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftTab {
    Analyze,
    Scale,
    Export,
    Agent,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FillMode {
    Solid,
    Material,
}

struct PaintForm {
    mode: FillMode,
    color: [u8; 3],
    hex: String,
    opacity: f64,
    include_children: bool,
    material: String,
    settings: PatternSettings,
    /// Last colours used, newest first.
    recent: Vec<[u8; 3]>,
    new_material: NewMaterial,
}

#[derive(Default)]
struct NewMaterial {
    open: bool,
    texture: Option<PathBuf>,
    id: String,
    category: String,
    tile_w: f64,
    tile_h: f64,
    license: String,
    origin: String,
}

#[derive(Default)]
struct StyleForm {
    profile: usize,
    /// Kind name -> surface (`None`: leave the kind out). Kinds not here
    /// keep the profile's mapping.
    kinds: BTreeMap<String, Option<String>>,
    /// Region -> surface (`None`: leave it out).
    regions: BTreeMap<u32, Option<String>>,
    /// Surface picked for "assign to selection".
    pick: Option<String>,
    plan: Option<StyleReport>,
}

struct ExportForm {
    format: usize,
    dpi_auto: bool,
    dpi: u32,
    neutral_ink: bool,
    drawing: bool,
    solid: bool,
    material: bool,
    stem: String,
    last: Option<PathBuf>,
    result: Option<String>,
    save_path: Option<PathBuf>,
}

pub(super) struct Studio {
    pub(super) right: RightTab,
    pub(super) left: LeftTab,
    pub(super) history: Option<HistoryReport>,
    materials: Vec<MaterialReport>,
    pub(super) scale: Option<ScaleReport>,
    /// Regions of the shown analysis under active protection.
    pub(super) protected: BTreeSet<u32>,
    paint: PaintForm,
    style: StyleForm,
    pub(super) check: Option<DeliveryReport>,
    /// A white island to outline, page points.
    pub(super) island: Option<[f64; 4]>,
    hints: Vec<ScaleHint>,
    pub(super) calibration: Vec<[f64; 2]>,
    calibration_m: f64,
    export: ExportForm,
    pub(super) busy: Option<(&'static str, Instant, Option<Job>)>,
    /// A task or an error the canvas raised, run or shown after it.
    pub(super) pending: Option<(&'static str, Task)>,
    pub(super) pending_error: Option<String>,
    /// Texture thumbnails keyed by material id.
    texture_thumbs: HashMap<String, egui::TextureHandle>,
}

impl Studio {
    pub(super) fn new(name: &str) -> Self {
        Self {
            right: RightTab::Regions,
            left: LeftTab::Analyze,
            history: None,
            materials: Vec::new(),
            scale: None,
            protected: BTreeSet::new(),
            paint: PaintForm {
                mode: FillMode::Solid,
                color: [216, 194, 163],
                hex: "#D8C2A3".into(),
                opacity: 1.0,
                include_children: false,
                material: String::new(),
                settings: PatternSettings::default(),
                recent: Vec::new(),
                new_material: NewMaterial {
                    tile_w: 1.0,
                    tile_h: 1.0,
                    category: "zemin".into(),
                    license: "CC0".into(),
                    ..NewMaterial::default()
                },
            },
            style: StyleForm::default(),
            check: None,
            island: None,
            hints: Vec::new(),
            calibration: Vec::new(),
            calibration_m: 1.0,
            export: ExportForm {
                format: 0,
                dpi_auto: true,
                dpi: 200,
                neutral_ink: true,
                drawing: true,
                solid: true,
                material: true,
                stem: stem_of(name),
                last: None,
                result: None,
                save_path: None,
            },
            busy: None,
            pending: None,
            pending_error: None,
            texture_thumbs: HashMap::new(),
        }
    }

    /// Real square metres for `pt2`, when the page has a scale.
    pub(super) fn area(&self, pt2: f64) -> String {
        match &self.scale {
            Some(s) => format!("{:.2} m²", pt2 * s.meters_per_point * s.meters_per_point),
            None => format!("{pt2:.0} pt²"),
        }
    }
}

/// An export file stem: ASCII letters, digits, `-`, `_` (the engine's rule),
/// with Turkish letters spelt out.
fn stem_of(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| match c {
            'ç' | 'Ç' => 'c',
            'ğ' | 'Ğ' => 'g',
            'ı' | 'İ' => 'i',
            'ö' | 'Ö' => 'o',
            'ş' | 'Ş' => 's',
            'ü' | 'Ü' => 'u',
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => c,
            _ => '_',
        })
        .collect();
    let s = s.trim_matches('_').chars().take(80).collect::<String>();
    if s.is_empty() { "plan".into() } else { s }
}

/// A texture file for ambientCG asset `name` in `library`: a file whose
/// name starts with the asset name (any case), preferring a colour map.
fn find_texture(library: &Path, name: &str) -> Option<PathBuf> {
    let lower = name.to_lowercase();
    let mut found: Vec<PathBuf> = std::fs::read_dir(library)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            n.starts_with(&lower) && [".png", ".jpg", ".jpeg"].iter().any(|e| n.ends_with(e))
        })
        .collect();
    found.sort_by_key(|p| {
        let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
        (!n.contains("color"), n.len())
    });
    found.into_iter().next()
}

/// A material id from a file name: lower-case ASCII letters, digits and `-`.
fn material_id(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // ambientCG files: `Fabric023_1K-JPG_Color` -> `fabric023`.
    let stem = match stem.split_once('_') {
        Some((asset, rest)) if rest.to_ascii_lowercase().contains("color") => asset.to_string(),
        _ => stem,
    };
    let id: String = stem_of(&stem).to_lowercase().replace('_', "-");
    id.trim_matches('-').chars().take(60).collect()
}

/// Region assignments as lines `surface<TAB>id,id,...`; `-` is "leave
/// empty". Lines that do not parse are skipped.
fn parse_groups(text: &str) -> BTreeMap<u32, Option<String>> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some((surface, ids)) = line.split_once('\t') else {
            continue;
        };
        let surface = surface.trim();
        if surface.is_empty() {
            continue;
        }
        let value = (surface != "-").then(|| surface.to_string());
        for id in ids.split(',').filter_map(|i| i.trim().parse::<u32>().ok()) {
            out.insert(id, value.clone());
        }
    }
    out
}

fn render_groups(regions: &BTreeMap<u32, Option<String>>) -> String {
    let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (id, s) in regions {
        by.entry(s.as_deref().unwrap_or("-"))
            .or_default()
            .push(id.to_string());
    }
    by.iter()
        .map(|(s, ids)| format!("{s}\t{}\n", ids.join(",")))
        .collect()
}

fn rgb_of(hex: &str) -> Option<[u8; 3]> {
    Rgb::from_hex(hex.trim()).map(|c| c.0)
}

fn time_of(ms: u64) -> String {
    let s = ms / 1000;
    format!("{:02}:{:02}", (s / 3600 + 3) % 24, (s / 60) % 60)
}

/// The regions under active protection, from the history (newest wins).
fn protected_regions(history: &HistoryReport, revision: Option<u64>) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for e in history
        .operations
        .iter()
        .filter(|e| e.active && (e.kind == "protect" || e.kind == "unprotect"))
    {
        if e.analysis_revision != revision {
            continue;
        }
        let on = e.kind == "protect";
        for &r in &e.regions {
            if on {
                out.insert(r);
            } else {
                out.remove(&r);
            }
        }
    }
    out
}

impl Studio {
    /// Moves the pattern offset by a drag from `from` to `to` (page points),
    /// starting at `base` (metres). Needs the page scale.
    pub(super) fn drag_offset(&mut self, base: [f64; 2], from: [f64; 2], to: [f64; 2]) {
        if let Some(s) = &self.scale {
            let k = s.meters_per_point;
            let o = &mut self.paint.settings.offset_m;
            o[0] = ((base[0] + (to[0] - from[0]) * k) * 1000.0).round() / 1000.0;
            o[1] = ((base[1] + (to[1] - from[1]) * k) * 1000.0).round() / 1000.0;
        }
    }

    pub(super) fn offset(&self) -> [f64; 2] {
        self.paint.settings.offset_m
    }
}

impl App {
    /// Hands `task` to the engine thread.
    pub(super) fn run_task(
        &mut self,
        what: &'static str,
        changes: bool,
        job: Option<Job>,
        task: Task,
    ) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        if p.studio.busy.is_some() {
            self.error = Some("Önce süren işlemin bitmesini bekleyin.".into());
            return;
        }
        p.studio.busy = Some((what, Instant::now(), job.clone()));
        self.engine.send(Cmd::Run {
            generation: p.generation,
            what,
            job,
            changes,
            task,
        });
    }

    /// Reloads what the panels show from the project (no PDF engine).
    pub(super) fn reload_studio(&mut self) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let s = &mut p.studio;
        s.history = planpaint::history(&p.dir).ok();
        s.materials = planpaint::materials(&p.dir).unwrap_or_default();
        s.scale = planpaint::page_scale(&p.dir, p.page).ok().flatten();
        p.barriers = planpaint::page_barriers(&p.dir, p.page).unwrap_or_default();
        p.shapes.reload(&p.dir, p.page);
        let s = &mut p.studio;
        s.protected = s
            .history
            .as_ref()
            .map(|h| protected_regions(h, p.report.as_ref().map(|r| r.revision)))
            .unwrap_or_default();
        if s.paint.material.is_empty()
            && let Some(m) = s.materials.first()
        {
            s.paint.material = m.id.clone();
        }
    }

    /// Checks whether the project changed on disk (agent wrote via MCP).
    /// Called every frame; polls at most once per 500 ms.
    pub(super) fn poll_external_changes(&mut self) {
        use std::time::Duration;
        const POLL_INTERVAL: Duration = Duration::from_millis(500);

        let Some(p) = self.project.as_mut() else {
            return;
        };
        if p.studio.busy.is_some() || p.last_poll.elapsed() < POLL_INTERVAL {
            return;
        }
        p.last_poll = std::time::Instant::now();

        let manifest = p.dir.join("project.json");
        let mtime = match std::fs::metadata(&manifest).and_then(|m| m.modified()) {
            Ok(t) => t,
            Err(_) => return,
        };
        // Check for stale lock regardless of mtime change.
        if p.stale_lock.is_none() {
            p.stale_lock = planpaint::stale_lock_pid(&p.dir);
        }

        if p.known_mtime == Some(mtime) {
            return;
        }
        p.known_mtime = Some(mtime);
        let old_rev = p.studio.history.as_ref().map(|h| h.revision);
        let old_count = p
            .studio
            .history
            .as_ref()
            .map(|h| h.operations.len())
            .unwrap_or(0);
        self.reload_studio();
        let new_rev = self
            .project
            .as_ref()
            .and_then(|p| p.studio.history.as_ref().map(|h| h.revision));
        if new_rev != old_rev
            && let Some(p) = self.project.as_mut()
        {
            p.painted_requested = false;
            let new_count = p
                .studio
                .history
                .as_ref()
                .map(|h| h.operations.len())
                .unwrap_or(0);
            let added = new_count.saturating_sub(old_count);
            let agent_ops = p
                .studio
                .history
                .as_ref()
                .map(|h| {
                    h.operations[h.operations.len().saturating_sub(added)..]
                        .iter()
                        .filter(|e| e.active && e.actor == "agent")
                        .count()
                })
                .unwrap_or(0);
            let rev = new_rev.unwrap_or(0);
            self.notice = if agent_ops > 0 {
                Some(format!("Agent: {agent_ops} işlem (rev {rev})"))
            } else {
                Some(format!("Dış değişiklik (rev {rev})"))
            };
        }
    }

    /// Loads texture thumbnails for materials not yet cached.
    pub(super) fn load_texture_thumbs(&mut self, ctx: &egui::Context) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        for m in &p.studio.materials {
            if p.studio.texture_thumbs.contains_key(&m.id) {
                continue;
            }
            let path = p
                .dir
                .join("assets")
                .join(format!("{}.png", m.texture_sha256));
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if let Some(img) = decode_png_thumb(&bytes, 48) {
                let handle = ctx.load_texture(&m.id, img, egui::TextureOptions::LINEAR);
                p.studio.texture_thumbs.insert(m.id.clone(), handle);
            }
        }
    }

    pub(super) fn on_done(
        &mut self,
        generation: u64,
        what: &'static str,
        changes: bool,
        outcome: Result<Outcome, String>,
    ) {
        let Some(p) = self.project.as_mut().filter(|p| p.generation == generation) else {
            return;
        };
        p.studio.busy = None;
        match outcome {
            Err(e) => {
                let is_conflict = e.contains("revision") || e.contains("lock");
                self.error = Some(format!("{what}: {e}"));
                if is_conflict {
                    self.reload_studio();
                    if let Some(p) = self.project.as_mut() {
                        p.painted_requested = false;
                        p.known_mtime = std::fs::metadata(p.dir.join("project.json"))
                            .and_then(|m| m.modified())
                            .ok();
                    }
                }
            }
            Ok(Outcome::Message(m)) if !m.is_empty() => self.notice = Some(m),
            Ok(Outcome::Message(_)) => {}

            Ok(Outcome::Style(r)) => {
                if !r.dry_run {
                    self.notice = Some(format!("Stil uygulandı: {} boya", r.paints.len()));
                    p.studio.style.plan = None;
                } else {
                    p.studio.style.plan = Some(*r);
                }
            }
            Ok(Outcome::Delivery(r)) => {
                p.studio.check = Some(*r);
                p.studio.right = RightTab::Check;
            }
            Ok(Outcome::Pdf(r)) => {
                let src = PathBuf::from(&r.path);
                let dest = p.studio.export.save_path.take();
                if let Some(ref target) = dest {
                    let _ = std::fs::copy(&src, target);
                }
                let show = dest.as_ref().unwrap_or(&src);
                p.studio.export.last = Some(show.clone());
                p.studio.export.result = Some(format!(
                    "{} · {:.0} dpi · {:.1} MB · {}",
                    show.display(),
                    r.pages.iter().map(|c| c.dpi).fold(0.0, f64::max),
                    r.output_bytes as f64 / 1e6,
                    if r.aligned {
                        "hizalama tamam".to_string()
                    } else {
                        "UYARI: hizalama sapması".to_string()
                    }
                ));
            }
            Ok(Outcome::Image { path, quality }) => {
                let dest = p.studio.export.save_path.take();
                if let Some(ref target) = dest {
                    let _ = std::fs::copy(&path, target);
                }
                let show = dest.unwrap_or(path);
                p.studio.export.result = Some(format!(
                    "{} · {:.0} dpi · çizgi dışı değişen piksel {} · açılan koyu piksel {}",
                    show.display(),
                    quality.dpi,
                    quality.changed_outside_paint,
                    quality.dark_lightened
                ));
                p.studio.export.last = Some(show);
            }
            Ok(Outcome::Hints(h)) => {
                if h.is_empty() {
                    self.notice = Some("Plan yazısında ölçek notu bulunamadı.".into());
                }
                p.studio.hints = h;
            }
        }
        if changes {
            let p = self.project.as_mut().unwrap();
            p.painted_requested = false;
            p.studio.check = None;
            p.studio.style.plan = None;
            if what.starts_with("Boya") || what.starts_with("Stil") {
                self.layers.paint = true;
            }
            self.reload_studio();
            let p = self.project.as_mut().unwrap();
            p.known_mtime = std::fs::metadata(p.dir.join("project.json"))
                .and_then(|m| m.modified())
                .ok();
        }
    }

    /// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z when no text field has the keyboard.
    pub(super) fn history_keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.project.is_none() {
            return;
        }
        let (undo, redo) = ctx.input(|i| {
            let m = i.modifiers;
            (
                m.command && !m.shift && i.key_pressed(egui::Key::Z),
                m.command
                    && (i.key_pressed(egui::Key::Y) || (m.shift && i.key_pressed(egui::Key::Z))),
            )
        });
        if undo {
            self.undo(1);
        } else if redo {
            self.redo(1);
        }
    }

    fn undo(&mut self, n: usize) {
        let Some(p) = &self.project else { return };
        let dir = p.dir.clone();
        self.run_task(
            "Geri al",
            true,
            None,
            Box::new(move |_| {
                let mut head = None;
                for _ in 0..n {
                    head = planpaint::undo(&dir, None).map_err(|e| e.to_string())?.0;
                }
                Ok(Outcome::Message(format!(
                    "Geri alındı ({n}); etkin: {}",
                    head.unwrap_or_else(|| "yok".into())
                )))
            }),
        );
    }

    fn redo(&mut self, n: usize) {
        let Some(p) = &self.project else { return };
        let dir = p.dir.clone();
        self.run_task(
            "Yinele",
            true,
            None,
            Box::new(move |_| {
                let mut head = String::new();
                for _ in 0..n {
                    head = planpaint::redo(&dir, None).map_err(|e| e.to_string())?.0;
                }
                Ok(Outcome::Message(format!("Yinelendi ({n}); etkin: {head}")))
            }),
        );
    }

    fn busy_line(ui: &mut egui::Ui, p: &Project) -> bool {
        if let Some((what, t, job)) = &p.studio.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("{what}… {:.0} s", t.elapsed().as_secs_f32()));
                if let Some(j) = job
                    && ui.small_button("İptal").clicked()
                {
                    j.cancel();
                }
            });
            true
        } else {
            false
        }
    }

    // ----- Paint -------------------------------------------------------

    pub(super) fn paint_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let ids: Vec<u32> = p.selection.ids().iter().copied().collect();
        // Selected shapes take precedence (ADR 0008).
        let shape_ids: Vec<u32> = p.shapes.selected.iter().copied().collect();
        let revision = p.report.as_ref().map(|r| r.revision);
        let has_scale = p.studio.scale.is_some();
        let f = &mut p.studio.paint;
        let mut action: Option<(&'static str, Task)> = None;
        if !shape_ids.is_empty() {
            ui.label(format!("{} şekil seçili", shape_ids.len()));
        } else if ids.is_empty() {
            ui.weak("Boyamak için önce bölge ya da şekil seçin (tıkla, kutu ya da listeden).");
        } else {
            ui.label(format!("{} bölge seçili", ids.len()));
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut f.mode, FillMode::Solid, "Renk");
            ui.selectable_value(&mut f.mode, FillMode::Material, "Malzeme");
        });
        ui.checkbox(
            &mut f.include_children,
            "İçindeki bölgeleri de boya (mobilyanın altı)",
        );
        ui.separator();
        match f.mode {
            FillMode::Solid => {
                ui.horizontal(|ui| {
                    if ui.color_edit_button_srgb(&mut f.color).changed() {
                        f.hex = Rgb(f.color).to_hex();
                    }
                    let r = ui.add(egui::TextEdit::singleline(&mut f.hex).desired_width(80.0));
                    if r.changed()
                        && let Some(c) = rgb_of(&f.hex)
                    {
                        f.color = c;
                    }
                });
                ui.add(egui::Slider::new(&mut f.opacity, 0.05..=1.0).text("Opaklık"));
                if !f.recent.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Son:");
                        for c in f.recent.clone() {
                            let (r, painter) =
                                ui.allocate_painter(vec2(18.0, 18.0), egui::Sense::click());
                            painter.rect_filled(r.rect, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                            if r.on_hover_text(Rgb(c).to_hex()).clicked() {
                                f.color = c;
                                f.hex = Rgb(c).to_hex();
                            }
                        }
                    });
                }
            }
            FillMode::Material => {
                if p.studio.materials.is_empty() {
                    ui.weak("Projede tanımlı malzeme yok; aşağıdan bir doku ile tanımlayın.");
                } else {
                    let thumb_size = vec2(48.0, 48.0);
                    let mut picked = None;
                    let row_h = 52.0 * 3.0 + 8.0;
                    egui::ScrollArea::vertical()
                        .id_salt("mat_grid")
                        .max_height(row_h)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for m in &p.studio.materials {
                                    let selected = f.material == m.id;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        thumb_size + vec2(4.0, 4.0),
                                        egui::Sense::click(),
                                    );
                                    if selected {
                                        ui.painter().rect_stroke(
                                            rect,
                                            3.0,
                                            egui::Stroke::new(2.0, Color32::from_rgb(80, 160, 255)),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let inner = rect.shrink(2.0);
                                    if let Some(tex) = p.studio.texture_thumbs.get(&m.id) {
                                        let uv = egui::Rect::from_min_max(
                                            egui::pos2(0.0, 0.0),
                                            egui::pos2(1.0, 1.0),
                                        );
                                        ui.painter().image(tex.id(), inner, uv, Color32::WHITE);
                                    } else {
                                        ui.painter().rect_filled(
                                            inner,
                                            2.0,
                                            Color32::from_gray(60),
                                        );
                                        ui.painter().text(
                                            inner.center(),
                                            egui::Align2::CENTER_CENTER,
                                            &m.id,
                                            egui::FontId::proportional(10.0),
                                            Color32::from_gray(180),
                                        );
                                    }
                                    if resp
                                        .on_hover_text(format!(
                                            "{} · {} · {:.2}×{:.2} m",
                                            m.id, m.category, m.tile_size_m[0], m.tile_size_m[1]
                                        ))
                                        .clicked()
                                    {
                                        picked = Some(m.id.clone());
                                    }
                                }
                            });
                        });
                    if let Some(id) = picked {
                        if let Ok(d) = planpaint::material_defaults(&p.dir, &id) {
                            f.settings = d;
                        }
                        f.material = id;
                    }
                }
                let s = &mut f.settings;
                egui::Grid::new("pattern").num_columns(2).show(ui, |ui| {
                    ui.label("Ölçek");
                    ui.add(
                        egui::DragValue::new(&mut s.scale_percent)
                            .range(1.0..=10_000.0)
                            .suffix(" %"),
                    );
                    ui.end_row();
                    ui.label("Döndür");
                    ui.add(
                        egui::DragValue::new(&mut s.rotation_degrees)
                            .range(-360.0..=360.0)
                            .suffix("°"),
                    );
                    ui.end_row();
                    ui.label("Kaydır");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut s.offset_m[0])
                                .speed(0.01)
                                .suffix(" m"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut s.offset_m[1])
                                .speed(0.01)
                                .suffix(" m"),
                        );
                    });
                    ui.end_row();
                    ui.label("");
                    let on = p.tool == Tool::Offset;
                    if ui
                        .selectable_label(on, "Tuvalde sürükleyerek kaydır")
                        .on_hover_text("Sürükleyin, sonra \"Seçime uygula\"")
                        .clicked()
                    {
                        p.tool = if on { Tool::Select } else { Tool::Offset };
                    }
                    ui.end_row();
                    ui.label("Opaklık");
                    let mut o = s.opacity.get();
                    if ui.add(egui::Slider::new(&mut o, 0.05..=1.0)).changed() {
                        s.opacity = Opacity::new(o).unwrap_or(Opacity::FULL);
                    }
                    ui.end_row();
                    ui.label("Ton");
                    ui.horizontal(|ui| {
                        let mut on = s.tone.is_some();
                        if ui.checkbox(&mut on, "").changed() {
                            s.tone = on.then_some(Rgb([200, 190, 175]));
                        }
                        if let Some(t) = &mut s.tone {
                            ui.color_edit_button_srgb(&mut t.0);
                        }
                    });
                    ui.end_row();
                    ui.label("Damar yönü");
                    ui.checkbox(&mut s.grain, "uzun kenar boyunca");
                    ui.end_row();
                    ui.label("Karışım");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut s.blend, BlendMode::Multiply, "çarp");
                        ui.selectable_value(&mut s.blend, BlendMode::Normal, "normal");
                    });
                    ui.end_row();
                });
                if !has_scale {
                    ui.colored_label(
                        Color32::from_rgb(200, 120, 30),
                        "Malzeme için sayfanın ölçeği gerekir (sol: Ölçek).",
                    );
                }
            }
        }
        ui.add_space(6.0);
        let busy = p.studio.busy.is_some();
        let can = !busy && (!shape_ids.is_empty() || (!ids.is_empty() && revision.is_some()));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    can,
                    egui::Button::new("Seçime uygula").min_size(vec2(120.0, 26.0)),
                )
                .clicked()
            {
                let children = if f.include_children {
                    ChildPolicy::Include
                } else {
                    ChildPolicy::Exclude
                };
                let dir = p.dir.clone();
                let ids = ids.clone();
                let requests: Vec<PaintRequest> = match f.mode {
                    _ if !shape_ids.is_empty() => {
                        let fill = |f: &PaintForm| match f.mode {
                            FillMode::Solid => ShapeFill::Solid {
                                color: Rgb(f.color),
                                opacity: Opacity::new(f.opacity).unwrap_or(Opacity::FULL),
                            },
                            FillMode::Material => ShapeFill::Material {
                                material: f.material.clone(),
                                settings: Some(f.settings),
                            },
                        };
                        let groups: Vec<Vec<u32>> =
                            if f.mode == FillMode::Material && f.settings.grain {
                                shape_ids.iter().map(|&i| vec![i]).collect()
                            } else {
                                vec![shape_ids.clone()]
                            };
                        groups
                            .into_iter()
                            .map(|shapes| {
                                PaintRequest::Shape(ShapePaint {
                                    shapes,
                                    fill: fill(f),
                                })
                            })
                            .collect()
                    }
                    FillMode::Solid => {
                        f.recent.retain(|c| *c != f.color);
                        f.recent.insert(0, f.color);
                        f.recent.truncate(12);
                        vec![PaintRequest::Solid(SolidPaint {
                            analysis_revision: revision,
                            regions: ids,
                            children,
                            color: Rgb(f.color),
                            opacity: Opacity::new(f.opacity).unwrap_or(Opacity::FULL),
                        })]
                    }
                    // Grain follows each area's long side, so every region
                    // is its own paint.
                    FillMode::Material => {
                        let groups: Vec<Vec<u32>> = if f.settings.grain {
                            ids.iter().map(|&i| vec![i]).collect()
                        } else {
                            vec![ids]
                        };
                        groups
                            .into_iter()
                            .map(|regions| {
                                PaintRequest::Material(MaterialPaint {
                                    analysis_revision: revision,
                                    regions,
                                    children: children.clone(),
                                    material: f.material.clone(),
                                    settings: Some(f.settings),
                                })
                            })
                            .collect()
                    }
                };
                action = Some((
                    "Boya",
                    Box::new(move |e: &planpaint::Engine| {
                        let (mut ops, mut area) = (0, 0.0);
                        let mut requests = requests;
                        while !requests.is_empty() {
                            let rest = requests.split_off(requests.len().min(planpaint::MAX_BATCH));
                            let r = e
                                .paint_batch(&dir, Actor::User, requests, None)
                                .map_err(|e| e.to_string())?;
                            ops += r.len();
                            area += r.iter().map(|o| o.area_pt2).sum::<f64>();
                            requests = rest;
                        }
                        Ok(Outcome::Message(format!(
                            "Boyandı: {ops} boya · {area:.0} pt²"
                        )))
                    }),
                ));
            }
            if ui
                .add_enabled(can, egui::Button::new("Boyayı kaldır"))
                .on_hover_text("Seçili bölgeleri beyaz ile boyar (boyayı siler)")
                .clicked()
            {
                let children = if f.include_children {
                    ChildPolicy::Include
                } else {
                    ChildPolicy::Exclude
                };
                let dir = p.dir.clone();
                let ids = ids.clone();
                let requests: Vec<PaintRequest> = if !shape_ids.is_empty() {
                    vec![PaintRequest::Shape(ShapePaint {
                        shapes: shape_ids.clone(),
                        fill: ShapeFill::Solid {
                            color: Rgb([255, 255, 255]),
                            opacity: Opacity::FULL,
                        },
                    })]
                } else {
                    vec![PaintRequest::Solid(SolidPaint {
                        analysis_revision: revision,
                        regions: ids,
                        children,
                        color: Rgb([255, 255, 255]),
                        opacity: Opacity::FULL,
                    })]
                };
                action = Some((
                    "Boyayı kaldır",
                    Box::new(move |e: &planpaint::Engine| {
                        let r = e
                            .paint_batch(&dir, Actor::User, requests, None)
                            .map_err(|e| e.to_string())?;
                        let area: f64 = r.iter().map(|o| o.area_pt2).sum();
                        Ok(Outcome::Message(format!(
                            "Boya kaldırıldı: {} bölge · {area:.0} pt²",
                            r.len()
                        )))
                    }),
                ));
            }
        });
        ui.separator();
        ui.strong("Koruma");
        ui.weak("Korunan bölgeler boyanmaz (sonradan yapılan boyalar dahil).");
        ui.horizontal(|ui| {
            for (label, on) in [("Koru", true), ("Korumayı kaldır", false)] {
                if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                    let dir = p.dir.clone();
                    let ids = ids.clone();
                    let shapes = shape_ids.clone();
                    let children = if f.include_children {
                        ChildPolicy::Include
                    } else {
                        ChildPolicy::Exclude
                    };
                    action = Some((
                        if on { "Koru" } else { "Korumayı kaldır" },
                        Box::new(move |_| {
                            if !shapes.is_empty() {
                                let r =
                                    planpaint::protect_shapes(&dir, Actor::User, &shapes, on, None)
                                        .map_err(|e| e.to_string())?;
                                return Ok(Outcome::Message(format!("Şekil koruması: {}", r.op)));
                            }
                            let r = planpaint::protect(
                                &dir,
                                Actor::User,
                                Protection {
                                    analysis_revision: revision,
                                    regions: ids,
                                    children,
                                    on,
                                },
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(Outcome::Message(format!(
                                "{}: {}",
                                if on {
                                    "Korundu"
                                } else {
                                    "Koruma kaldırıldı"
                                },
                                r.op
                            )))
                        }),
                    ));
                }
            }
        });
        ui.separator();
        let nm = &mut f.new_material;
        ui.collapsing("Yeni malzeme tanımla", |ui| {
            nm.open = true;
            ui.horizontal(|ui| {
                if ui.button("Doku seç…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Doku", &["png", "jpg", "jpeg"])
                        .pick_file()
                {
                    nm.id = material_id(&path);
                    nm.texture = Some(path);
                }
                ui.weak(
                    nm.texture
                        .as_ref()
                        .map(|t| t.display().to_string())
                        .unwrap_or_else(|| "ya da dokuyu pencereye sürükleyin".into()),
                );
            });
            egui::Grid::new("new-material")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Ad");
                    ui.text_edit_singleline(&mut nm.id);
                    ui.end_row();
                    ui.label("Kategori");
                    ui.text_edit_singleline(&mut nm.category);
                    ui.end_row();
                    ui.label("Karo boyu");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut nm.tile_w)
                                .range(0.01..=100.0)
                                .speed(0.01)
                                .suffix(" m"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut nm.tile_h)
                                .range(0.01..=100.0)
                                .speed(0.01)
                                .suffix(" m"),
                        );
                    });
                    ui.end_row();
                    ui.label("Lisans");
                    ui.text_edit_singleline(&mut nm.license);
                    ui.end_row();
                    ui.label("Kaynak");
                    ui.add(egui::TextEdit::singleline(&mut nm.origin).hint_text("https://…"));
                    ui.end_row();
                });
            if ui
                .add_enabled(
                    nm.texture.is_some() && !nm.id.is_empty() && !busy,
                    egui::Button::new("Tanımla"),
                )
                .clicked()
            {
                let dir = p.dir.clone();
                let texture = nm.texture.clone().unwrap();
                let request = MaterialRequest {
                    id: nm.id.trim().to_string(),
                    category: nm.category.trim().to_string(),
                    tile_size_m: [nm.tile_w, nm.tile_h],
                    origin_url: Some(nm.origin.trim().to_string()).filter(|s| !s.is_empty()),
                    license: Some(nm.license.trim().to_string()).filter(|s| !s.is_empty()),
                    defaults: PatternSettings::default(),
                };
                f.material = request.id.clone();
                f.mode = FillMode::Material;
                action = Some((
                    "Malzeme tanımla",
                    Box::new(move |_| {
                        let r =
                            planpaint::define_material(&dir, Actor::User, &texture, request, None)
                                .map_err(|e| e.to_string())?;
                        Ok(Outcome::Message(format!(
                            "Malzeme tanımlandı: {} ({}×{} px)",
                            r.id, r.texture_px[0], r.texture_px[1]
                        )))
                    }),
                ));
            }
        });
        ui.separator();
        if ui
            .add_enabled(!busy, egui::Button::new("📁 Klasörden içe aktar…"))
            .clicked()
            && let Some(folder) = rfd::FileDialog::new().pick_folder()
        {
            let dir = p.dir.clone();
            action = Some((
                "Klasörden içe aktar",
                Box::new(move |_| {
                    let (imported, skipped) = planpaint::import_texture_folder(
                        &dir,
                        planpaint::Actor::User,
                        &folder,
                        "desen",
                        [1.0, 1.0],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(Outcome::Message(format!(
                        "{} malzeme içe aktarıldı, {} atlandı",
                        imported.len(),
                        skipped
                    )))
                }),
            ));
        }
        Self::busy_line(ui, p);
        if let Some((what, task)) = action {
            self.run_task(what, true, None, task);
        }
    }

    /// A dropped texture fills in the new-material form.
    pub(super) fn drop_texture(&mut self, path: PathBuf) -> bool {
        let Some(p) = self.project.as_mut() else {
            return false;
        };
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !["png", "jpg", "jpeg"].contains(&ext.as_str()) {
            return false;
        }
        let nm = &mut p.studio.paint.new_material;
        nm.id = material_id(&path);
        nm.texture = Some(path);
        p.studio.right = RightTab::Paint;
        true
    }

    // ----- Style -------------------------------------------------------

    pub(super) fn style_tab(&mut self, ui: &mut egui::Ui) {
        let library = self.settings.textures.clone();
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let revision = p.report.as_ref().map(|r| r.revision);
        let ids: Vec<u32> = p.selection.ids().iter().copied().collect();
        let st = &mut p.studio.style;
        let mut action: Option<(&'static str, bool, Task)> = None;
        let mut select: Option<Vec<u32>> = None;
        let mut pick_library = false;
        let mut load_error: Option<String> = None;
        let profile = &PROFILES[st.profile.min(PROFILES.len() - 1)];
        egui::ComboBox::from_id_salt("profile")
            .selected_text(format!("{} · {}", profile.id, profile.description))
            .width(260.0)
            .show_ui(ui, |ui| {
                for (i, pr) in PROFILES.iter().enumerate() {
                    if ui
                        .selectable_label(
                            st.profile == i,
                            format!("{} · {}", pr.id, pr.description),
                        )
                        .clicked()
                        && st.profile != i
                    {
                        st.profile = i;
                        st.plan = None;
                    }
                }
            });
        let surfaces: Vec<&str> = profile.surfaces.iter().map(|s| s.id).collect();
        ui.collapsing("Türlere göre yüzey", |ui| {
            for kind in planpaint::RegionKind::ALL {
                let default = profile
                    .kinds
                    .iter()
                    .find(|(k, _)| *k == kind)
                    .map(|(_, s)| *s);
                let current = st.kinds.get(kind.name()).cloned();
                let text = match &current {
                    None => format!("profil: {}", default.unwrap_or("boş")),
                    Some(None) => "boş bırak".into(),
                    Some(Some(s)) => s.clone(),
                };
                ui.horizontal(|ui| {
                    ui.label(kind_tr(kind));
                    egui::ComboBox::from_id_salt(("kind", kind.name()))
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(current.is_none(), "profildeki gibi")
                                .clicked()
                            {
                                st.kinds.remove(kind.name());
                                st.plan = None;
                            }
                            if ui
                                .selectable_label(current == Some(None), "boş bırak")
                                .clicked()
                            {
                                st.kinds.insert(kind.name().into(), None);
                                st.plan = None;
                            }
                            for s in &surfaces {
                                if ui
                                    .selectable_label(current == Some(Some(s.to_string())), *s)
                                    .clicked()
                                {
                                    st.kinds.insert(kind.name().into(), Some(s.to_string()));
                                    st.plan = None;
                                }
                            }
                        });
                });
            }
        });
        ui.separator();
        ui.strong("Seçili bölgelere yüzey");
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("assign")
                .selected_text(st.pick.clone().unwrap_or_else(|| "yüzey seç".into()))
                .show_ui(ui, |ui| {
                    for s in &surfaces {
                        let u = profile
                            .surfaces
                            .iter()
                            .find(|x| x.id == *s)
                            .map(|x| x.use_for)
                            .unwrap_or("");
                        if ui
                            .selectable_label(st.pick.as_deref() == Some(s), format!("{s} · {u}"))
                            .clicked()
                        {
                            st.pick = Some(s.to_string());
                        }
                    }
                });
            if ui
                .add_enabled(
                    !ids.is_empty() && st.pick.is_some(),
                    egui::Button::new("Ata"),
                )
                .clicked()
            {
                for &id in &ids {
                    st.regions.insert(id, st.pick.clone());
                }
                st.plan = None;
            }
            if ui
                .add_enabled(!ids.is_empty(), egui::Button::new("Boş bırak"))
                .clicked()
            {
                for &id in &ids {
                    st.regions.insert(id, None);
                }
                st.plan = None;
            }
            if ui
                .add_enabled(!ids.is_empty(), egui::Button::new("Atamayı sil"))
                .clicked()
            {
                for id in &ids {
                    st.regions.remove(id);
                }
                st.plan = None;
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button("Atamaları yükle…")
                .on_hover_text("Her satır: yüzey<TAB>bölge, bölge, …")
                .clicked()
                && let Some(f) = rfd::FileDialog::new()
                    .add_filter("Atama", &["groups", "txt"])
                    .pick_file()
            {
                match std::fs::read_to_string(&f) {
                    Ok(text) => {
                        st.regions = parse_groups(&text);
                        st.plan = None;
                    }
                    Err(e) => load_error = Some(format!("{}: {e}", f.display())),
                }
            }
            if ui
                .add_enabled(!st.regions.is_empty(), egui::Button::new("Kaydet…"))
                .clicked()
                && let Some(f) = rfd::FileDialog::new()
                    .add_filter("Atama", &["groups"])
                    .set_file_name("atamalar.groups")
                    .save_file()
                && let Err(e) = std::fs::write(&f, render_groups(&st.regions))
            {
                load_error = Some(format!("{}: {e}", f.display()));
            }
        });
        if !st.regions.is_empty() {
            let mut count: BTreeMap<String, Vec<u32>> = BTreeMap::new();
            for (id, s) in &st.regions {
                count
                    .entry(s.clone().unwrap_or_else(|| "(boş)".into()))
                    .or_default()
                    .push(*id);
            }
            ui.horizontal_wrapped(|ui| {
                for (s, list) in &count {
                    if ui
                        .small_button(format!("{s} ({})", list.len()))
                        .on_hover_text("Bu bölgeleri seç")
                        .clicked()
                    {
                        select = Some(list.clone());
                    }
                }
                if ui.small_button("Tüm atamaları sil").clicked() {
                    st.regions.clear();
                    st.plan = None;
                }
            });
        }
        ui.separator();
        let busy = p.studio.busy.is_some();
        let request = StyleRequest {
            profile: Some(profile.id.to_string()),
            analysis_revision: revision,
            kinds: st.kinds.clone(),
            regions: st.regions.clone(),
            materials: BTreeMap::new(),
            dry_run: true,
        };
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy && revision.is_some(), egui::Button::new("Önizle"))
                .on_hover_text("Ne boyanacağını gösterir, hiçbir şey kaydetmez")
                .clicked()
            {
                let dir = p.dir.clone();
                let r = request.clone();
                action = Some((
                    "Stil önizleme",
                    false,
                    Box::new(move |e: &planpaint::Engine| {
                        e.apply_style(&dir, Actor::User, r, None)
                            .map(|r| Outcome::Style(Box::new(r)))
                            .map_err(|e| e.to_string())
                    }),
                ));
            }
            if ui
                .add_enabled(!busy && st.plan.is_some(), egui::Button::new("Uygula"))
                .clicked()
            {
                let dir = p.dir.clone();
                let r = StyleRequest {
                    dry_run: false,
                    ..request.clone()
                };
                action = Some((
                    "Stil",
                    true,
                    Box::new(move |e: &planpaint::Engine| {
                        e.apply_style(&dir, Actor::User, r, None)
                            .map(|r| Outcome::Style(Box::new(r)))
                            .map_err(|e| e.to_string())
                    }),
                ));
            }
        });
        if let Some(plan) = &st.plan {
            ui.label(format!("{} boya planlandı", plan.paints.len()));
            egui::ScrollArea::vertical()
                .id_salt("plan")
                .max_height(220.0)
                .show(ui, |ui| {
                    let mut by_surface: BTreeMap<&str, (usize, u64, Option<String>)> =
                        BTreeMap::new();
                    for sp in &plan.paints {
                        let e = by_surface
                            .entry(sp.surface)
                            .or_insert((0, 0, sp.material.clone()));
                        e.0 += sp.regions.len();
                        e.1 += sp.pixels;
                    }
                    for (s, (n, _, m)) in &by_surface {
                        ui.label(format!(
                            "{s}: {n} bölge · {}",
                            m.clone().unwrap_or_else(|| "düz renk".into())
                        ));
                    }
                    if !plan.missing.is_empty() {
                        ui.colored_label(
                            Color32::from_rgb(200, 120, 30),
                            "Dokusu tanımlı olmayan yüzeyler (düz renk boyanır):",
                        );
                        for m in &plan.missing {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} → {}", m.surface, m.texture));
                                if ui
                                    .add_enabled(!busy, egui::Button::new("Tanımla").small())
                                    .clicked()
                                {
                                    match library.as_ref().and_then(|l| find_texture(l, m.texture))
                                    {
                                        Some(file) => {
                                            let dir = p.dir.clone();
                                            let request = MaterialRequest {
                                                id: m.material.clone(),
                                                category: "stil".into(),
                                                tile_size_m: [1.0, 1.0],
                                                origin_url: Some(format!(
                                                    "https://ambientcg.com/view?id={}",
                                                    m.texture
                                                )),
                                                license: Some("CC0".into()),
                                                defaults: PatternSettings::default(),
                                            };
                                            action = Some((
                                                "Malzeme tanımla",
                                                true,
                                                Box::new(move |_| {
                                                    let r = planpaint::define_material(
                                                        &dir,
                                                        Actor::User,
                                                        &file,
                                                        request,
                                                        None,
                                                    )
                                                    .map_err(|e| e.to_string())?;
                                                    Ok(Outcome::Message(format!(
                                                        "Malzeme tanımlandı: {}",
                                                        r.id
                                                    )))
                                                }),
                                            ));
                                        }
                                        None => pick_library = true,
                                    }
                                }
                            });
                        }
                    }
                    for (kind, list) in &plan.unassigned {
                        ui.horizontal(|ui| {
                            ui.weak(format!("Atanmamış {kind}: {}", list.len()));
                            if ui.small_button("Seç").clicked() {
                                select = Some(list.clone());
                            }
                        });
                    }
                });
        }
        let _ = Self::busy_line(ui, p);
        if let Some(e) = load_error {
            self.error = Some(e);
        }
        if pick_library {
            self.error = Some(
                "Doku kitaplığında bulunamadı; kitaplık klasörünü seçin (ambientCG dosyaları)."
                    .into(),
            );
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                self.settings.textures = Some(dir);
                self.settings.save();
                self.error = None;
            }
        }
        if let Some(list) = select
            && let Some(p) = self.project.as_mut()
        {
            p.selection.apply(
                list.into_iter().filter(|id| p.by_id.contains_key(id)),
                crate::selection::Combine::Replace,
            );
        }
        if let Some((what, changes, task)) = action {
            self.run_task(what, changes, None, task);
        }
    }

    // ----- History -----------------------------------------------------

    pub(super) fn history_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut undo_n = None;
        let mut redo_n = None;
        let busy = p.studio.busy.is_some();
        let Some(h) = &p.studio.history else {
            ui.weak("Geçmiş okunamadı.");
            return;
        };
        let active: Vec<usize> = h
            .operations
            .iter()
            .enumerate()
            .filter(|(_, e)| e.active)
            .map(|(i, _)| i)
            .collect();
        let undone = h.operations.iter().filter(|e| !e.active).count();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(h.can_undo && !busy, egui::Button::new("Geri al (Ctrl+Z)"))
                .clicked()
            {
                undo_n = Some(1);
            }
            if ui
                .add_enabled(
                    h.redo.is_some() && !busy,
                    egui::Button::new("Yinele (Ctrl+Y)"),
                )
                .clicked()
            {
                redo_n = Some(1);
            }
        });
        ui.weak(format!(
            "{} etkin işlem · {} geri alınmış · sürüm {}",
            active.len(),
            undone,
            h.revision
        ));
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("history")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, e) in h.operations.iter().enumerate().rev() {
                    let who = if e.actor == "agent" {
                        RichText::new("Ajan").color(Color32::from_rgb(150, 110, 230))
                    } else {
                        RichText::new("Siz").color(Color32::from_rgb(90, 170, 230))
                    };
                    ui.horizontal(|ui| {
                        ui.label(who);
                        let text = format!("{} {} · {}", time_of(e.time_unix_ms), e.op, e.summary);
                        let label = if e.active {
                            RichText::new(text)
                        } else {
                            RichText::new(text).strikethrough().weak()
                        };
                        let r = ui.label(label);
                        if e.active {
                            // Undo back to just after this operation.
                            let after = active.iter().filter(|&&j| j > i).count();
                            if after > 0
                                && r.on_hover_text(format!(
                                    "Sağ tık: buraya kadar geri al ({after} işlem)"
                                ))
                                .secondary_clicked()
                                && !busy
                            {
                                undo_n = Some(after);
                            }
                        }
                    });
                }
            });
        if let Some(n) = undo_n {
            self.undo(n);
        } else if let Some(n) = redo_n {
            self.redo(n);
        }
    }

    // ----- Delivery check ------------------------------------------------

    pub(super) fn check_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut run = false;
        let mut focus: Option<(Option<u32>, [f64; 4])> = None;
        let busy = p.studio.busy.is_some();
        if ui
            .add_enabled(!busy, egui::Button::new("Kontrol et"))
            .clicked()
        {
            run = true;
        }
        let area = |pt2: f64| p.studio.area(pt2);
        if let Some(r) = &p.studio.check {
            let (text, colour) = if r.ok {
                (
                    "Hazır: boyanmamış bölge yok",
                    Color32::from_rgb(60, 170, 90),
                )
            } else {
                ("Eksikler var", Color32::from_rgb(220, 130, 40))
            };
            ui.colored_label(colour, RichText::new(text).strong());
            ui.label(format!(
                "{} / {} bölge boyalı · {} korumalı",
                r.painted_regions, r.regions, r.protected_regions
            ));
            for w in &r.warnings {
                ui.colored_label(Color32::from_rgb(220, 130, 40), w);
            }
            egui::ScrollArea::vertical().id_salt("check").auto_shrink([false, false]).show(ui, |ui| {
                if !r.unpainted.is_empty() {
                    ui.strong(format!("Boyanmamış bölgeler ({})", r.unpainted.len()));
                    for u in &r.unpainted {
                        let text = format!("#{} {} · {} · %{:.0} boyalı", u.id, u.kind, area(u.area_pt2), u.painted * 100.0);
                        if ui.link(text).clicked()
                            && let Some(reg) = p.region(u.id)
                        {
                            focus = Some((Some(u.id), reg.bbox_pt));
                        }
                    }
                }
                for k in r.kinds.iter().filter(|k| k.fills.len() > 1) {
                    ui.strong(format!("{} birden çok dolguyla boyanmış", k.kind));
                    for f in &k.fills {
                        ui.label(format!("{}: {} bölge", f.fill, f.regions.len()));
                    }
                }
                if !r.white_islands.is_empty() {
                    ui.strong(format!("Beyaz adacıklar ({} / {})", r.white_islands.len(), r.white_islands_total));
                    ui.weak("Boyanın içinde kalan, bölge olmayan küçük kağıt alanları; daha küçük en küçük bölge ile yeniden analiz edin.");
                    for (i, w) in r.white_islands.iter().enumerate() {
                        if ui.link(format!("{}. {}", i + 1, area(w.area_pt2))).clicked() {
                            focus = Some((None, w.bbox_pt));
                        }
                    }
                }
            });
        } else {
            ui.weak("Boyanmamış bölgeleri, beyaz adacıkları ve tek dolgu olması gereken türleri listeler.");
        }
        let _ = Self::busy_line(ui, p);
        if let Some((id, bbox)) = focus {
            p.zoom_to = Some(bbox);
            match id {
                Some(id) => {
                    p.selection.apply([id], crate::selection::Combine::Replace);
                    p.studio.island = None;
                }
                None => p.studio.island = Some(bbox),
            }
        }
        if run {
            let dir = p.dir.clone();
            let page = p.page;
            self.run_task(
                "Teslim kontrolü",
                false,
                None,
                Box::new(move |e: &planpaint::Engine| {
                    e.delivery_check(&dir, page, *BUDGET)
                        .map(|r| Outcome::Delivery(Box::new(r)))
                        .map_err(|e| e.to_string())
                }),
            );
        }
    }

    // ----- Scale ---------------------------------------------------------

    pub(super) fn scale_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut action: Option<(&'static str, Task)> = None;
        let mut find = false;
        ui.heading("Ölçek");
        match &p.studio.scale {
            Some(s) => {
                ui.label(RichText::new(format!("1 : {:.0}", s.denominator)).strong());
                ui.weak(format!("kaynak: {} · {}", s.source, s.op));
            }
            None => {
                ui.colored_label(Color32::from_rgb(220, 130, 40), "Bu sayfanın ölçeği yok.");
                ui.weak("Malzemeler gerçek boyutlu karolarla döşenir; bunun için ölçek gerekir.");
            }
        }
        let busy = p.studio.busy.is_some();
        let (dir, page) = (p.dir.clone(), p.page);
        let set = |d: f64, source: RatioSource| -> Task {
            let dir = dir.clone();
            Box::new(move |e: &planpaint::Engine| {
                let scale = planpaint::ratio(d, source).map_err(|e| e.to_string())?;
                let r = e
                    .set_scale(&dir, Actor::User, page, scale, None)
                    .map_err(|e| e.to_string())?;
                Ok(Outcome::Message(format!(
                    "Ölçek 1:{:.0} ({})",
                    r.denominator, r.op
                )))
            })
        };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for d in [20.0, 50.0, 100.0, 200.0] {
                if ui
                    .add_enabled(!busy, egui::Button::new(format!("1:{d:.0}")))
                    .clicked()
                {
                    action = Some(("Ölçek", set(d, RatioSource::Declared)));
                }
            }
        });
        if ui
            .add_enabled(!busy, egui::Button::new("Plandaki ölçek notunu bul"))
            .clicked()
        {
            find = true;
        }
        let mut zoom = None;
        for h in &p.studio.hints {
            ui.horizontal(|ui| {
                if ui
                    .link(format!("\"{}\" → 1:{}", h.text, h.denominator))
                    .clicked()
                {
                    zoom = Some(h.bbox_pt);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("Uygula").small())
                    .clicked()
                {
                    action = Some((
                        "Ölçek",
                        set(f64::from(h.denominator), RatioSource::Detected),
                    ));
                }
            });
        }
        ui.separator();
        ui.strong("İki noktayla ölç");
        ui.weak("Ölçüsü bilinen bir duvarın iki ucuna tıklayın, gerçek uzunluğu girin.");
        if ui
            .selectable_label(p.tool == Tool::Calibrate, "Noktaları seç")
            .clicked()
        {
            p.tool = if p.tool == Tool::Calibrate {
                Tool::Select
            } else {
                Tool::Calibrate
            };
            p.studio.calibration.clear();
        }
        ui.horizontal(|ui| {
            ui.label(format!("{} / 2 nokta", p.studio.calibration.len()));
            ui.add(
                egui::DragValue::new(&mut p.studio.calibration_m)
                    .range(0.01..=1000.0)
                    .speed(0.01)
                    .suffix(" m"),
            );
        });
        if p.studio.calibration.len() == 2
            && ui
                .add_enabled(!busy, egui::Button::new("Ölçeği ayarla"))
                .clicked()
        {
            let (a, b, len) = (
                p.studio.calibration[0],
                p.studio.calibration[1],
                p.studio.calibration_m,
            );
            let dir = p.dir.clone();
            action = Some((
                "Ölçek",
                Box::new(move |e: &planpaint::Engine| {
                    let scale = planpaint::calibration(a, b, len).map_err(|e| e.to_string())?;
                    let r = e
                        .set_scale(&dir, Actor::User, page, scale, None)
                        .map_err(|e| e.to_string())?;
                    Ok(Outcome::Message(format!(
                        "Ölçek 1:{:.1} ({})",
                        r.denominator, r.op
                    )))
                }),
            ));
            p.tool = Tool::Select;
            p.studio.calibration.clear();
        }
        let _ = Self::busy_line(ui, p);
        if let Some(b) = zoom {
            p.zoom_to = Some(b);
        }
        if find {
            self.run_task(
                "Ölçek notu",
                false,
                None,
                Box::new(move |e: &planpaint::Engine| {
                    e.scale_hints(&dir, page)
                        .map(Outcome::Hints)
                        .map_err(|e| e.to_string())
                }),
            );
        } else if let Some((what, task)) = action {
            self.run_task(what, true, None, task);
        }
    }

    // ----- Export --------------------------------------------------------

    pub(super) fn export_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let x = &mut p.studio.export;
        let mut go = false;
        ui.heading("Dışa aktar");
        ui.horizontal(|ui| {
            for (i, name) in ["PDF", "PNG", "TIFF"].iter().enumerate() {
                ui.selectable_value(&mut x.format, i, *name);
            }
        });
        egui::Grid::new("export").num_columns(2).show(ui, |ui| {
            ui.label("Dosya adı");
            ui.add(egui::TextEdit::singleline(&mut x.stem).desired_width(140.0));
            ui.end_row();
            ui.label("Çözünürlük");
            ui.horizontal(|ui| {
                ui.checkbox(&mut x.dpi_auto, "otomatik");
                ui.add_enabled(
                    !x.dpi_auto,
                    egui::DragValue::new(&mut x.dpi)
                        .range(72..=600)
                        .suffix(" dpi"),
                );
            });
            ui.end_row();
            if x.format == 0 {
                ui.label("Çizgiler");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut x.neutral_ink, true, "nötr gri");
                    ui.selectable_value(&mut x.neutral_ink, false, "özgün renkler");
                });
            } else {
                ui.label("Katmanlar");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut x.drawing, "çizim");
                    ui.checkbox(&mut x.solid, "düz renk");
                    ui.checkbox(&mut x.material, "malzeme");
                });
            }
            ui.end_row();
        });
        let busy = p.studio.busy.is_some();
        if ui
            .add_enabled(
                !busy,
                egui::Button::new("Dışa aktar…").min_size(vec2(120.0, 26.0)),
            )
            .clicked()
        {
            let ext = match x.format {
                0 => "pdf",
                2 => "tiff",
                _ => "png",
            };
            let filter_name = match x.format {
                0 => "PDF",
                2 => "TIFF",
                _ => "PNG",
            };
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(filter_name, &[ext])
                .set_file_name(format!("{}.{ext}", x.stem.trim()))
                .save_file()
            {
                x.save_path = Some(path);
                go = true;
            }
        }
        if let Some(r) = &x.result {
            ui.label(r);
        }
        if let Some(path) = &x.last
            && ui.button("Klasörde göster").clicked()
        {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        let _ = Self::busy_line(ui, p);
        if go {
            let (dir, page) = (p.dir.clone(), p.page);
            let x = &p.studio.export;
            let stem = x.stem.trim().to_string();
            let dpi = (!x.dpi_auto).then_some(x.dpi);
            let (format, neutral) = (x.format, x.neutral_ink);
            let layers = Layers {
                drawing: x.drawing,
                solid: x.solid,
                material: x.material,
                annotations: false,
            };
            let job = Job::new();
            self.run_task(
                "Dışa aktarma",
                false,
                Some(job),
                Box::new(move |e: &planpaint::Engine| {
                    if format == 0 {
                        return e
                            .export_pdf_with(&dir, dpi, &stem, neutral, *BUDGET)
                            .map(|r| Outcome::Pdf(Box::new(r)))
                            .map_err(|e| e.to_string());
                    }
                    let dpi = match dpi {
                        Some(d) => d,
                        None => e
                            .export_dpi(&dir, page, *BUDGET)
                            .map_err(|e| e.to_string())?,
                    };
                    let c = e
                        .compose_layers(&dir, page, Some(dpi), layers, *BUDGET)
                        .map_err(|e| e.to_string())?;
                    let fmt = if format == 1 {
                        ExportFormat::Png
                    } else {
                        ExportFormat::Tiff
                    };
                    let path = c
                        .preview
                        .export_as(&dir, &stem, fmt)
                        .map_err(|e| e.to_string())?;
                    Ok(Outcome::Image {
                        path,
                        quality: Box::new(c.quality),
                    })
                }),
            );
        }
    }

    pub(super) fn agent_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_ref() else {
            return;
        };

        ui.strong("Agent bağla");
        ui.weak("Bir AI aracını bu projeye MCP üzerinden bağlayın.");
        ui.add_space(8.0);

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.to_path_buf()));
        let mcp_exe = exe_dir
            .as_ref()
            .map(|d| d.join("planpaint-mcp.exe"))
            .unwrap_or_else(|| std::path::PathBuf::from("planpaint-mcp.exe"));
        let root = p.dir.parent().unwrap_or(&p.dir);
        let pdfium = exe_dir
            .as_ref()
            .map(|d| d.join("pdfium.dll"))
            .unwrap_or_else(|| std::path::PathBuf::from("pdfium.dll"));

        let mcp_str = mcp_exe.display().to_string().replace('\\', "\\\\");
        let root_str = root.display().to_string().replace('\\', "\\\\");
        let pdfium_str = pdfium.display().to_string().replace('\\', "\\\\");

        ui.strong("Claude Code");
        let claude_cmd = format!(
            "claude mcp add planpaint -- \"{}\" --root \"{}\" --pdfium \"{}\"",
            mcp_exe.display(),
            root.display(),
            pdfium.display()
        );
        ui.add(
            egui::TextEdit::multiline(&mut claude_cmd.as_str())
                .code_editor()
                .desired_rows(2),
        );
        if ui.small_button("Kopyala").clicked() {
            ui.ctx().copy_text(claude_cmd);
        }

        ui.add_space(8.0);
        ui.strong("Claude Desktop");
        let desktop_json = format!(
            "{{\n  \"mcpServers\": {{\n    \"planpaint\": {{\n      \"command\": \"{mcp_str}\",\n      \"args\": [\"--root\", \"{root_str}\", \"--pdfium\", \"{pdfium_str}\"]\n    }}\n  }}\n}}"
        );
        ui.add(
            egui::TextEdit::multiline(&mut desktop_json.as_str())
                .code_editor()
                .desired_rows(5),
        );
        if ui.small_button("Kopyala").clicked() {
            ui.ctx().copy_text(desktop_json);
        }

        ui.add_space(8.0);
        ui.strong("Cursor (.cursor/mcp.json)");
        let cursor_json = format!(
            "{{\n  \"mcpServers\": {{\n    \"planpaint\": {{\n      \"command\": \"{mcp_str}\",\n      \"args\": [\"--root\", \"{root_str}\", \"--pdfium\", \"{pdfium_str}\"]\n    }}\n  }}\n}}"
        );
        ui.add(
            egui::TextEdit::multiline(&mut cursor_json.as_str())
                .code_editor()
                .desired_rows(5),
        );
        if ui.small_button("Kopyala").clicked() {
            ui.ctx().copy_text(cursor_json);
        }

        ui.add_space(12.0);
        ui.separator();
        ui.strong("Agent izinleri");
        ui.weak("• Sadece --root altındaki projeleri görür");
        ui.weak("• Korunan bölgeleri boyayamaz");
        ui.weak("• Kullanıcı işlemlerini geri alamaz");
        ui.weak("• Metin veya etiket eklemez");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_stems_follow_the_engine_rule() {
        assert_eq!(stem_of("Frej Plan 09 (A1)"), "Frej_Plan_09__A1");
        assert_eq!(stem_of("Çatı Katı"), "cati_Kati");
        assert_eq!(stem_of("***"), "plan");
    }

    #[test]
    fn groups_round_trip() {
        let m = parse_groups("floor-hall\t215, 3\nbad line\n-\t9\nglazing\t\n");
        assert_eq!(m.len(), 3);
        assert_eq!(m[&215].as_deref(), Some("floor-hall"));
        assert_eq!(m[&9], None);
        assert_eq!(parse_groups(&render_groups(&m)), m);
    }

    #[test]
    fn material_ids_and_texture_lookup() {
        assert_eq!(
            material_id(Path::new(r"C:\t\Wood068_1K-JPG_Color.jpg")),
            "wood068"
        );
        assert_eq!(material_id(Path::new(r"C:\t\Parke Meşe.png")), "parke-mese");
        let dir = std::env::temp_dir().join(format!("pp-tex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "Wood068_1K-JPG_Roughness.jpg",
            "Wood068_1K-JPG_Color.jpg",
            "Wood06.png",
        ] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        assert_eq!(
            find_texture(&dir, "wood068").unwrap().file_name().unwrap(),
            "Wood068_1K-JPG_Color.jpg"
        );
        assert!(find_texture(&dir, "Marble005").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
