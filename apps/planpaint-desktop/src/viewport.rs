//! The page on screen: camera, drawing tiles and whole-page layers.
//!
//! Every layer costs a full pass over its pixels, which a software adapter
//! (WARP, remote desktop) pays on the CPU (ADR 0007), so each screen pixel
//! is painted once where possible: grey only around the page, the white page
//! and the coarse backdrop only while sharp tiles are still on their way.

use crate::engine::{Chunks, LEVELS, TILE, TileKey, level_dpi};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2, pos2, vec2};
use std::collections::HashMap;

/// Most drawing tiles kept on the GPU (512² RGBA: 1 MiB each).
/// Half the system memory budget, clamped to [64, 512].
static MAX_TILES: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
    let budget = planpaint::system_budget_bytes();
    let bytes_per_tile: u64 = (TILE as u64) * (TILE as u64) * 4;
    ((budget / 2) / bytes_per_tile).clamp(64, 512) as usize
});

/// Page points to screen points: `screen = origin + page · scale`.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub origin: Pos2,
    pub scale: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            origin: Pos2::ZERO,
            scale: 1.0,
        }
    }
}

impl Camera {
    pub fn to_screen(self, p: [f64; 2]) -> Pos2 {
        self.origin + vec2(p[0] as f32, p[1] as f32) * self.scale
    }

    pub fn to_page(self, s: Pos2) -> [f64; 2] {
        let v = (s - self.origin) / self.scale;
        [f64::from(v.x), f64::from(v.y)]
    }

    /// A page box [x0, y0, x1, y1] on screen.
    pub fn rect(&self, b: [f64; 4]) -> Rect {
        Rect::from_two_pos(self.to_screen([b[0], b[1]]), self.to_screen([b[2], b[3]]))
    }

    /// Shows the page box `b` in `view`, with a margin.
    pub fn fit(&mut self, view: Rect, b: [f64; 4]) {
        let (w, h) = ((b[2] - b[0]).max(1.0) as f32, (b[3] - b[1]).max(1.0) as f32);
        self.scale = (view.width() / w).min(view.height() / h) * 0.92;
        self.scale = self.scale.clamp(0.02, 40.0);
        let centre = vec2((b[0] + b[2]) as f32 / 2.0, (b[1] + b[3]) as f32 / 2.0);
        self.origin = view.center() - centre * self.scale;
    }

    pub fn zoom_at(&mut self, at: Pos2, factor: f32) {
        let new = (self.scale * factor).clamp(0.02, 40.0);
        self.origin = at - (at - self.origin) * (new / self.scale);
        self.scale = new;
    }
}

struct Tile {
    texture: egui::TextureHandle,
    used: u64,
}

/// Drawing tiles of the page on screen.
#[derive(Default)]
pub struct Tiles {
    map: HashMap<TileKey, Tile>,
    frame: u64,
}

/// A whole-page image (paint, boundaries) in GPU-sized pieces; rectangles
/// in page points.
#[derive(Default)]
pub struct Layer {
    pieces: Vec<(Rect, egui::TextureHandle)>,
}

impl Layer {
    pub fn new(ctx: &egui::Context, name: &str, chunks: Chunks, dpi: f64) -> Self {
        let k = (72.0 / dpi) as f32;
        let pieces = chunks
            .into_iter()
            .map(|(x0, y0, img)| {
                let size = vec2(img.width() as f32, img.height() as f32);
                let rect = Rect::from_min_size(pos2(x0 as f32 * k, y0 as f32 * k), size * k);
                let tex = ctx.load_texture(
                    format!("{name}-{x0}-{y0}"),
                    img,
                    egui::TextureOptions::LINEAR,
                );
                (rect, tex)
            })
            .collect();
        Self { pieces }
    }

    pub fn draw(&self, painter: &egui::Painter, cam: &Camera) {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for (r, t) in &self.pieces {
            let s = Rect::from_min_max(
                cam.origin + r.min.to_vec2() * cam.scale,
                cam.origin + r.max.to_vec2() * cam.scale,
            );
            if painter.clip_rect().intersects(s) {
                painter.image(t.id(), s, uv, Color32::WHITE);
            }
        }
    }
}

impl Tiles {
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn insert(&mut self, ctx: &egui::Context, key: TileKey, image: egui::ColorImage) {
        let texture = ctx.load_texture(
            format!("tile-{}-{}-{}", key.level, key.tx, key.ty),
            image,
            egui::TextureOptions::LINEAR,
        );
        self.map.insert(
            key,
            Tile {
                texture,
                used: self.frame,
            },
        );
    }

    /// Tiles of `level` that `view` shows, nearest its centre first.
    fn visible(cam: &Camera, level: u8, view: Rect, size_pt: (f64, f64)) -> Vec<TileKey> {
        let dpi = level_dpi(level);
        let px = |pt: f64| (pt * dpi / 72.0).max(0.0);
        let a = cam.to_page(view.min);
        let b = cam.to_page(view.max);
        let (cw, ch) = (px(size_pt.0).round(), px(size_pt.1).round());
        let t = f64::from(TILE);
        let x0 = (px(a[0]) / t).floor() as u32;
        let y0 = (px(a[1]) / t).floor() as u32;
        let x1 = (px(b[0]).min(cw) / t).ceil() as u32;
        let y1 = (px(b[1]).min(ch) / t).ceil() as u32;
        let (cx, cy) = (f64::from(x0 + x1) / 2.0, f64::from(y0 + y1) / 2.0);
        let mut keys: Vec<TileKey> = (y0..y1)
            .flat_map(|ty| (x0..x1).map(move |tx| TileKey { level, tx, ty }))
            .collect();
        let d = |k: &TileKey| {
            (f64::from(k.tx) + 0.5 - cx).powi(2) + (f64::from(k.ty) + 0.5 - cy).powi(2)
        };
        keys.sort_by(|p, q| d(p).total_cmp(&d(q)));
        keys
    }

    fn tile_rect(cam: &Camera, key: TileKey) -> Rect {
        let k = 72.0 / level_dpi(key.level);
        let x = f64::from(key.tx * TILE) * k;
        let y = f64::from(key.ty * TILE) * k;
        let s = f64::from(TILE) * k;
        cam.rect([x, y, x + s, y + s])
    }

    /// Draws the page into `rect` and returns the tiles still missing, most
    /// wanted first, and whether the sharp level was complete.
    pub fn draw(
        &mut self,
        painter: &egui::Painter,
        cam: &Camera,
        rect: Rect,
        size_pt: (f64, f64),
        pixels_per_point: f32,
    ) -> (Vec<TileKey>, bool) {
        self.frame += 1;
        let page = cam.rect([0.0, 0.0, size_pt.0, size_pt.1]);
        let grey = Color32::from_gray(60);
        let p = page.intersect(rect);
        if p.is_positive() {
            for r in [
                Rect::from_min_max(rect.min, pos2(rect.max.x, p.min.y)),
                Rect::from_min_max(pos2(rect.min.x, p.max.y), rect.max),
                Rect::from_min_max(pos2(rect.min.x, p.min.y), pos2(p.min.x, p.max.y)),
                Rect::from_min_max(pos2(p.max.x, p.min.y), pos2(rect.max.x, p.max.y)),
            ] {
                if r.is_positive() {
                    painter.rect_filled(r, 0.0, grey);
                }
            }
        } else {
            painter.rect_filled(rect, 0.0, grey);
            return (Vec::new(), true);
        }
        // The level whose pixels are at least as fine as the screen's.
        let need = f64::from(cam.scale * pixels_per_point) * 72.0;
        let level = (0..LEVELS)
            .find(|&l| level_dpi(l) >= need)
            .unwrap_or(LEVELS - 1);
        let backdrop = Self::visible(cam, 0, p, size_pt);
        let wanted = Self::visible(cam, level, p, size_pt);
        let complete = wanted.iter().all(|k| self.map.contains_key(k));
        if !complete {
            painter.rect_filled(p, 0.0, Color32::WHITE);
        }
        let mut missing: Vec<TileKey> = backdrop
            .iter()
            .filter(|k| !self.map.contains_key(k))
            .copied()
            .collect();
        let under: &[TileKey] = if complete || level == 0 {
            &[]
        } else {
            &backdrop
        };
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for key in under.iter().chain(&wanted) {
            let full = Self::tile_rect(cam, *key);
            if let Some(t) = self.map.get_mut(key) {
                t.used = self.frame;
                let size: Vec2 = t.texture.resolution_vec2();
                let r = Rect::from_min_size(full.min, full.size() * size / TILE as f32);
                painter.image(t.texture.id(), r, uv, Color32::WHITE);
            } else if !missing.contains(key) {
                missing.push(*key);
            }
        }
        // Evict the least recently used tiles above the cap (never level 0).
        if self.map.len() > *MAX_TILES {
            let mut old: Vec<(u64, TileKey)> = self
                .map
                .iter()
                .filter(|(k, _)| k.level != 0)
                .map(|(k, t)| (t.used, *k))
                .collect();
            old.sort();
            let excess = self.map.len() - *MAX_TILES;
            for (_, k) in old.into_iter().take(excess) {
                self.map.remove(&k);
            }
        }
        (missing, complete)
    }
}
