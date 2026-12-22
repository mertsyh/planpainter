//! The application: a start screen with projects, and the project view with
//! the analyze panel, the canvas and the region list (task G2).

mod shapes;
mod studio;

use crate::engine::{Cmd, EngineHandle, Event, Outcome};
use crate::selection::{Combine, Selection};
use crate::settings::{self, Settings};
use crate::viewport::{Camera, Layer, Tiles};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, pos2, vec2};
use planpaint::{
    AnalysisInfo, AnalysisReport, BoxSelect, Job, ProjectInfo, RegionKind, RegionState, RegionView,
    Stage,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Instant, SystemTime};
use studio::{LeftTab, RightTab, Studio};

const SELECT: Color32 = Color32::from_rgb(230, 90, 30);
const HOVER: Color32 = Color32::from_rgb(40, 120, 230);
const MATCH: Color32 = Color32::from_rgb(30, 160, 80);
const BARRIER: Color32 = Color32::from_rgb(210, 30, 60);
const PROPOSAL: Color32 = Color32::from_rgb(240, 150, 0);
const PROTECTED: Color32 = Color32::from_rgb(150, 80, 200);
/// New outlines traced per frame, so selecting hundreds of regions does not
/// stall the UI.
const OUTLINES_PER_FRAME: usize = 24;

fn kind_tr(k: RegionKind) -> &'static str {
    match k {
        RegionKind::Room => "oda",
        RegionKind::Stair => "merdiven",
        RegionKind::Furniture => "mobilya",
        RegionKind::Strip => "şerit",
        RegionKind::Wall => "duvar",
        RegionKind::Symbol => "sembol",
    }
}

fn kind_icon(k: RegionKind) -> &'static str {
    match k {
        RegionKind::Room => "\u{2302}",
        RegionKind::Stair => "\u{2514}",
        RegionKind::Furniture => "\u{25AA}",
        RegionKind::Strip => "\u{2500}",
        RegionKind::Wall => "\u{2590}",
        RegionKind::Symbol => "\u{2726}",
    }
}

const STATES: [RegionState; 4] = [
    RegionState::Candidate,
    RegionState::Fragment,
    RegionState::Merged,
    RegionState::Ink,
];

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    use std::process::Command;
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
}

#[cfg(not(windows))]
fn is_pid_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

fn state_tr(s: RegionState) -> &'static str {
    match s {
        RegionState::Candidate => "aday",
        RegionState::Fragment => "parça",
        RegionState::Merged => "birleşik",
        RegionState::Ink => "mürekkep",
    }
}

fn stage_tr(s: Stage) -> &'static str {
    match s {
        Stage::Rendering => "Sayfa çiziliyor",
        Stage::Segmenting => "Bölgeler bulunuyor",
        Stage::Assessing => "Bölgeler ölçülüyor",
        Stage::Saving => "Kaydediliyor",
        Stage::Composing => "Boyalı sayfa hazırlanıyor",
        Stage::Exporting => "Dışa aktarılıyor",
        Stage::Checking => "Denetleniyor",
    }
}

/// Case- and dotless-i-insensitive form for searching plan words: Turkish
/// `I`/`ı` and `İ`/`i` all match each other ("ÇALIŞMA" and "çalışma").
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

/// The minimum region area of an analysis, from its parameters
/// (`...-min20pt2`).
fn min_area_of(parameters: &str) -> Option<u32> {
    parameters
        .split('-')
        .find_map(|p| p.strip_prefix("min")?.strip_suffix("pt2")?.parse().ok())
}

fn percentile(v: &[f32], q: f32) -> f32 {
    let mut v = v.to_vec();
    v.sort_by(f32::total_cmp);
    v.get(((v.len() as f32 - 1.0) * q).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Barrier,
    /// Two clicks for a scale calibration.
    Calibrate,
    /// Dragging moves the pattern offset of the paint form.
    Offset,
    /// Manual shapes (ADR 0008).
    Rect,
    Polygon,
}

struct Layers {
    drawing: bool,
    paint: bool,
    boundaries: bool,
    ids: bool,
    barriers: bool,
    proposals: bool,
    shapes: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            drawing: true,
            paint: false,
            boundaries: false,
            ids: false,
            barriers: true,
            proposals: false,
            shapes: true,
        }
    }
}

struct Filter {
    kinds: [bool; 6],
    states: [bool; 4],
    text: String,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            kinds: [true, true, false, false, false, false],
            states: [true; 4],
            text: String::new(),
        }
    }
}

struct Running {
    job: Job,
    stage: Option<Stage>,
    started: Instant,
}

/// Scripted zoom and pan for `--bench`.
#[derive(Default)]
pub struct Bench {
    pub frames: u32,
    step: u32,
    interval_ms: Vec<f32>,
    cpu_ms: Vec<f32>,
    incomplete: u32,
    last: Option<Instant>,
}

/// One open page of a project.
struct Project {
    generation: u64,
    dir: PathBuf,
    info: ProjectInfo,
    page: usize,
    size_pt: (f64, f64),
    open_ms: u128,
    opened: Instant,
    first_view_ms: Option<u128>,
    cam: Camera,
    fitted: bool,
    zoom_to: Option<[f64; 4]>,
    tiles: Tiles,
    painted: Layer,
    painted_requested: bool,
    boundaries: Layer,
    /// Hatch over protected regions, and the set it was drawn for.
    hatch: Layer,
    hatch_for: Option<(u64, std::collections::BTreeSet<u32>)>,
    analyses: Vec<AnalysisInfo>,
    view: Option<RegionView>,
    report: Option<AnalysisReport>,
    by_id: HashMap<u32, usize>,
    loading_revision: Option<u64>,
    selection: Selection,
    last_click: Option<Pos2>,
    hover: Option<u32>,
    outlines: HashMap<u32, Vec<Vec<[f32; 2]>>>,
    tool: Tool,
    /// Where the primary drag started, in page points (so zooming or
    /// panning during the drag keeps it under the same spot of the plan).
    drag_from: Option<[f64; 2]>,
    /// The pattern offset when an offset drag started, metres.
    offset_base: [f64; 2],
    barriers: Vec<[f64; 4]>,
    dpi: u32,
    min_area: u32,
    running: Option<Running>,
    studio: Studio,
    shapes: shapes::Shapes,
    /// Modification time of `project.json` when we last loaded.
    known_mtime: Option<SystemTime>,
    /// Last time we polled for external changes.
    last_poll: Instant,
    /// A stale lock was detected (the PID is dead).
    stale_lock: Option<u32>,
}

impl Project {
    fn page_analyses(&self) -> impl Iterator<Item = &AnalysisInfo> {
        self.analyses.iter().filter(move |a| a.page == self.page)
    }

    fn revision(&self) -> Option<u64> {
        self.report.as_ref().map(|r| r.revision)
    }

    fn region(&self, id: u32) -> Option<&planpaint::RegionReport> {
        let r = self.report.as_ref()?;
        r.regions.get(*self.by_id.get(&id)?)
    }

    /// The region under `pos` and its ancestors.
    fn chain_at(&self, cam: &Camera, pos: Pos2) -> Vec<u32> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let [x, y] = cam.to_page(pos);
        v.hit_test(x, y).map(|h| v.ancestors(h)).unwrap_or_default()
    }
}

pub struct App {
    settings: Settings,
    listing: Vec<PathBuf>,
    engine: EngineHandle,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    generation: u64,
    project: Option<Project>,
    layers: Layers,
    filter: Filter,
    busy: Option<String>,
    error: Option<String>,
    adapter: String,
    bench: Option<Bench>,
    cpu_ms: Vec<f32>,
    /// The last task's result, for the status bar.
    notice: Option<String>,
    /// Lock file handle kept open to prevent concurrent instances.
    _lock: Option<std::fs::File>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        pdfium: Option<PathBuf>,
        open: Option<(PathBuf, usize)>,
        bench: Option<Bench>,
    ) -> Self {
        let adapter = cc
            .wgpu_render_state
            .as_ref()
            .map(|s| {
                let i = s.adapter.get_info();
                format!("{} ({:?})", i.name, i.backend)
            })
            .unwrap_or_default();
        eprintln!("adapter {adapter}");
        let (tx, rx) = channel();
        let engine = EngineHandle::start(pdfium, tx.clone(), cc.egui_ctx.clone());
        let settings = Settings::load();
        let listing = settings::projects_in(&settings.root_or_default());
        let mut app = Self {
            settings,
            listing,
            engine,
            tx,
            rx,
            generation: 0,
            project: None,
            layers: Layers::default(),
            filter: Filter::default(),
            busy: None,
            error: None,
            adapter,
            bench,
            cpu_ms: Vec::new(),
            notice: None,
            _lock: None,
        };
        if let Some((dir, page)) = open {
            app.open(dir, page);
        }
        app
    }

    fn open(&mut self, dir: PathBuf, page: usize) {
        let lock_path = dir.join("desktop.lock");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(f) => {
                let _ = std::io::Write::write_all(
                    &mut &f,
                    format!("{}", std::process::id()).as_bytes(),
                );
                self._lock = Some(f);
            }
            Err(_) => {
                let stale = std::fs::read_to_string(&lock_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .is_some_and(|pid| !is_pid_alive(pid));
                if stale {
                    let _ = std::fs::remove_file(&lock_path);
                    if let Ok(f) = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&lock_path)
                    {
                        let _ = std::io::Write::write_all(
                            &mut &f,
                            format!("{}", std::process::id()).as_bytes(),
                        );
                        self._lock = Some(f);
                    }
                } else {
                    self.error = Some("Bu proje başka bir PlanPaint penceresinde açık.".into());
                    return;
                }
            }
        }
        self.generation += 1;
        self.busy = Some(format!("Açılıyor: {}", dir.display()));
        self.error = None;
        self.engine.send(Cmd::Open {
            generation: self.generation,
            dir,
            page,
        });
    }

    fn create(&mut self, pdf: PathBuf) {
        let root = self.settings.root_or_default();
        if let Err(e) = std::fs::create_dir_all(&root) {
            self.error = Some(format!("Proje klasörü oluşturulamadı: {e}"));
            return;
        }
        let dir = settings::new_project_dir(&root, &pdf);
        self.generation += 1;
        self.busy = Some(format!("Proje oluşturuluyor: {}", dir.display()));
        self.error = None;
        self.engine.send(Cmd::Create {
            generation: self.generation,
            pdf,
            dir,
        });
    }

    fn load_revision(&mut self, revision: u64) {
        let Some(p) = &mut self.project else { return };
        p.loading_revision = Some(revision);
        self.engine.send(Cmd::Regions {
            generation: p.generation,
            dir: p.dir.clone(),
            revision,
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Opened {
                    generation,
                    dir,
                    info,
                    page,
                    size_pt,
                    ms,
                } if generation == self.generation => {
                    self.busy = None;
                    let name = info.name.clone();
                    self.settings.touch(&dir);
                    self.settings.save();
                    let analyses = planpaint::analyses(&dir).unwrap_or_default();
                    let newest = analyses
                        .iter()
                        .rev()
                        .find(|a| a.page == page)
                        .map(|a| a.revision);
                    let keep_cam = self
                        .project
                        .as_ref()
                        .filter(|p| p.dir == dir && p.page == page)
                        .map(|p| p.cam);
                    self.project = Some(Project {
                        generation,
                        dir,
                        info,
                        page,
                        size_pt,
                        open_ms: ms,
                        opened: Instant::now(),
                        first_view_ms: None,
                        cam: keep_cam.unwrap_or_default(),
                        fitted: keep_cam.is_some(),
                        zoom_to: None,
                        tiles: Tiles::default(),
                        painted: Layer::default(),
                        painted_requested: false,
                        boundaries: Layer::default(),
                        hatch: Layer::default(),
                        hatch_for: None,
                        analyses,
                        view: None,
                        report: None,
                        by_id: HashMap::new(),
                        loading_revision: None,
                        selection: Selection::default(),
                        last_click: None,
                        hover: None,
                        outlines: HashMap::new(),
                        tool: Tool::Select,
                        drag_from: None,
                        offset_base: [0.0, 0.0],
                        barriers: Vec::new(),
                        dpi: 150,
                        min_area: 20,
                        running: None,
                        studio: Studio::new(&name),
                        shapes: shapes::Shapes::default(),
                        known_mtime: None,
                        last_poll: Instant::now(),
                        stale_lock: None,
                    });
                    if let Some(p) = self.project.as_mut() {
                        p.known_mtime = std::fs::metadata(p.dir.join("project.json"))
                            .and_then(|m| m.modified())
                            .ok();
                    }
                    self.reload_studio();
                    if let Some(r) = newest {
                        self.load_revision(r);
                    }
                }
                Event::Regions {
                    generation,
                    view,
                    report,
                    boundaries,
                } => {
                    let Some(p) = self.project.as_mut().filter(|p| p.generation == generation)
                    else {
                        continue;
                    };
                    if p.loading_revision != Some(report.revision) {
                        continue;
                    }
                    p.loading_revision = None;
                    if let Some(a) = p.analyses.iter().find(|a| a.revision == report.revision) {
                        p.dpi = a.dpi.round() as u32;
                        p.min_area = min_area_of(&a.parameters).unwrap_or(20);
                    }
                    p.by_id = report
                        .regions
                        .iter()
                        .enumerate()
                        .map(|(i, r)| (r.id, i))
                        .collect();
                    p.boundaries = Layer::new(
                        ctx,
                        &format!("bounds-{}", report.revision),
                        boundaries,
                        view.dpi(),
                    );
                    p.outlines.clear();
                    let by_id = &p.by_id;
                    p.selection.retain(|id| by_id.contains_key(&id));
                    p.view = Some(*view);
                    p.report = Some(*report);
                    self.reload_studio();
                }
                Event::Stage(s) => {
                    if let Some(r) = self.project.as_mut().and_then(|p| p.running.as_mut()) {
                        r.stage = Some(s);
                    }
                }
                Event::Analyzed {
                    generation,
                    revision,
                } => {
                    let Some(p) = self.project.as_mut().filter(|p| p.generation == generation)
                    else {
                        continue;
                    };
                    p.running = None;
                    if let Some(rev) = revision {
                        p.analyses = planpaint::analyses(&p.dir).unwrap_or_default();
                        self.load_revision(rev);
                    }
                }
                Event::Tile {
                    generation,
                    key,
                    image,
                } => {
                    if let Some(p) = self.project.as_mut().filter(|p| p.generation == generation) {
                        p.tiles.insert(ctx, key, image);
                    }
                }
                Event::Painted {
                    generation,
                    dpi,
                    chunks,
                } => {
                    if let Some(p) = self.project.as_mut().filter(|p| p.generation == generation) {
                        p.painted = Layer::new(ctx, "painted", chunks, dpi);
                    }
                }
                Event::Error {
                    generation,
                    what,
                    message,
                } => {
                    if generation == 0 || generation == self.generation {
                        self.busy = None;
                        self.error = Some(format!("{what}: {message}"));
                    }
                }
                Event::Opened { .. } => {}
                Event::Done {
                    generation,
                    what,
                    changes,
                    outcome,
                } => self.on_done(generation, what, changes, outcome),
            }
        }
    }

    fn start_screen(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(24.0);
            ui.heading("PlanPaint");
            ui.label("Bir PDF planı açın, analiz edin ve bölgeleri seçin.");
            ui.add_space(16.0);
            let root = self.settings.root_or_default();
            ui.horizontal(|ui| {
                ui.label("Proje klasörü:");
                ui.monospace(root.display().to_string());
                if ui.button("Değiştir…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().set_directory(&root).pick_folder()
                {
                    self.settings.root = Some(dir.clone());
                    self.settings.save();
                    self.listing = settings::projects_in(&dir);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Yeni proje: PDF seç…").clicked()
                    && let Some(pdf) = rfd::FileDialog::new()
                        .add_filter("PDF", &["pdf"])
                        .pick_file()
                {
                    self.create(pdf);
                }
                if ui.button("Proje klasörü aç…").clicked()
                    && let Some(dir) = rfd::FileDialog::new().set_directory(&root).pick_folder()
                {
                    self.open(dir, 0);
                }
                ui.weak("ya da bir PDF'i ya da proje klasörünü pencereye sürükleyin");
            });
            ui.add_space(16.0);
            let mut open = None;
            ui.columns(2, |cols| {
                cols[0].strong("Klasördeki projeler");
                if self.listing.is_empty() {
                    cols[0].weak("Henüz proje yok.");
                }
                for dir in &self.listing {
                    let name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if cols[0].link(name).clicked() {
                        open = Some(dir.clone());
                    }
                }
                cols[1].strong("Son açılanlar");
                for dir in &self.settings.recent {
                    if cols[1].link(dir.display().to_string()).clicked() {
                        open = Some(dir.clone());
                    }
                }
            });
            if let Some(dir) = open {
                self.open(dir, 0);
            }
        });
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            if self.project.is_some() && self.drop_texture(path.clone()) {
                return;
            }
            if path.is_dir() {
                self.open(path, 0);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                self.create(path);
            } else {
                self.error = Some(format!("PDF ya da proje klasörü değil: {}", path.display()));
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut go_home = false;
        let mut page_to = None;
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("←").size(16.0))
                .min_size(vec2(28.0, 24.0)))
                .on_hover_text("Projelere dön")
                .clicked()
            {
                go_home = true;
            }
            ui.separator();
            ui.strong(&p.info.name);
            let pages = p.info.pages.len();
            egui::ComboBox::from_id_salt("page")
                .selected_text(format!("Sayfa {} / {pages}", p.page + 1))
                .show_ui(ui, |ui| {
                    for (i, pg) in p.info.pages.iter().enumerate() {
                        let label = match &pg.error {
                            Some(e) => format!("Sayfa {} (geçersiz: {e})", i + 1),
                            None => format!("Sayfa {}", i + 1),
                        };
                        let r = ui.add_enabled(pg.error.is_none(), egui::Button::selectable(i == p.page, label));
                        if r.clicked() && i != p.page {
                            page_to = Some(i);
                        }
                    }
                });
            ui.separator();
            let tsz = vec2(28.0, 24.0);
            if ui.selectable_label(p.tool == Tool::Select, RichText::new("✧").size(16.0))
                .on_hover_text("Seç\nTıkla: seç · tekrar tıkla: üst bölge · Shift: ekle/çıkar · Ctrl: çıkar\nSürükle: kutu (soldan sağa: tamamen içindekiler, sağdan sola: değenler)")
                .clicked() { p.tool = Tool::Select; }
            if ui.selectable_label(p.tool == Tool::Barrier, RichText::new("╱").size(16.0))
                .on_hover_text("Bariyer\nSürükle: bariyer çiz (Shift: yatay/dikey) · tıkla: kesikli öneriyi kabul et · sağ tık: sil")
                .clicked() { p.tool = Tool::Barrier; }
            if ui.selectable_label(p.tool == Tool::Rect, RichText::new("▭").size(16.0))
                .on_hover_text("Dikdörtgen\nSürükle (Shift: kare)")
                .clicked() { p.tool = Tool::Rect; }
            if ui.selectable_label(p.tool == Tool::Polygon, RichText::new("⬠").size(16.0))
                .on_hover_text("Çokgen\nTıkla; ilk noktaya, Enter'a ya da çift tıklayınca kapanır\nBackspace: son noktayı sil · Shift: 0°/45°/90°")
                .clicked() { p.tool = Tool::Polygon; }
            ui.separator();
            if ui.add(egui::Button::new(RichText::new("\u{229e}").size(16.0))
                .min_size(tsz))
                .on_hover_text("Sayfayı sığdır")
                .clicked()
            {
                p.fitted = false;
            }
            ui.menu_button(RichText::new("\u{2630}").size(16.0), |ui| {
                ui.set_min_width(200.0);
                let l = &mut self.layers;
                ui.checkbox(&mut l.drawing, "Çizim");
                ui.checkbox(&mut l.paint, "Boya");
                ui.checkbox(&mut l.boundaries, "Bölge sınırları");
                ui.checkbox(&mut l.ids, "Bölge numaraları");
                ui.checkbox(&mut l.barriers, "Bariyerler");
                ui.checkbox(&mut l.proposals, "Bariyer önerileri");
                ui.checkbox(&mut l.shapes, "Şekiller");
            }).response.on_hover_text("Katmanlar");
        });
        if go_home {
            self.project = None;
            self.generation += 1;
            self.listing = settings::projects_in(&self.settings.root_or_default());
        } else if let Some(page) = page_to {
            let dir = p.dir.clone();
            self.open(dir, page);
        }
    }

    fn analyze_panel(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut load = None;
        let revs: Vec<(u64, String)> = p
            .page_analyses()
            .map(|a| {
                (
                    a.revision,
                    format!(
                        "Sürüm {} · {:.0} dpi · {} bariyer",
                        a.revision,
                        a.dpi,
                        a.barriers.len()
                    ),
                )
            })
            .collect();
        if revs.is_empty() {
            ui.weak("Bu sayfa henüz analiz edilmedi.");
        } else {
            let current = p.revision();
            let text = revs
                .iter()
                .find(|(r, _)| Some(*r) == current)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| "yükleniyor…".into());
            egui::ComboBox::from_id_salt("revision")
                .selected_text(text)
                .width(230.0)
                .show_ui(ui, |ui| {
                    for (r, t) in revs.iter().rev() {
                        if ui.selectable_label(Some(*r) == current, t).clicked()
                            && Some(*r) != current
                        {
                            load = Some(*r);
                        }
                    }
                });
        }
        ui.add_space(8.0);
        egui::Grid::new("analyze-settings").num_columns(2).show(ui, |ui| {
            ui.label("Çözünürlük");
            ui.add(egui::DragValue::new(&mut p.dpi).range(72..=600).suffix(" dpi"));
            ui.end_row();
            ui.label("En küçük bölge");
            ui.add(egui::DragValue::new(&mut p.min_area).range(1..=10_000).suffix(" pt²"))
                .on_hover_text("Daha küçük değer, merdiven basamağı ve sandalye gibi küçük şekilleri de bölge yapar");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong(format!("Bariyerler ({})", p.barriers.len()));
            if !p.barriers.is_empty() && ui.small_button("Tümünü sil").clicked() {
                p.barriers.clear();
                let dir = p.dir.clone();
                let page = p.page;
                let gn = p.generation;
                self.engine.send(Cmd::Run {
                    generation: gn,
                    what: "Bariyer",
                    job: None,
                    changes: true,
                    task: Box::new(move |_| {
                        planpaint::clear_barriers(&dir, planpaint::Actor::User, page, None)
                            .map_err(|e| e.to_string())?;
                        Ok(Outcome::Message(String::new()))
                    }),
                });
            }
        });
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("barriers")
            .max_height(140.0)
            .show(ui, |ui| {
                for (i, b) in p.barriers.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let len = ((b[2] - b[0]).powi(2) + (b[3] - b[1]).powi(2)).sqrt();
                        ui.label(format!("{}. {:.0} pt", i + 1, len));
                        if ui.small_button("Sil").clicked() {
                            remove = Some(i);
                        }
                    });
                }
            });
        if let Some(i) = remove {
            let b = p.barriers.remove(i);
            let dir = p.dir.clone();
            let page = p.page;
            let gn = p.generation;
            self.engine.send(Cmd::Run {
                generation: gn,
                what: "Bariyer",
                job: None,
                changes: true,
                task: Box::new(move |_| {
                    planpaint::remove_barrier(
                        &dir,
                        planpaint::Actor::User,
                        page,
                        [b[0], b[1]],
                        [b[2], b[3]],
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(Outcome::Message(String::new()))
                }),
            });
        }
        if p.barriers.is_empty() {
            ui.weak("Bir odadan taşan bölgeyi ayırmak için \"Bariyer çiz\" ile kapı açıklığına çizgi çekin.");
        }
        ui.add_space(10.0);
        match &p.running {
            Some(r) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(r.stage.map(stage_tr).unwrap_or("Başlıyor"));
                    ui.weak(format!("{:.0} s", r.started.elapsed().as_secs_f32()));
                });
                if ui.button("İptal").clicked() {
                    r.job.cancel();
                }
            }
            None => {
                if ui
                    .add(egui::Button::new("Analiz et").min_size(vec2(120.0, 28.0)))
                    .clicked()
                {
                    let tx = self.tx.clone();
                    let ctx = ui.ctx().clone();
                    let job = Job::with_events(move |s| {
                        let _ = tx.send(Event::Stage(s));
                        ctx.request_repaint();
                    });
                    p.running = Some(Running {
                        job: job.clone(),
                        stage: None,
                        started: Instant::now(),
                    });
                    self.engine.send(Cmd::Analyze {
                        generation: p.generation,
                        dir: p.dir.clone(),
                        page: p.page,
                        dpi: p.dpi,
                        min_area_pt2: p.min_area,
                        job,
                    });
                }
            }
        }
        if let Some(r) = load {
            self.load_revision(r);
        }
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut p.studio.left, LeftTab::Analyze, "⬡ Analiz");
            ui.selectable_value(&mut p.studio.left, LeftTab::Scale, "⌗ Ölçek");
            ui.selectable_value(&mut p.studio.left, LeftTab::Export, "↗ Aktar");
            ui.selectable_value(&mut p.studio.left, LeftTab::Agent, "⚡ Agent");
        });
        ui.separator();
        match p.studio.left {
            LeftTab::Analyze => self.analyze_panel(ui),
            LeftTab::Scale => self.scale_tab(ui),
            LeftTab::Export => self.export_tab(ui),
            LeftTab::Agent => self.agent_tab(ui),
        }
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut p.studio.right, RightTab::Regions, "▦ Bölgeler");
            ui.selectable_value(&mut p.studio.right, RightTab::Paint, "◉ Boya");
            ui.selectable_value(&mut p.studio.right, RightTab::Style, "◧ Stil");
            ui.selectable_value(&mut p.studio.right, RightTab::History, "↺ Geçmiş");
            ui.selectable_value(&mut p.studio.right, RightTab::Check, "✓ Kontrol");
            ui.selectable_value(&mut p.studio.right, RightTab::Shapes, "△ Şekil");
        });
        ui.separator();
        match p.studio.right {
            RightTab::Regions => self.region_list(ui),
            RightTab::Paint => self.paint_tab(ui),
            RightTab::Style => self.style_tab(ui),
            RightTab::History => self.history_tab(ui),
            RightTab::Check => self.check_tab(ui),
            RightTab::Shapes => self.shape_tab(ui),
        }
    }

    fn region_list(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let f = &mut self.filter;
        let Some(report) = &p.report else {
            ui.weak(if p.loading_revision.is_some() {
                "Yükleniyor…"
            } else {
                "Analiz yok."
            });
            return;
        };
        // Painted region ids derived from active history paint operations.
        let painted: std::collections::BTreeSet<u32> = p
            .studio
            .history
            .as_ref()
            .map(|h| {
                h.operations
                    .iter()
                    .filter(|e| e.active && (e.kind == "paint_solid" || e.kind == "paint_material"))
                    .flat_map(|e| e.regions.iter().copied())
                    .collect()
            })
            .unwrap_or_default();

        ui.add(
            egui::TextEdit::singleline(&mut f.text)
                .hint_text("Ara (ör. ofis)")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            for (i, k) in RegionKind::ALL.iter().enumerate() {
                let label = format!("{} {}", kind_icon(*k), kind_tr(*k));
                ui.toggle_value(&mut f.kinds[i], label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, s) in STATES.iter().enumerate() {
                ui.toggle_value(&mut f.states[i], state_tr(*s));
            }
        });
        let needle = fold(f.text.trim());
        let shown: Vec<usize> = report
            .regions
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                let k = RegionKind::ALL
                    .iter()
                    .position(|k| *k == r.kind)
                    .unwrap_or(0);
                let s = STATES.iter().position(|s| *s == r.state).unwrap_or(0);
                f.kinds[k]
                    && f.states[s]
                    && (needle.is_empty() || r.words.iter().any(|w| fold(w).contains(&needle)))
            })
            .map(|(i, _)| i)
            .collect();
        let n_painted = shown
            .iter()
            .filter(|&&i| painted.contains(&report.regions[i].id))
            .count();
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} gösterilen · {} boyalı / {}",
                shown.len(),
                n_painted,
                report.regions.len()
            ));
            if ui.small_button("Hepsini seç").clicked() {
                p.selection.apply(
                    shown.iter().map(|&i| report.regions[i].id),
                    Combine::Replace,
                );
            }
            if ui
                .small_button("✕")
                .on_hover_text("Seçimi temizle")
                .clicked()
            {
                p.selection.clear();
            }
        });
        ui.separator();
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("regions")
            .auto_shrink([false, false])
            .show_rows(ui, row_h, shown.len(), |ui, range| {
                for &i in &shown[range] {
                    let r = &report.regions[i];
                    let is_painted = painted.contains(&r.id);
                    let is_protected = p.studio.protected.contains(&r.id);
                    let selected = p.selection.contains(r.id);
                    ui.horizontal(|ui| {
                        // Paint status dot.
                        let (dot_rect, _) =
                            ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                        if is_painted {
                            ui.painter().circle_filled(
                                dot_rect.center(),
                                4.0,
                                Color32::from_rgb(80, 190, 100),
                            );
                        } else {
                            ui.painter().circle_stroke(
                                dot_rect.center(),
                                4.0,
                                Stroke::new(1.0, Color32::from_gray(140)),
                            );
                        }
                        if is_protected {
                            ui.painter().circle_stroke(
                                dot_rect.center(),
                                5.0,
                                Stroke::new(1.5, PROTECTED),
                            );
                        }
                        let icon = kind_icon(r.kind);
                        let words = if r.words.is_empty() {
                            String::new()
                        } else {
                            let w = r.words.join(" ");
                            if w.chars().count() > 20 {
                                let trunc: String = w.chars().take(18).collect();
                                format!(" {trunc}…")
                            } else {
                                format!(" {w}")
                            }
                        };
                        let text = format!("{icon} #{}{words}", r.id);
                        let resp = ui.selectable_label(selected, text);
                        if resp.clicked() {
                            clicked = Some((r.id, r.bbox_pt, ui.input(|i| i.modifiers)));
                        }
                        if resp.hovered() {
                            p.hover = Some(r.id);
                        }
                    });
                }
            });
        if let Some((id, bbox, m)) = clicked {
            if m.command || m.shift {
                let mut s = p.selection.clone();
                s.click(&[id], Combine::Add, false);
                p.selection = s;
            } else {
                p.selection.apply([id], Combine::Replace);
                p.zoom_to = Some(bbox);
            }
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(p) = &self.project {
                if let Some(pos) = ui.ctx().pointer_hover_pos() {
                    let [x, y] = p.cam.to_page(pos);
                    ui.label(format!("x {x:.1}  y {y:.1} pt"));
                    ui.separator();
                }
                if !p.selection.is_empty() {
                    let area: f64 = p
                        .selection
                        .ids()
                        .iter()
                        .filter_map(|&id| p.region(id))
                        .map(|r| r.area_pt2)
                        .sum();
                    ui.label(format!(
                        "{} bölge seçili · {}",
                        p.selection.len(),
                        p.studio.area(area)
                    ));
                    ui.separator();
                }
                ui.weak(format!(
                    "PDF {} ms · ilk görüntü {} · karolar {} · arayüz p95 {:.1} ms",
                    p.open_ms,
                    p.first_view_ms
                        .map(|m| format!("{m} ms"))
                        .unwrap_or_else(|| "…".into()),
                    p.tiles.len(),
                    percentile(&self.cpu_ms, 0.95)
                ));
            }
            if let Some(b) = &self.busy {
                ui.spinner();
                ui.label(b);
            }
            if let Some(n) = self.notice.clone() {
                ui.colored_label(Color32::from_rgb(90, 180, 110), n);
                if ui.small_button("✕").clicked() {
                    self.notice = None;
                }
            }
            ui.weak(&self.adapter);
            if let Some(pid) = self.project.as_ref().and_then(|p| p.stale_lock) {
                ui.colored_label(
                    Color32::from_rgb(220, 160, 40),
                    format!("Eski kilit (pid {pid})"),
                );
                if ui.small_button("Kaldır").clicked()
                    && let Some(p) = self.project.as_mut()
                {
                    let _ = planpaint::remove_stale_lock(&p.dir);
                    p.stale_lock = None;
                }
                ui.separator();
            }
            if let Some(e) = self.error.clone() {
                ui.colored_label(Color32::from_rgb(200, 60, 40), e);
                if ui.small_button("✕").clicked() {
                    self.error = None;
                }
            }
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let page_box = [0.0, 0.0, p.size_pt.0, p.size_pt.1];
        if !p.fitted {
            p.cam.fit(rect, page_box);
            p.fitted = true;
        }
        if let Some(b) = p.zoom_to.take() {
            let pad = 0.3 * (b[2] - b[0]).max(b[3] - b[1]);
            p.cam
                .fit(rect, [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]);
        }
        let (mods, space) = ui.input(|i| (i.modifiers, i.key_down(egui::Key::Space)));

        // Scripted motion for --bench, once the first view is complete.
        if let Some(b) = self.bench.as_mut().filter(|_| p.first_view_ms.is_some()) {
            let c = rect.center();
            let (zoom, pan) = match b.step {
                s if s < b.frames / 3 => (1.012_f32, egui::Vec2::ZERO),
                s if s < 2 * b.frames / 3 => {
                    let a =
                        (s - b.frames / 3) as f32 / (b.frames / 3) as f32 * std::f32::consts::TAU;
                    (1.0, vec2(a.cos(), a.sin()) * 12.0)
                }
                _ => (1.0 / 1.012, egui::Vec2::ZERO),
            };
            p.cam.zoom_at(c, zoom);
            p.cam.origin += pan;
        }

        // Pan: middle or right drag, or Space with the left button.
        let pan = response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
            || (space && response.dragged_by(egui::PointerButton::Primary));
        if pan {
            p.cam.origin += response.drag_delta();
        }
        if let Some(pos) = response.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let factor = ui.input(|i| i.zoom_delta()) * (scroll / 400.0).exp();
            if (factor - 1.0).abs() > 1e-4 {
                p.cam.zoom_at(pos, factor);
            }
        }

        // Drawing.
        let ppp = ui.ctx().pixels_per_point();
        let (missing, complete) = if self.layers.drawing {
            p.tiles.draw(&painter, &p.cam, rect, p.size_pt, ppp)
        } else {
            painter.rect_filled(rect, 0.0, Color32::from_gray(60));
            painter.rect_filled(p.cam.rect(page_box), 0.0, Color32::WHITE);
            (Vec::new(), true)
        };
        self.engine.want_tiles(p.generation, missing);
        if self.layers.paint {
            if !p.painted_requested {
                p.painted_requested = true;
                self.engine.send(Cmd::Painted {
                    generation: p.generation,
                    dir: p.dir.clone(),
                    page: p.page,
                });
            }
            p.painted.draw(&painter, &p.cam);
        }
        if self.layers.boundaries {
            p.boundaries.draw(&painter, &p.cam);
        }
        if let (Some(v), Some(r)) = (&p.view, &p.report) {
            let key = (r.revision, p.studio.protected.clone());
            if p.hatch_for.as_ref() != Some(&key) {
                p.hatch = Layer::new(
                    ui.ctx(),
                    &format!("hatch-{}-{}", r.revision, key.1.len()),
                    crate::engine::hatch(v, &key.1),
                    v.dpi(),
                );
                p.hatch_for = Some(key);
            }
            p.hatch.draw(&painter, &p.cam);
        }
        if complete && p.first_view_ms.is_none() && self.layers.drawing {
            let ms = p.opened.elapsed().as_millis() + p.open_ms;
            p.first_view_ms = Some(ms);
            eprintln!("first full view after {ms} ms");
        }
        if let Some(b) = self.bench.as_mut()
            && p.first_view_ms.is_some()
            && !complete
        {
            b.incomplete += 1;
        }

        // Interaction.
        let hover_chain = response
            .hover_pos()
            .map(|pos| p.chain_at(&p.cam, pos))
            .unwrap_or_default();
        if response.hovered() {
            p.hover = hover_chain.first().copied();
        }
        let primary_drag = !space && !pan;
        match p.tool {
            Tool::Select => {
                // --- shape editing drags (G5) ---
                // Drag start: check for handle/vertex/shape hit before box select.
                if response.drag_started_by(egui::PointerButton::Primary) && primary_drag {
                    let press = ui
                        .input(|i| i.pointer.press_origin())
                        .or(response.interact_pointer_pos());
                    if let Some(pos) = press {
                        if let Some((id, handle, bbox)) = p.shapes.hit_handle(pos, &p.cam) {
                            p.shapes.resize = Some(shapes::RectResize {
                                id,
                                handle,
                                original: bbox,
                                start_page: p.cam.to_page(pos),
                            });
                        } else if let Some((id, idx, pts)) = p.shapes.hit_vertex(pos, &p.cam) {
                            p.shapes.vertex_drag = Some(shapes::VertexDrag {
                                id,
                                vertex_idx: idx,
                                original_points: pts,
                            });
                        } else if !p.shapes.selected.is_empty()
                            && p.shapes
                                .hit(p.cam.to_page(pos))
                                .is_some_and(|id| p.shapes.selected.contains(&id))
                        {
                            let page = p.cam.to_page(pos);
                            let originals: Vec<(u32, planpaint::ShapeGeometry)> = p
                                .shapes
                                .selected
                                .iter()
                                .filter_map(|&id| {
                                    let s = p.shapes.get(id)?;
                                    let g = if s.kind == "rect" {
                                        let b = s.bbox_pt;
                                        planpaint::ShapeGeometry::Rect {
                                            x0: b[0],
                                            y0: b[1],
                                            x1: b[2],
                                            y1: b[3],
                                        }
                                    } else {
                                        planpaint::ShapeGeometry::Polygon {
                                            points: s.points.clone(),
                                        }
                                    };
                                    Some((id, g))
                                })
                                .collect();
                            p.shapes.drag = Some(shapes::ShapeDrag {
                                start_page: page,
                                originals,
                            });
                        } else {
                            p.drag_from = Some(p.cam.to_page(pos));
                        }
                    }
                }
                // During drag: preview.
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some(ref rd) = p.shapes.resize {
                        let cur = p.cam.to_page(pos);
                        let b = shapes::apply_handle(
                            rd.handle,
                            rd.original,
                            rd.start_page,
                            cur,
                            mods.shift,
                        );
                        let pts = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
                        let screen: Vec<Pos2> = pts.iter().map(|&q| p.cam.to_screen(q)).collect();
                        let mut ring = screen.clone();
                        ring.push(screen[0]);
                        painter.add(egui::Shape::line(
                            ring,
                            Stroke::new(2.0, shapes::SHAPE_SELECTED_PUB),
                        ));
                    }
                    if let Some(ref vd) = p.shapes.vertex_drag {
                        let cur = p.cam.to_page(pos);
                        let mut pts = vd.original_points.clone();
                        pts[vd.vertex_idx] = cur;
                        let screen: Vec<Pos2> = pts.iter().map(|&q| p.cam.to_screen(q)).collect();
                        let mut ring = screen.clone();
                        ring.push(screen[0]);
                        painter.add(egui::Shape::line(
                            ring,
                            Stroke::new(2.0, shapes::SHAPE_SELECTED_PUB),
                        ));
                    }
                    if let Some(ref sd) = p.shapes.drag {
                        let cur = p.cam.to_page(pos);
                        let dx = cur[0] - sd.start_page[0];
                        let dy = cur[1] - sd.start_page[1];
                        let (dx, dy) = if mods.shift {
                            if dx.abs() >= dy.abs() {
                                (dx, 0.0)
                            } else {
                                (0.0, dy)
                            }
                        } else {
                            (dx, dy)
                        };
                        for (_, g) in &sd.originals {
                            let moved = shapes::translate_geometry(g, dx, dy);
                            let pts = moved.ring();
                            let screen: Vec<Pos2> =
                                pts.iter().map(|&q| p.cam.to_screen(q)).collect();
                            let mut ring = screen.clone();
                            ring.push(screen[0]);
                            painter.add(egui::Shape::line(
                                ring,
                                Stroke::new(2.0, shapes::SHAPE_SELECTED_PUB),
                            ));
                        }
                    }
                }
                // Drag end: commit.
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some(rd) = p.shapes.resize.take() {
                            let cur = p.cam.to_page(pos);
                            let b = shapes::apply_handle(
                                rd.handle,
                                rd.original,
                                rd.start_page,
                                cur,
                                mods.shift,
                            );
                            let geometry = planpaint::ShapeGeometry::Rect {
                                x0: b[0],
                                y0: b[1],
                                x1: b[2],
                                y1: b[3],
                            };
                            let dir = p.dir.clone();
                            let id = rd.id;
                            let gn = p.generation;
                            p.studio.busy = Some(("Yeniden boyutlandır", Instant::now(), None));
                            self.engine.send(Cmd::Run {
                                generation: gn,
                                what: "Yeniden boyutlandır",
                                job: None,
                                changes: true,
                                task: Box::new(move |_| {
                                    planpaint::transform_shape(
                                        &dir,
                                        planpaint::Actor::User,
                                        id,
                                        geometry,
                                        None,
                                        None,
                                        None,
                                    )
                                    .map_err(|e| e.to_string())?;
                                    Ok(Outcome::Message(format!(
                                        "Şekil {id} yeniden boyutlandırıldı"
                                    )))
                                }),
                            });
                        } else if let Some(vd) = p.shapes.vertex_drag.take() {
                            let cur = p.cam.to_page(pos);
                            let mut pts = vd.original_points;
                            pts[vd.vertex_idx] = cur;
                            let geometry = planpaint::ShapeGeometry::Polygon { points: pts };
                            let dir = p.dir.clone();
                            let id = vd.id;
                            let gn = p.generation;
                            p.studio.busy = Some(("Köşe taşı", Instant::now(), None));
                            self.engine.send(Cmd::Run {
                                generation: gn,
                                what: "Köşe taşı",
                                job: None,
                                changes: true,
                                task: Box::new(move |_| {
                                    planpaint::transform_shape(
                                        &dir,
                                        planpaint::Actor::User,
                                        id,
                                        geometry,
                                        None,
                                        None,
                                        None,
                                    )
                                    .map_err(|e| e.to_string())?;
                                    Ok(Outcome::Message(format!("Şekil {id} köşe güncellendi")))
                                }),
                            });
                        } else if let Some(sd) = p.shapes.drag.take() {
                            let cur = p.cam.to_page(pos);
                            let dx = cur[0] - sd.start_page[0];
                            let dy = cur[1] - sd.start_page[1];
                            let (dx, dy) = if mods.shift {
                                if dx.abs() >= dy.abs() {
                                    (dx, 0.0)
                                } else {
                                    (0.0, dy)
                                }
                            } else {
                                (dx, dy)
                            };
                            if dx.abs() > 0.1 || dy.abs() > 0.1 {
                                let pairs: Vec<(u32, planpaint::ShapeGeometry)> = sd
                                    .originals
                                    .into_iter()
                                    .map(|(id, g)| (id, shapes::translate_geometry(&g, dx, dy)))
                                    .collect();
                                let dir = p.dir.clone();
                                let gn = p.generation;
                                p.studio.busy = Some(("Şekil taşı", Instant::now(), None));
                                self.engine.send(Cmd::Run {
                                    generation: gn,
                                    what: "Şekil taşı",
                                    job: None,
                                    changes: true,
                                    task: Box::new(move |_| {
                                        for (id, geometry) in pairs {
                                            planpaint::transform_shape(
                                                &dir,
                                                planpaint::Actor::User,
                                                id,
                                                geometry,
                                                None,
                                                None,
                                                None,
                                            )
                                            .map_err(|e| e.to_string())?;
                                        }
                                        Ok(Outcome::Message("Şekiller taşındı".into()))
                                    }),
                                });
                            }
                        } else if let (Some(a), Some(b)) =
                            (p.drag_from.take().map(|q| p.cam.to_screen(q)), Some(pos))
                            && let Some(v) = &p.view
                        {
                            let [x0, y0] = p.cam.to_page(a);
                            let [x1, y1] = p.cam.to_page(b);
                            let mode = if b.x >= a.x {
                                BoxSelect::Inside
                            } else {
                                BoxSelect::Touching
                            };
                            let ids = v.hit_test_rect([x0, y0, x1, y1], mode);
                            let combine = if mods.command {
                                Combine::Remove
                            } else if mods.shift {
                                Combine::Add
                            } else {
                                Combine::Replace
                            };
                            p.selection.apply(
                                ids.into_iter().filter(|id| p.by_id.contains_key(id)),
                                combine,
                            );
                        }
                    } else {
                        p.shapes.cancel_drag();
                        p.drag_from = None;
                    }
                }
                // Box select preview (only when no shape drag is active).
                if !p.shapes.dragging()
                    && let (Some(a), Some(b)) = (
                        p.drag_from.map(|q| p.cam.to_screen(q)),
                        response.interact_pointer_pos(),
                    )
                {
                    let r = Rect::from_two_pos(a, b);
                    let inside_sel = b.x >= a.x;
                    let colour = if inside_sel { HOVER } else { MATCH };
                    painter.rect_filled(r, 0.0, colour.gamma_multiply(0.08));
                    if inside_sel {
                        painter.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(1.0, colour),
                            egui::StrokeKind::Inside,
                        );
                    } else {
                        for s in egui::Shape::dashed_line(
                            &[
                                r.left_top(),
                                r.right_top(),
                                r.right_bottom(),
                                r.left_bottom(),
                                r.left_top(),
                            ],
                            Stroke::new(1.0, colour),
                            6.0,
                            4.0,
                        ) {
                            painter.add(s);
                        }
                    }
                }
                // Arrow keys: move selected shapes.
                if !p.shapes.selected.is_empty() {
                    let step = if mods.ctrl {
                        0.25
                    } else if mods.shift {
                        10.0
                    } else {
                        1.0
                    };
                    let mut dx = 0.0f64;
                    let mut dy = 0.0f64;
                    ui.input(|i| {
                        if i.key_pressed(egui::Key::ArrowLeft) {
                            dx -= step;
                        }
                        if i.key_pressed(egui::Key::ArrowRight) {
                            dx += step;
                        }
                        if i.key_pressed(egui::Key::ArrowUp) {
                            dy -= step;
                        }
                        if i.key_pressed(egui::Key::ArrowDown) {
                            dy += step;
                        }
                    });
                    if dx != 0.0 || dy != 0.0 {
                        let pairs: Vec<(u32, planpaint::ShapeGeometry)> = p
                            .shapes
                            .selected
                            .iter()
                            .filter_map(|&id| {
                                let s = p.shapes.get(id)?;
                                let g = if s.kind == "rect" {
                                    let b = s.bbox_pt;
                                    planpaint::ShapeGeometry::Rect {
                                        x0: b[0],
                                        y0: b[1],
                                        x1: b[2],
                                        y1: b[3],
                                    }
                                } else {
                                    planpaint::ShapeGeometry::Polygon {
                                        points: s.points.clone(),
                                    }
                                };
                                Some((id, shapes::translate_geometry(&g, dx, dy)))
                            })
                            .collect();
                        let dir = p.dir.clone();
                        let gn = p.generation;
                        p.studio.busy = Some(("Şekil taşı", Instant::now(), None));
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Şekil taşı",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                for (id, geometry) in pairs {
                                    planpaint::transform_shape(
                                        &dir,
                                        planpaint::Actor::User,
                                        id,
                                        geometry,
                                        None,
                                        None,
                                        None,
                                    )
                                    .map_err(|e| e.to_string())?;
                                }
                                Ok(Outcome::Message("Şekiller taşındı".into()))
                            }),
                        });
                    }
                    // Ctrl+D: duplicate.
                    if ui.input(|i| i.key_pressed(egui::Key::D) && i.modifiers.command) {
                        let shapes_to_dup: Vec<(usize, String, planpaint::ShapeGeometry)> = p
                            .shapes
                            .selected
                            .iter()
                            .filter_map(|&id| {
                                let s = p.shapes.get(id)?;
                                let g = if s.kind == "rect" {
                                    let b = s.bbox_pt;
                                    planpaint::ShapeGeometry::Rect {
                                        x0: b[0] + 10.0,
                                        y0: b[1] + 10.0,
                                        x1: b[2] + 10.0,
                                        y1: b[3] + 10.0,
                                    }
                                } else {
                                    planpaint::ShapeGeometry::Polygon {
                                        points: s
                                            .points
                                            .iter()
                                            .map(|p| [p[0] + 10.0, p[1] + 10.0])
                                            .collect(),
                                    }
                                };
                                Some((s.page, s.name.clone(), g))
                            })
                            .collect();
                        let dir = p.dir.clone();
                        let gn = p.generation;
                        p.studio.busy = Some(("Kopyala", Instant::now(), None));
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Kopyala",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                let mut count = 0;
                                for (page, name, geometry) in shapes_to_dup {
                                    planpaint::create_shape(
                                        &dir,
                                        planpaint::Actor::User,
                                        page,
                                        &name,
                                        0,
                                        geometry,
                                        None,
                                    )
                                    .map_err(|e| e.to_string())?;
                                    count += 1;
                                }
                                Ok(Outcome::Message(format!("{count} şekil kopyalandı")))
                            }),
                        });
                    }
                    // Del: delete selected shapes.
                    if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                        let ids: Vec<u32> = p.shapes.selected.iter().copied().collect();
                        let dir = p.dir.clone();
                        let gn = p.generation;
                        p.studio.busy = Some(("Şekil sil", Instant::now(), None));
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Şekil sil",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                for id in &ids {
                                    planpaint::delete_shape(
                                        &dir,
                                        planpaint::Actor::User,
                                        *id,
                                        None,
                                    )
                                    .map_err(|e| e.to_string())?;
                                }
                                Ok(Outcome::Message(format!("{} şekil silindi", ids.len())))
                            }),
                        });
                    }
                }
                // Double-click on a polygon edge: insert vertex.
                if response.double_clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                    && let Some((id, insert_idx, pt)) = p.shapes.hit_edge(pos, &p.cam)
                {
                    if let Some(s) = p.shapes.get(id) {
                        let mut pts = s.points.clone();
                        pts.insert(insert_idx, pt);
                        let geometry = planpaint::ShapeGeometry::Polygon { points: pts };
                        let dir = p.dir.clone();
                        let gn = p.generation;
                        p.studio.busy = Some(("Köşe ekle", Instant::now(), None));
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Köşe ekle",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                planpaint::transform_shape(
                                    &dir,
                                    planpaint::Actor::User,
                                    id,
                                    geometry,
                                    None,
                                    None,
                                    None,
                                )
                                .map_err(|e| e.to_string())?;
                                Ok(Outcome::Message(format!("Şekil {id}: köşe eklendi")))
                            }),
                        });
                    }
                }
                // Click: shape or region selection (only when not ending a drag).
                else {
                    let shape_hit = response
                        .clicked_by(egui::PointerButton::Primary)
                        .then(|| response.interact_pointer_pos())
                        .flatten()
                        .and_then(|pos| p.shapes.hit(p.cam.to_page(pos)));
                    if let Some(id) = shape_hit {
                        p.shapes.click(id, mods.shift, mods.command);
                        p.selection.clear();
                        p.studio.right = RightTab::Shapes;
                    } else if response.clicked_by(egui::PointerButton::Primary)
                        && let Some(pos) = response.interact_pointer_pos()
                    {
                        if !mods.shift && !mods.command {
                            p.shapes.selected.clear();
                        }
                        let again = p.last_click.is_some_and(|l| l.distance(pos) < 4.0);
                        let combine = if mods.command {
                            Combine::Remove
                        } else if mods.shift {
                            Combine::Add
                        } else {
                            Combine::Replace
                        };
                        let chain: Vec<u32> = hover_chain
                            .iter()
                            .copied()
                            .filter(|id| p.by_id.contains_key(id))
                            .collect();
                        p.selection.click(&chain, combine, again);
                        p.last_click = Some(pos);
                    }
                }
            }
            // Handled after the selection tools (clicks only).
            Tool::Calibrate => {}
            Tool::Rect => {
                if let Some(g) = App::rect_tool(p, ui, &response, &painter, mods.shift) {
                    p.studio.pending = Some(("Şekil ekle", App::create_shape_task(p, g)));
                }
            }
            Tool::Polygon => match App::polygon_tool(p, ui, &response, &painter, mods.shift) {
                Some(Ok(g)) => {
                    p.studio.pending = Some(("Şekil ekle", App::create_shape_task(p, g)));
                }
                Some(Err(e)) => p.studio.pending_error = Some(e),
                None => {}
            },
            Tool::Offset => {
                if response.drag_started_by(egui::PointerButton::Primary) && primary_drag {
                    p.drag_from = ui
                        .input(|i| i.pointer.press_origin())
                        .or(response.interact_pointer_pos())
                        .map(|q| p.cam.to_page(q));
                    p.offset_base = p.studio.offset();
                }
                if let (Some(a), Some(b)) = (p.drag_from, response.interact_pointer_pos()) {
                    let to = p.cam.to_page(b);
                    p.studio.drag_offset(p.offset_base, a, to);
                    painter.arrow(
                        p.cam.to_screen(a),
                        b - p.cam.to_screen(a),
                        Stroke::new(2.0, PROPOSAL),
                    );
                    let o = p.studio.offset();
                    painter.text(
                        b + vec2(12.0, 12.0),
                        egui::Align2::LEFT_TOP,
                        format!("{:.3} m, {:.3} m", o[0], o[1]),
                        egui::FontId::proportional(13.0),
                        PROPOSAL,
                    );
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    p.drag_from = None;
                }
            }
            Tool::Barrier => {
                if response.drag_started_by(egui::PointerButton::Primary) && primary_drag {
                    p.drag_from = ui
                        .input(|i| i.pointer.press_origin())
                        .or(response.interact_pointer_pos())
                        .map(|q| p.cam.to_page(q));
                }
                let snap = |a: Pos2, b: Pos2| {
                    if !mods.shift {
                        b
                    } else if (b.x - a.x).abs() > (b.y - a.y).abs() {
                        pos2(b.x, a.y)
                    } else {
                        pos2(a.x, b.y)
                    }
                };
                if let (Some(a), Some(b)) = (
                    p.drag_from.map(|q| p.cam.to_screen(q)),
                    response.interact_pointer_pos(),
                ) {
                    painter.line_segment([a, snap(a, b)], Stroke::new(2.0, BARRIER));
                }
                if response.drag_stopped_by(egui::PointerButton::Primary)
                    && let (Some(a), Some(b)) = (
                        p.drag_from.take().map(|q| p.cam.to_screen(q)),
                        response.interact_pointer_pos(),
                    )
                {
                    let b = snap(a, b);
                    if a.distance(b) >= 3.0 {
                        let [x0, y0] = p.cam.to_page(a);
                        let [x1, y1] = p.cam.to_page(b);
                        p.barriers.push([x0, y0, x1, y1]);
                        let dir = p.dir.clone();
                        let page = p.page;
                        let gn = p.generation;
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Bariyer",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                planpaint::add_barrier(
                                    &dir,
                                    planpaint::Actor::User,
                                    page,
                                    [x0, y0],
                                    [x1, y1],
                                    None,
                                )
                                .map_err(|e| e.to_string())?;
                                Ok(Outcome::Message(String::new()))
                            }),
                        });
                    }
                }
                if self.layers.proposals
                    && response.clicked_by(egui::PointerButton::Primary)
                    && let Some(pos) = response.interact_pointer_pos()
                    && let Some(r) = &p.report
                    && let Some(pr) = r.proposals.iter().find(|pr| {
                        let b = pr.barrier;
                        let (a, c) = (p.cam.to_screen([b[0], b[1]]), p.cam.to_screen([b[2], b[3]]));
                        let ab = c - a;
                        let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                        pos.distance(a + ab * t) < 8.0
                    })
                    && !p.barriers.contains(&pr.barrier)
                {
                    let b = pr.barrier;
                    p.barriers.push(b);
                    let dir = p.dir.clone();
                    let page = p.page;
                    let gn = p.generation;
                    self.engine.send(Cmd::Run {
                        generation: gn,
                        what: "Bariyer",
                        job: None,
                        changes: true,
                        task: Box::new(move |_| {
                            planpaint::add_barrier(
                                &dir,
                                planpaint::Actor::User,
                                page,
                                [b[0], b[1]],
                                [b[2], b[3]],
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(Outcome::Message(String::new()))
                        }),
                    });
                }
                if response.secondary_clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let d = |b: &[f64; 4]| {
                        let (a, c) = (p.cam.to_screen([b[0], b[1]]), p.cam.to_screen([b[2], b[3]]));
                        let ab = c - a;
                        let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                        pos.distance(a + ab * t)
                    };
                    if let Some((i, dist)) = p
                        .barriers
                        .iter()
                        .map(d)
                        .enumerate()
                        .min_by(|x, y| x.1.total_cmp(&y.1))
                        && dist < 8.0
                    {
                        let b = p.barriers.remove(i);
                        let dir = p.dir.clone();
                        let page = p.page;
                        let gn = p.generation;
                        self.engine.send(Cmd::Run {
                            generation: gn,
                            what: "Bariyer",
                            job: None,
                            changes: true,
                            task: Box::new(move |_| {
                                planpaint::remove_barrier(
                                    &dir,
                                    planpaint::Actor::User,
                                    page,
                                    [b[0], b[1]],
                                    [b[2], b[3]],
                                    None,
                                )
                                .map_err(|e| e.to_string())?;
                                Ok(Outcome::Message(String::new()))
                            }),
                        });
                    }
                }
            }
        }
        if p.tool == Tool::Calibrate
            && response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            if p.studio.calibration.len() >= 2 {
                p.studio.calibration.clear();
            }
            p.studio.calibration.push(p.cam.to_page(pos));
        }
        if !p.studio.calibration.is_empty() {
            let pts: Vec<Pos2> = p
                .studio
                .calibration
                .iter()
                .map(|&q| p.cam.to_screen(q))
                .collect();
            for q in &pts {
                painter.circle_stroke(*q, 5.0, Stroke::new(2.0, PROPOSAL));
            }
            if pts.len() == 2 {
                painter.line_segment([pts[0], pts[1]], Stroke::new(2.0, PROPOSAL));
            }
        }
        if let Some(b) = p.studio.island {
            painter.rect_stroke(
                p.cam.rect(b).expand(4.0),
                2.0,
                Stroke::new(2.5, SELECT),
                egui::StrokeKind::Outside,
            );
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            p.drag_from = None;
            p.shapes.cancel_drag();
            if p.shapes.polygon.is_empty() {
                p.selection.clear();
                p.shapes.selected.clear();
            } else {
                p.shapes.polygon.clear();
            }
        }

        // Overlays: proposals, barriers, ids, selection and hover outlines.
        if self.layers.proposals
            && let Some(r) = &p.report
        {
            for pr in &r.proposals {
                let b = pr.barrier;
                for s in egui::Shape::dashed_line(
                    &[p.cam.to_screen([b[0], b[1]]), p.cam.to_screen([b[2], b[3]])],
                    Stroke::new(2.0, PROPOSAL),
                    5.0,
                    4.0,
                ) {
                    painter.add(s);
                }
            }
        }
        if self.layers.shapes {
            p.shapes.draw(&painter, p);
        }
        if self.layers.barriers {
            for b in &p.barriers {
                painter.line_segment(
                    [p.cam.to_screen([b[0], b[1]]), p.cam.to_screen([b[2], b[3]])],
                    Stroke::new(2.0, BARRIER),
                );
            }
        }
        if self.layers.ids
            && let Some(r) = &p.report
        {
            for reg in &r.regions {
                let sr = p.cam.rect(reg.bbox_pt);
                if sr.width().min(sr.height()) < 28.0 || !rect.intersects(sr) {
                    continue;
                }
                let at = p.cam.to_screen(reg.anchor_pt);
                let g = painter.layout_no_wrap(
                    reg.id.to_string(),
                    egui::FontId::proportional(11.0),
                    Color32::from_gray(20),
                );
                let r = Rect::from_center_size(at, g.size()).expand(2.0);
                painter.rect_filled(r, 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
                painter.galley(r.min + vec2(2.0, 2.0), g, Color32::from_gray(20));
            }
        }
        let needle = fold(self.filter.text.trim());
        let mut wanted: Vec<(u32, Stroke)> = p
            .selection
            .ids()
            .iter()
            .map(|&id| (id, Stroke::new(2.5, SELECT)))
            .collect();
        if !needle.is_empty()
            && let Some(r) = &p.report
        {
            wanted.extend(
                r.regions
                    .iter()
                    .filter(|reg| reg.words.iter().any(|w| fold(w).contains(&needle)))
                    .map(|reg| (reg.id, Stroke::new(2.0, MATCH))),
            );
        }
        wanted.extend(
            p.studio
                .protected
                .iter()
                .filter(|id| !p.selection.contains(**id))
                .map(|&id| (id, Stroke::new(1.5, PROTECTED))),
        );
        if let Some(h) = p.hover.filter(|h| !p.selection.contains(*h)) {
            wanted.push((h, Stroke::new(1.5, HOVER)));
        }
        let mut traced = 0;
        for (id, stroke) in wanted {
            if !p.outlines.contains_key(&id) {
                if traced >= OUTLINES_PER_FRAME {
                    ui.ctx().request_repaint();
                    continue;
                }
                traced += 1;
                let rings = p
                    .view
                    .as_ref()
                    .and_then(|v| v.outline(id, false).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| r.into_iter().map(|[x, y]| [x as f32, y as f32]).collect())
                    .collect();
                p.outlines.insert(id, rings);
            }
            for ring in &p.outlines[&id] {
                let pts: Vec<Pos2> = ring
                    .iter()
                    .map(|&[x, y]| p.cam.origin + vec2(x, y) * p.cam.scale)
                    .collect();
                painter.add(egui::Shape::closed_line(pts, stroke));
            }
        }

        // Hover card.
        if let (Some(pos), Some(id)) = (response.hover_pos(), p.hover)
            && p.drag_from.is_none()
            && let Some(reg) = p.region(id)
        {
            let words = if reg.words.is_empty() {
                String::new()
            } else {
                format!("\n{}", reg.words.join(" "))
            };
            let g = painter.layout_no_wrap(
                format!(
                    "#{id} {} · {} · {}{}{words}",
                    kind_tr(reg.kind),
                    state_tr(reg.state),
                    p.studio.area(reg.area_pt2),
                    if p.studio.protected.contains(&id) {
                        " · korumalı"
                    } else {
                        ""
                    }
                ),
                egui::FontId::proportional(13.0),
                Color32::from_gray(20),
            );
            let at = pos + vec2(16.0, 16.0);
            let bg = Rect::from_min_size(at, g.size()).expand(5.0);
            painter.rect_filled(bg, 4.0, Color32::from_rgba_unmultiplied(255, 255, 240, 235));
            painter.rect_stroke(
                bg,
                4.0,
                Stroke::new(1.0, Color32::from_gray(150)),
                egui::StrokeKind::Inside,
            );
            painter.galley(at, g, Color32::from_gray(20));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.load_texture_thumbs(&ctx);
        self.poll_external_changes();
        self.handle_drops(&ctx);
        self.history_keys(&ctx);
        // Set again by the list or the canvas when the pointer is on a region.
        if let Some(p) = self.project.as_mut() {
            p.hover = None;
        }
        if self.project.is_none() {
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
            self.start_screen(ui);
        } else {
            egui::Panel::top("toolbar").show(ui, |ui| self.top_bar(ui));
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
            if self.project.is_some() {
                egui::Panel::left("analyze")
                    .resizable(true)
                    .default_size(260.0)
                    .show(ui, |ui| self.left_panel(ui));
                egui::Panel::right("regions")
                    .resizable(true)
                    .default_size(320.0)
                    .show(ui, |ui| self.right_panel(ui));
                egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui));
                if let Some(p) = self.project.as_mut() {
                    if let Some(e) = p.studio.pending_error.take() {
                        self.error = Some(e);
                    }
                    if let Some((what, task)) = p.studio.pending.take() {
                        self.run_task(what, true, None, task);
                    }
                }
            }
        }
        let cpu = t0.elapsed().as_secs_f32() * 1000.0;
        self.cpu_ms.push(cpu);
        if self.cpu_ms.len() > 120 {
            self.cpu_ms.remove(0);
        }
        let started = self
            .project
            .as_ref()
            .is_some_and(|p| p.first_view_ms.is_some());
        if let Some(b) = self.bench.as_mut().filter(|_| started) {
            let now = Instant::now();
            if let Some(last) = b.last {
                b.interval_ms.push((now - last).as_secs_f32() * 1000.0);
                b.cpu_ms.push(cpu);
            }
            b.last = Some(now);
            b.step += 1;
            ctx.request_repaint();
            if b.step > b.frames {
                eprintln!(
                    "bench {} frames: interval p50 {:.1} p95 {:.1} max {:.1} ms; ui cpu p50 {:.2} p95 {:.2} ms; frames waiting for tiles {}",
                    b.interval_ms.len(),
                    percentile(&b.interval_ms, 0.5),
                    percentile(&b.interval_ms, 0.95),
                    percentile(&b.interval_ms, 1.0),
                    percentile(&b.cpu_ms, 0.5),
                    percentile(&b.cpu_ms, 0.95),
                    b.incomplete,
                );
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

impl Bench {
    pub fn new(frames: u32) -> Self {
        Self {
            frames,
            ..Self::default()
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(p) = &self.project {
            let _ = std::fs::remove_file(p.dir.join("desktop.lock"));
        }
        self._lock.take();
        self.engine.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_search_folds_dotted_and_dotless_i() {
        assert_eq!(fold("AÇIK ÇALIŞMA"), fold("açık çalışma"));
        assert_eq!(fold("İŞLİK"), fold("işlik"));
        assert!(fold("YÖNETİCİ ODASI").contains(&fold("yönetici")));
        assert!(fold("Toplantı").contains(&fold("TOPLANTI")));
    }

    #[test]
    fn min_area_is_read_from_parameters() {
        assert_eq!(min_area_of("thr32-r0cpt-min20pt2"), Some(20));
        assert_eq!(min_area_of("thr32-r0cpt-min100pt2"), Some(100));
        assert_eq!(min_area_of("thr32"), None);
    }
}
