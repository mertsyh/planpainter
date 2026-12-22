//! The engine thread. PDFium can start once per process (ADR 0004), so one
//! thread owns the [`Engine`] and serves the UI: project commands first,
//! then drawing tiles for the page on screen. Results come back as
//! [`Event`]s with the generation of the page they belong to, so the UI can
//! drop answers for a page it has left.

use eframe::egui;
use planpaint::{
    AnalysisReport, BarrierSource, Engine, Job, ProjectInfo, RegionView, Stage, Window,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// Tile side in canvas pixels.
pub const TILE: u32 = 512;
/// Resolution of level `l` is `BASE_DPI · 2^l`.
const BASE_DPI: f64 = 18.0;
pub const LEVELS: u8 = 6;
/// Largest texture side used for whole-page layers (paint, boundaries).
const CHUNK: u32 = 2048;

pub fn level_dpi(level: u8) -> f64 {
    BASE_DPI * f64::from(1u32 << level)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    pub level: u8,
    pub tx: u32,
    pub ty: u32,
}

/// An image split into GPU-sized pieces: (x0, y0) in canvas pixels.
pub type Chunks = Vec<(u32, u32, egui::ColorImage)>;

/// Something a task produced, for the panel that started it.
pub enum Outcome {
    /// A one-line result for the status bar.
    Message(String),
    Style(Box<planpaint::StyleReport>),
    Delivery(Box<planpaint::DeliveryReport>),
    Pdf(Box<planpaint::PdfExport>),
    Image {
        path: PathBuf,
        quality: Box<planpaint::QualityReport>,
    },
    Hints(Vec<planpaint::ScaleHint>),
}

/// Engine work the UI hands over whole.
pub type Task = Box<dyn FnOnce(&Engine) -> Result<Outcome, String> + Send>;

pub enum Cmd {
    /// Run `task`, inside `job` when given. `changes` says the task writes
    /// the project, so the UI reloads history and paint afterwards.
    Run {
        generation: u64,
        what: &'static str,
        job: Option<Job>,
        changes: bool,
        task: Task,
    },
    /// Inspect the project and open `page` for tiles.
    Open {
        generation: u64,
        dir: PathBuf,
        page: usize,
    },
    /// Import a PDF as a new project, then open its first page.
    Create {
        generation: u64,
        pdf: PathBuf,
        dir: PathBuf,
    },
    /// Load an analysis revision for the UI: hit tests, report, boundaries.
    Regions {
        generation: u64,
        dir: PathBuf,
        revision: u64,
    },
    Analyze {
        generation: u64,
        dir: PathBuf,
        page: usize,
        dpi: u32,
        min_area_pt2: u32,
        job: Job,
    },
    /// The painted page, as the exports compose it.
    Painted {
        generation: u64,
        dir: PathBuf,
        page: usize,
    },
}

pub enum Event {
    Done {
        generation: u64,
        what: &'static str,
        changes: bool,
        outcome: Result<Outcome, String>,
    },
    Opened {
        generation: u64,
        dir: PathBuf,
        info: ProjectInfo,
        page: usize,
        size_pt: (f64, f64),
        ms: u128,
    },
    Regions {
        generation: u64,
        view: Box<RegionView>,
        report: Box<AnalysisReport>,
        boundaries: Chunks,
    },
    Stage(Stage),
    /// An analysis finished (or was cancelled: `revision` is `None`).
    Analyzed {
        generation: u64,
        revision: Option<u64>,
    },
    Tile {
        generation: u64,
        key: TileKey,
        image: egui::ColorImage,
    },
    Painted {
        generation: u64,
        dpi: f64,
        chunks: Chunks,
    },
    Error {
        generation: u64,
        what: &'static str,
        message: String,
    },
}

#[derive(Default)]
struct Queue {
    cmds: VecDeque<Cmd>,
    /// Tiles the UI still needs for `tile_gen`, most wanted first.
    tiles: VecDeque<TileKey>,
    tile_gen: u64,
    shutdown: bool,
}

/// The UI's handle on the engine thread.
#[derive(Clone)]
pub struct EngineHandle {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl EngineHandle {
    pub fn start(pdfium: Option<PathBuf>, tx: Sender<Event>, ctx: egui::Context) -> Self {
        let shared: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let s = shared.clone();
        std::thread::Builder::new()
            .name("planpaint-engine".into())
            .spawn(move || run(pdfium, s, tx, ctx))
            .expect("engine thread");
        Self { shared }
    }

    pub fn send(&self, cmd: Cmd) {
        let (lock, cvar) = &*self.shared;
        lock.lock().unwrap().cmds.push_back(cmd);
        cvar.notify_one();
    }

    /// Replaces the wanted tiles (only changes wake the thread).
    pub fn want_tiles(&self, generation: u64, tiles: Vec<TileKey>) {
        let (lock, cvar) = &*self.shared;
        let mut q = lock.lock().unwrap();
        if q.tile_gen == generation && q.tiles.iter().eq(tiles.iter()) {
            return;
        }
        q.tile_gen = generation;
        q.tiles = tiles.into();
        cvar.notify_one();
    }

    pub fn shutdown(&self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut q) = lock.lock() {
            q.shutdown = true;
        }
        cvar.notify_all();
    }
}

enum Work {
    Cmd(Cmd),
    Tile(u64, TileKey),
}

fn split(w: u32, h: u32, mut pixel: impl FnMut(u32, u32) -> egui::Color32) -> Chunks {
    let mut chunks = Vec::new();
    for y0 in (0..h).step_by(CHUNK as usize) {
        for x0 in (0..w).step_by(CHUNK as usize) {
            let (cw, ch) = (CHUNK.min(w - x0), CHUNK.min(h - y0));
            let mut pixels = Vec::with_capacity((cw * ch) as usize);
            for y in y0..y0 + ch {
                for x in x0..x0 + cw {
                    pixels.push(pixel(x, y));
                }
            }
            chunks.push((
                x0,
                y0,
                egui::ColorImage::new([cw as usize, ch as usize], pixels),
            ));
        }
    }
    chunks
}

/// Region boundaries as a transparent overlay at the analysis resolution:
/// a pixel is marked where its label differs from the pixel to its right or
/// below and one of the two is a region.
fn boundaries(view: &RegionView) -> Chunks {
    let (w, h) = view.size_px();
    let labels = view.labels();
    let line = egui::Color32::from_rgba_unmultiplied(20, 110, 220, 170);
    let at = |x: u32, y: u32| labels[(y * w + x) as usize];
    let region = |l: u32| l != 0 && view.is_region(l);
    split(w, h, |x, y| {
        let l = at(x, y);
        let edge = |m: u32| m != l && (region(l) || region(m));
        if (x + 1 < w && edge(at(x + 1, y))) || (y + 1 < h && edge(at(x, y + 1))) {
            line
        } else {
            egui::Color32::TRANSPARENT
        }
    })
}

/// A light diagonal hatch over the regions in `ids`, at the analysis
/// resolution; pieces without any hatched pixel are left out.
pub fn hatch(view: &RegionView, ids: &std::collections::BTreeSet<u32>) -> Chunks {
    let (w, h) = view.size_px();
    let labels = view.labels();
    let ink = egui::Color32::from_rgba_unmultiplied(150, 80, 200, 120);
    let step = (view.dpi() / 15.0).round().max(4.0) as u32;
    let mut chunks = split(w, h, |x, y| {
        if (x + y) % step < 2 && ids.contains(&labels[(y * w + x) as usize]) {
            ink
        } else {
            egui::Color32::TRANSPARENT
        }
    });
    chunks.retain(|(_, _, img)| img.pixels().iter().any(|c| c.a() > 0));
    chunks
}

fn run(
    pdfium: Option<PathBuf>,
    shared: Arc<(Mutex<Queue>, Condvar)>,
    tx: Sender<Event>,
    ctx: egui::Context,
) {
    let send = |e: Event| {
        let _ = tx.send(e);
        ctx.request_repaint();
    };
    let engine = match Engine::start(pdfium) {
        Ok(e) => e,
        Err(e) => {
            return send(Event::Error {
                generation: 0,
                what: "PDFium başlatılamadı",
                message: format!(
                    "{e}\n\nÇözüm: cargo xtask setup-pdfium\n\
                     ya da pdfium.dll'i exe'nin yanına koyun."
                ),
            });
        }
    };
    // The page on screen: (generation, source).
    let mut current: Option<(u64, planpaint::PageSource<'_>)> = None;
    loop {
        let work = {
            let (lock, cvar) = &*shared;
            let mut q = lock.lock().unwrap();
            loop {
                if q.shutdown {
                    return;
                }
                if let Some(c) = q.cmds.pop_front() {
                    break Work::Cmd(c);
                }
                let generation = q.tile_gen;
                if current.as_ref().is_some_and(|(g, _)| *g == generation)
                    && let Some(k) = q.tiles.pop_front()
                {
                    break Work::Tile(generation, k);
                }
                q = cvar.wait(q).unwrap();
            }
        };
        match work {
            Work::Tile(generation, key) => {
                let Some((_, source)) = current.as_ref() else {
                    continue;
                };
                let dpi = level_dpi(key.level);
                let Ok((cw, ch)) = source.canvas(dpi) else {
                    continue;
                };
                let (x0, y0) = (key.tx * TILE, key.ty * TILE);
                if x0 >= cw || y0 >= ch {
                    continue;
                }
                let window = Window {
                    x0,
                    y0,
                    width: TILE.min(cw - x0),
                    height: TILE.min(ch - y0),
                };
                match source.tile(dpi, window, true) {
                    Ok(img) => send(Event::Tile {
                        generation,
                        key,
                        image: egui::ColorImage::from_rgb(
                            [img.width() as usize, img.height() as usize],
                            img.data().as_flattened(),
                        ),
                    }),
                    Err(e) => send(Event::Error {
                        generation,
                        what: "Çizim karosu",
                        message: e.to_string(),
                    }),
                }
            }
            Work::Cmd(Cmd::Run {
                generation,
                what,
                job,
                changes,
                task,
            }) => {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    match job {
                        Some(j) => j.run(|| task(&engine)),
                        None => task(&engine),
                    }
                }));
                match outcome {
                    Ok(result) => send(Event::Done {
                        generation,
                        what,
                        changes,
                        outcome: result,
                    }),
                    Err(_) => send(Event::Error {
                        generation,
                        what: "İç hata (panik)",
                        message: format!("{what}: beklenmeyen hata oluştu"),
                    }),
                }
            }
            Work::Cmd(Cmd::Create {
                generation,
                pdf,
                dir,
            }) => match engine.create_project(&dir, &pdf, None) {
                Ok(_) => {
                    let (lock, _) = &*shared;
                    lock.lock().unwrap().cmds.push_front(Cmd::Open {
                        generation,
                        dir,
                        page: 0,
                    });
                }
                Err(e) => send(Event::Error {
                    generation,
                    what: "Proje oluşturulamadı",
                    message: e.to_string(),
                }),
            },
            Work::Cmd(Cmd::Open {
                generation,
                dir,
                page,
            }) => {
                let t = Instant::now();
                current = None;
                let opened = engine.inspect(&dir).and_then(|info| {
                    let source = engine.page_source(&dir, page)?;
                    Ok((info, source))
                });
                match opened {
                    Ok((info, source)) => {
                        let size_pt = source.size_pt();
                        current = Some((generation, source));
                        send(Event::Opened {
                            generation,
                            dir,
                            info,
                            page,
                            size_pt,
                            ms: t.elapsed().as_millis(),
                        });
                    }
                    Err(e) => send(Event::Error {
                        generation,
                        what: "Proje açılamadı",
                        message: e.to_string(),
                    }),
                }
            }
            Work::Cmd(Cmd::Regions {
                generation,
                dir,
                revision,
            }) => {
                let loaded = planpaint::region_view(&dir, Some(revision))
                    .and_then(|view| Ok((engine.regions(&dir, Some(revision))?, view)));
                match loaded {
                    Ok((report, view)) => {
                        let b = boundaries(&view);
                        send(Event::Regions {
                            generation,
                            view: Box::new(view),
                            report: Box::new(report),
                            boundaries: b,
                        });
                    }
                    Err(e) => send(Event::Error {
                        generation,
                        what: "Analiz yüklenemedi",
                        message: e.to_string(),
                    }),
                }
            }
            Work::Cmd(Cmd::Analyze {
                generation,
                dir,
                page,
                dpi,
                min_area_pt2,
                job,
            }) => {
                let result = job.run(|| {
                    let barriers = planpaint::page_barriers(&dir, page)?;
                    engine.analyze_with(
                        &dir,
                        page,
                        dpi,
                        &barriers,
                        BarrierSource::User,
                        Some(min_area_pt2),
                        planpaint::system_budget_bytes(),
                    )
                });
                match result {
                    Ok(a) => send(Event::Analyzed {
                        generation,
                        revision: Some(a.report.revision),
                    }),
                    Err(e) if e.kind == planpaint::ErrorKind::Cancelled => send(Event::Analyzed {
                        generation,
                        revision: None,
                    }),
                    Err(e) => {
                        send(Event::Analyzed {
                            generation,
                            revision: None,
                        });
                        send(Event::Error {
                            generation,
                            what: "Analiz başarısız",
                            message: e.to_string(),
                        });
                    }
                }
            }
            Work::Cmd(Cmd::Painted {
                generation,
                dir,
                page,
            }) => match engine.painted(&dir, page, None, planpaint::system_budget_bytes()) {
                Ok(p) => {
                    let (w, h) = (p.image.width(), p.image.height());
                    let data = p.image.data();
                    let chunks = split(w, h, |x, y| {
                        let [r, g, b] = data[(y * w + x) as usize];
                        egui::Color32::from_rgb(r, g, b)
                    });
                    send(Event::Painted {
                        generation,
                        dpi: p.dpi,
                        chunks,
                    });
                }
                Err(e) => send(Event::Error {
                    generation,
                    what: "Boyalı önizleme",
                    message: e.to_string(),
                }),
            },
        }
    }
}
