//! Manual shapes on the canvas (task G4, ADR 0008): the rectangle and
//! polygon tools, shape selection and the shape inspector.

use super::{App, Project, Tool};
use crate::engine::{Outcome, Task};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, vec2};
use planpaint::{Actor, ShapeGeometry, ShapeInfo};
use std::collections::BTreeSet;

const SHAPE: Color32 = Color32::from_rgb(0, 150, 140);
const SHAPE_SELECTED: Color32 = Color32::from_rgb(0, 200, 255);
pub(super) const SHAPE_SELECTED_PUB: Color32 = SHAPE_SELECTED;
const BAD: Color32 = Color32::from_rgb(220, 50, 50);
/// Snap distance, screen points.
const SNAP: f32 = 8.0;

/// Apply a resize handle drag: returns the new `[x0, y0, x1, y1]`.
pub(super) fn apply_handle(
    handle: Handle,
    original: [f64; 4],
    _start: [f64; 2],
    cur: [f64; 2],
    keep_ratio: bool,
) -> [f64; 4] {
    let [ox0, oy0, ox1, oy1] = original;
    let (mut x0, mut y0, mut x1, mut y1) = (ox0, oy0, ox1, oy1);
    match handle {
        Handle::TopLeft => {
            x0 = cur[0];
            y0 = cur[1];
        }
        Handle::Top => y0 = cur[1],
        Handle::TopRight => {
            x1 = cur[0];
            y0 = cur[1];
        }
        Handle::Right => x1 = cur[0],
        Handle::BottomRight => {
            x1 = cur[0];
            y1 = cur[1];
        }
        Handle::Bottom => y1 = cur[1],
        Handle::BottomLeft => {
            x0 = cur[0];
            y1 = cur[1];
        }
        Handle::Left => x0 = cur[0],
    }
    if keep_ratio {
        let ow = ox1 - ox0;
        let oh = oy1 - oy0;
        if ow > 1e-6 && oh > 1e-6 {
            let ratio = ow / oh;
            let nw = (x1 - x0).abs();
            let nh = (y1 - y0).abs();
            let new_ratio = nw / nh.max(1e-6);
            if new_ratio > ratio {
                let target_w = nh * ratio;
                match handle {
                    Handle::TopLeft | Handle::BottomLeft | Handle::Left => {
                        x0 = x1 - target_w.copysign(x1 - x0)
                    }
                    _ => x1 = x0 + target_w.copysign(x1 - x0),
                }
            } else {
                let target_h = nw / ratio;
                match handle {
                    Handle::TopLeft | Handle::TopRight | Handle::Top => {
                        y0 = y1 - target_h.copysign(y1 - y0)
                    }
                    _ => y1 = y0 + target_h.copysign(y1 - y0),
                }
            }
        }
    }
    [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
}

/// Translate a geometry by `(dx, dy)` page points.
pub(super) fn translate_geometry(g: &ShapeGeometry, dx: f64, dy: f64) -> ShapeGeometry {
    match g {
        ShapeGeometry::Rect { x0, y0, x1, y1 } => ShapeGeometry::Rect {
            x0: x0 + dx,
            y0: y0 + dy,
            x1: x1 + dx,
            y1: y1 + dy,
        },
        ShapeGeometry::Polygon { points } => ShapeGeometry::Polygon {
            points: points.iter().map(|p| [p[0] + dx, p[1] + dy]).collect(),
        },
    }
}

#[derive(Default)]
pub(super) struct Shapes {
    /// The page's shapes, lowest z order first.
    pub(super) list: Vec<ShapeInfo>,
    pub(super) selected: BTreeSet<u32>,
    pub(super) protected: BTreeSet<u32>,
    /// Polygon points placed so far, page points.
    pub(super) polygon: Vec<[f64; 2]>,
    /// Inspector fields of the single selected shape.
    form: Option<Form>,
    /// Active drag: moving selected shapes.
    pub(super) drag: Option<ShapeDrag>,
    /// Active drag: resizing a rectangle via a handle.
    pub(super) resize: Option<RectResize>,
    /// Active drag: moving a polygon vertex.
    pub(super) vertex_drag: Option<VertexDrag>,
}

/// Which handle of a rectangle is being dragged.
#[derive(Clone, Copy)]
pub(super) enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

pub(super) struct ShapeDrag {
    pub(super) start_page: [f64; 2],
    pub(super) originals: Vec<(u32, ShapeGeometry)>,
}

pub(super) struct RectResize {
    pub(super) id: u32,
    pub(super) handle: Handle,
    pub(super) original: [f64; 4],
    pub(super) start_page: [f64; 2],
}

pub(super) struct VertexDrag {
    pub(super) id: u32,
    pub(super) vertex_idx: usize,
    pub(super) original_points: Vec<[f64; 2]>,
}

struct Form {
    id: u32,
    name: String,
    z_order: i32,
    /// x, y, width, height in page points (rectangles).
    rect: Option<[f64; 4]>,
}

/// Whether `p` lies inside the closed ring (even-odd).
fn inside(ring: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut c = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            c = !c;
        }
    }
    c
}

/// Whether segments ab and cd cross (touching ends excluded).
fn crosses(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let cross = |o: [f64; 2], p: [f64; 2], q: [f64; 2]| {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let (d1, d2) = (cross(c, d, a), cross(c, d, b));
    let (d3, d4) = (cross(a, b, c), cross(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// `to` turned about `from` onto the nearest multiple of 45°.
fn lock_angle(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = dx.hypot(dy);
    let step = std::f64::consts::FRAC_PI_4;
    let a = (dy.atan2(dx) / step).round() * step;
    [from[0] + len * a.cos(), from[1] + len * a.sin()]
}

/// Screen-space handle radius.
const HANDLE_R: f32 = 5.0;

impl Shapes {
    /// The topmost shape at page point `p`.
    pub(super) fn hit(&self, p: [f64; 2]) -> Option<u32> {
        self.list
            .iter()
            .rev()
            .find(|s| inside(&s.points, p))
            .map(|s| s.id)
    }

    pub(super) fn get(&self, id: u32) -> Option<&ShapeInfo> {
        self.list.iter().find(|s| s.id == id)
    }

    pub(super) fn click(&mut self, id: u32, add: bool, remove: bool) {
        if remove {
            self.selected.remove(&id);
        } else if add {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
        } else {
            self.selected = [id].into();
        }
        self.form = None;
    }

    /// Test if `screen_pos` is on a resize handle of the single selected
    /// rectangle; returns `(shape_id, handle, bbox [x0,y0,x1,y1])`.
    pub(super) fn hit_handle(
        &self,
        screen_pos: Pos2,
        cam: &super::Camera,
    ) -> Option<(u32, Handle, [f64; 4])> {
        if self.selected.len() != 1 {
            return None;
        }
        let id = *self.selected.first()?;
        let s = self.get(id)?;
        if s.kind != "rect" {
            return None;
        }
        let b = s.bbox_pt;
        let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let handles: [(Handle, [f64; 2]); 8] = [
            (Handle::TopLeft, [b[0], b[1]]),
            (Handle::Top, [cx, b[1]]),
            (Handle::TopRight, [b[2], b[1]]),
            (Handle::Right, [b[2], cy]),
            (Handle::BottomRight, [b[2], b[3]]),
            (Handle::Bottom, [cx, b[3]]),
            (Handle::BottomLeft, [b[0], b[3]]),
            (Handle::Left, [b[0], cy]),
        ];
        for (h, pt) in &handles {
            if cam.to_screen(*pt).distance(screen_pos) <= HANDLE_R + 3.0 {
                return Some((id, *h, b));
            }
        }
        None
    }

    /// Test if `screen_pos` is on a polygon vertex of the single selected
    /// polygon; returns `(shape_id, vertex_index, all_points)`.
    pub(super) fn hit_vertex(
        &self,
        screen_pos: Pos2,
        cam: &super::Camera,
    ) -> Option<(u32, usize, Vec<[f64; 2]>)> {
        if self.selected.len() != 1 {
            return None;
        }
        let id = *self.selected.first()?;
        let s = self.get(id)?;
        if s.kind != "polygon" {
            return None;
        }
        for (i, pt) in s.points.iter().enumerate() {
            if cam.to_screen(*pt).distance(screen_pos) <= HANDLE_R + 3.0 {
                return Some((id, i, s.points.clone()));
            }
        }
        None
    }

    /// Test if `screen_pos` is near a polygon edge; returns
    /// `(shape_id, insert_index, insertion_point)`.
    pub(super) fn hit_edge(
        &self,
        screen_pos: Pos2,
        cam: &super::Camera,
    ) -> Option<(u32, usize, [f64; 2])> {
        if self.selected.len() != 1 {
            return None;
        }
        let id = *self.selected.first()?;
        let s = self.get(id)?;
        if s.kind != "polygon" || s.points.len() < 3 {
            return None;
        }
        let n = s.points.len();
        let mut best: Option<(f32, usize, [f64; 2])> = None;
        for i in 0..n {
            let a = cam.to_screen(s.points[i]);
            let b = cam.to_screen(s.points[(i + 1) % n]);
            let ab = b - a;
            let t = ((screen_pos - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            let closest = a + ab * t;
            let d = screen_pos.distance(closest);
            if d <= SNAP && best.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
                let page_pt = [
                    s.points[i][0] + (s.points[(i + 1) % n][0] - s.points[i][0]) * t as f64,
                    s.points[i][1] + (s.points[(i + 1) % n][1] - s.points[i][1]) * t as f64,
                ];
                best = Some((d, (i + 1) % (n + 1), page_pt));
            }
        }
        best.map(|(_, idx, pt)| (id, idx, pt))
    }

    /// Cancel any in-progress drag.
    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
        self.resize = None;
        self.vertex_drag = None;
    }

    /// Whether any drag is active.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some() || self.resize.is_some() || self.vertex_drag.is_some()
    }

    pub(super) fn reload(&mut self, dir: &std::path::Path, page: usize) {
        let mut list = planpaint::shapes(dir, Some(page)).unwrap_or_default();
        list.sort_by_key(|s| (s.z_order, s.id));
        self.selected.retain(|id| list.iter().any(|s| s.id == *id));
        self.list = list;
        self.form = None;
        let mut protected = BTreeSet::new();
        if let Ok(h) = planpaint::history(dir) {
            for e in h.operations.iter().filter(|e| e.active) {
                match e.kind {
                    "protect" => protected.extend(e.shapes.iter().copied()),
                    "unprotect" => {
                        for s in &e.shapes {
                            protected.remove(s);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.protected = protected;
    }

    /// Draws every shape; selected ones brighter, protected ones dashed.
    /// For the single selected rectangle, draws 8 resize handles.
    /// For the single selected polygon, draws vertex circles.
    pub(super) fn draw(&self, painter: &egui::Painter, p: &Project) {
        for s in &self.list {
            let pts: Vec<Pos2> = s.points.iter().map(|&q| p.cam.to_screen(q)).collect();
            let selected = self.selected.contains(&s.id);
            let colour = if selected { SHAPE_SELECTED } else { SHAPE };
            let mut ring = pts.clone();
            ring.push(pts[0]);
            if self.protected.contains(&s.id) {
                for d in egui::Shape::dashed_line(&ring, Stroke::new(2.0, colour), 6.0, 4.0) {
                    painter.add(d);
                }
            } else {
                painter.add(egui::Shape::line(
                    ring,
                    Stroke::new(if selected { 2.5 } else { 1.5 }, colour),
                ));
            }
            if selected && self.selected.len() == 1 {
                if s.kind == "rect" {
                    let b = s.bbox_pt;
                    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                    for pt in [
                        [b[0], b[1]],
                        [cx, b[1]],
                        [b[2], b[1]],
                        [b[2], cy],
                        [b[2], b[3]],
                        [cx, b[3]],
                        [b[0], b[3]],
                        [b[0], cy],
                    ] {
                        let sp = p.cam.to_screen(pt);
                        painter.rect_filled(
                            Rect::from_center_size(sp, vec2(HANDLE_R * 2.0, HANDLE_R * 2.0)),
                            1.0,
                            Color32::WHITE,
                        );
                        painter.rect_stroke(
                            Rect::from_center_size(sp, vec2(HANDLE_R * 2.0, HANDLE_R * 2.0)),
                            1.0,
                            Stroke::new(1.5, colour),
                            egui::StrokeKind::Outside,
                        );
                    }
                } else {
                    for q in &pts {
                        painter.circle_filled(*q, HANDLE_R, Color32::WHITE);
                        painter.circle_stroke(*q, HANDLE_R, Stroke::new(1.5, colour));
                    }
                }
            } else if selected {
                for q in &pts {
                    painter.rect_filled(Rect::from_center_size(*q, vec2(6.0, 6.0)), 0.0, colour);
                }
            }
        }
    }
}

impl Project {
    /// `pos` (screen) snapped to a shape corner, a polygon point placed so
    /// far, or an ink edge near the cursor, in page points.
    fn snap(&self, pos: Pos2) -> ([f64; 2], bool) {
        let mut best: Option<(f32, [f64; 2])> = None;
        let mut consider = |q: [f64; 2]| {
            let d = self.cam.to_screen(q).distance(pos);
            if d <= SNAP && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, q));
            }
        };
        for s in &self.shapes.list {
            for &q in &s.points {
                consider(q);
            }
        }
        for &q in &self.shapes.polygon {
            consider(q);
        }
        if let Some((_, q)) = best {
            return (q, true);
        }
        // Ink edges: the nearest analysis pixel whose label differs from a
        // neighbour's, within the snap distance.
        if let Some(v) = &self.view {
            let (w, h) = v.size_px();
            let k = v.dpi() / 72.0;
            let page = self.cam.to_page(pos);
            let (cx, cy) = (page[0] * k, page[1] * k);
            let r = (f64::from(SNAP) / f64::from(self.cam.scale) * k).ceil() as i64;
            let labels = v.labels();
            let at = |x: i64, y: i64| labels[(y as u32 * w + x as u32) as usize];
            let mut near: Option<(f64, [f64; 2])> = None;
            for y in (cy as i64 - r).max(0)..(cy as i64 + r + 1).min(i64::from(h) - 1) {
                for x in (cx as i64 - r).max(0)..(cx as i64 + r + 1).min(i64::from(w) - 1) {
                    let l = at(x, y);
                    if l != at(x + 1, y) || l != at(x, y + 1) {
                        // The edge between this pixel and the next.
                        let e = [(x as f64 + 1.0), (y as f64 + 1.0)];
                        let d = (e[0] - cx).hypot(e[1] - cy);
                        if d <= r as f64 && near.is_none_or(|(nd, _)| d < nd) {
                            near = Some((d, [e[0] / k, e[1] / k]));
                        }
                    }
                }
            }
            if let Some((_, q)) = near {
                return (q, true);
            }
        }
        (self.cam.to_page(pos), false)
    }
}

impl App {
    /// The rectangle tool: drag a box (Shift: square).
    pub(super) fn rect_tool(
        p: &mut Project,
        ui: &egui::Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        shift: bool,
    ) -> Option<ShapeGeometry> {
        if response.drag_started_by(egui::PointerButton::Primary) {
            p.drag_from = ui
                .input(|i| i.pointer.press_origin())
                .or(response.interact_pointer_pos())
                .map(|q| p.snap(q).0);
        }
        let corner = |p: &Project, a: [f64; 2], pos: Pos2| {
            let mut b = p.snap(pos).0;
            if shift {
                let s = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
                b = [
                    a[0] + s.copysign(b[0] - a[0]),
                    a[1] + s.copysign(b[1] - a[1]),
                ];
            }
            b
        };
        if let (Some(a), Some(pos)) = (p.drag_from, response.interact_pointer_pos()) {
            let b = corner(p, a, pos);
            painter.rect_stroke(
                Rect::from_two_pos(p.cam.to_screen(a), p.cam.to_screen(b)),
                0.0,
                Stroke::new(2.0, SHAPE_SELECTED),
                egui::StrokeKind::Middle,
            );
        }
        if response.drag_stopped_by(egui::PointerButton::Primary)
            && let (Some(a), Some(pos)) = (p.drag_from.take(), response.interact_pointer_pos())
        {
            let b = corner(p, a, pos);
            let g = ShapeGeometry::Rect {
                x0: a[0].min(b[0]),
                y0: a[1].min(b[1]),
                x1: a[0].max(b[0]),
                y1: a[1].max(b[1]),
            };
            let s = p.cam.rect([a[0], a[1], b[0], b[1]]);
            if s.width() >= 3.0 && s.height() >= 3.0 {
                return Some(g);
            }
        }
        None
    }

    /// The polygon tool: click points; close on the first point, Enter or a
    /// double click; Backspace removes the last point; Shift locks to 0°,
    /// 45° or 90°. Returns the closed polygon, or an error to show.
    pub(super) fn polygon_tool(
        p: &mut Project,
        ui: &egui::Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        shift: bool,
    ) -> Option<Result<ShapeGeometry, String>> {
        let (enter, back) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Backspace),
            )
        });
        if back {
            p.shapes.polygon.pop();
        }
        let next = |p: &Project, pos: Pos2| {
            let (mut q, snapped) = p.snap(pos);
            if shift
                && !snapped
                && let Some(&last) = p.shapes.polygon.last()
            {
                q = lock_angle(last, p.cam.to_page(pos));
            }
            q
        };
        let mut close = enter;
        if response.double_clicked() {
            close = true;
        } else if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let pts = &p.shapes.polygon;
            if pts.len() >= 3 && p.cam.to_screen(pts[0]).distance(pos) <= SNAP {
                close = true;
            } else {
                let q = next(p, pos);
                if pts.last() != Some(&q) {
                    p.shapes.polygon.push(q);
                }
            }
        }
        // Preview: the placed points, the edge to the cursor and the
        // closing edge, red where it would cross an edge.
        let pts = p.shapes.polygon.clone();
        if !pts.is_empty() {
            let screen: Vec<Pos2> = pts.iter().map(|&q| p.cam.to_screen(q)).collect();
            painter.add(egui::Shape::line(
                screen.clone(),
                Stroke::new(2.0, SHAPE_SELECTED),
            ));
            for q in &screen {
                painter.circle_filled(*q, 3.0, SHAPE_SELECTED);
            }
            painter.circle_stroke(screen[0], SNAP, Stroke::new(1.0, SHAPE_SELECTED));
            if let Some(pos) = response.hover_pos() {
                let q = next(p, pos);
                let last = *pts.last().unwrap();
                let bad = pts
                    .windows(2)
                    .rev()
                    .skip(1)
                    .any(|e| crosses(e[0], e[1], last, q));
                let colour = if bad { BAD } else { SHAPE_SELECTED };
                painter.line_segment(
                    [*screen.last().unwrap(), p.cam.to_screen(q)],
                    Stroke::new(1.5, colour),
                );
                if pts.len() >= 2 {
                    painter.line_segment(
                        [p.cam.to_screen(q), screen[0]],
                        Stroke::new(1.0, colour.gamma_multiply(0.5)),
                    );
                }
                painter.circle_stroke(p.cam.to_screen(q), 4.0, Stroke::new(1.5, colour));
            }
        }
        if !close {
            return None;
        }
        let mut points = std::mem::take(&mut p.shapes.polygon);
        // A double click placed the same point twice.
        points.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
        if points.len() < 3 {
            return Some(Err("Çokgen için en az 3 nokta gerekir.".into()));
        }
        let g = ShapeGeometry::Polygon {
            points: points.clone(),
        };
        match g.validate() {
            Ok(()) => Some(Ok(g)),
            Err(e) => {
                // Keep the points so the user can fix the last one.
                p.shapes.polygon = points;
                Some(Err(format!("Çokgen kabul edilmedi: {e}")))
            }
        }
    }

    /// Records a new shape.
    pub(super) fn create_shape_task(p: &Project, g: ShapeGeometry) -> Task {
        let (dir, page) = (p.dir.clone(), p.page);
        Box::new(move |_| {
            let (s, r) = planpaint::create_shape(&dir, Actor::User, page, "", 0, g, None)
                .map_err(|e| e.to_string())?;
            Ok(Outcome::Message(format!(
                "Şekil {} eklendi ({}) · {:.0} pt²",
                s.id, r.op, s.area_pt2
            )))
        })
    }

    // ----- Inspector -------------------------------------------------------

    pub(super) fn shape_tab(&mut self, ui: &mut egui::Ui) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut action: Option<(&'static str, Task)> = None;
        let mut zoom = None;
        let mut picked: Option<(u32, bool)> = None;
        ui.weak("▭ sürükle (Shift: kare) · ⬠ tıkla; ilk noktaya / Enter / çift tık kapanır; Backspace geri; Shift 45°");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut p.tool, Tool::Rect, "▭ Dikdörtgen");
            ui.selectable_value(&mut p.tool, Tool::Polygon, "⬠ Çokgen");
        });
        ui.separator();
        let busy = p.studio.busy.is_some();
        let mpp = p.studio.scale.as_ref().map(|s| s.meters_per_point);
        let unit = if mpp.is_some() { "m" } else { "pt" };
        let k = mpp.unwrap_or(1.0);
        // The inspector of one selected shape.
        let single = (p.shapes.selected.len() == 1)
            .then(|| p.shapes.selected.first().copied())
            .flatten()
            .and_then(|id| p.shapes.get(id).cloned());
        if let Some(s) = &single {
            if p.shapes.form.as_ref().is_none_or(|f| f.id != s.id) {
                p.shapes.form = Some(Form {
                    id: s.id,
                    name: s.name.clone(),
                    z_order: s.z_order,
                    rect: (s.kind == "rect").then(|| {
                        let b = s.bbox_pt;
                        [b[0], b[1], b[2] - b[0], b[3] - b[1]]
                    }),
                });
            }
            let f = p.shapes.form.as_mut().unwrap();
            ui.strong(format!(
                "Şekil {} · {}",
                s.id,
                if s.kind == "rect" {
                    "dikdörtgen"
                } else {
                    "çokgen"
                }
            ));
            egui::Grid::new("shape-form").num_columns(2).show(ui, |ui| {
                ui.label("Ad");
                ui.text_edit_singleline(&mut f.name);
                ui.end_row();
                ui.label("Sıra (z)");
                ui.add(egui::DragValue::new(&mut f.z_order).range(-1000..=1000));
                ui.end_row();
                if let Some(r) = &mut f.rect {
                    for (i, label) in ["x", "y", "Genişlik", "Yükseklik"].iter().enumerate() {
                        ui.label(*label);
                        let mut v = r[i] * k;
                        let min = if i >= 2 { 0.001 } else { -1e6 };
                        if ui
                            .add(
                                egui::DragValue::new(&mut v)
                                    .speed(0.01)
                                    .range(min..=1e6)
                                    .suffix(format!(" {unit}")),
                            )
                            .changed()
                        {
                            r[i] = v / k;
                        }
                        ui.end_row();
                    }
                }
            });
            ui.weak(format!("Alan: {}", p.studio.area(s.area_pt2)));
            if ui.add_enabled(!busy, egui::Button::new("Uygula")).clicked() {
                let geometry = match f.rect {
                    Some([x, y, w, h]) => ShapeGeometry::Rect {
                        x0: x,
                        y0: y,
                        x1: x + w,
                        y1: y + h,
                    },
                    None => ShapeGeometry::Polygon {
                        points: s.points.clone(),
                    },
                };
                let (dir, id, name, z) = (p.dir.clone(), s.id, f.name.clone(), f.z_order);
                action = Some((
                    "Şekli güncelle",
                    Box::new(move |_| {
                        let (s, r) = planpaint::transform_shape(
                            &dir,
                            Actor::User,
                            id,
                            geometry,
                            Some(&name),
                            Some(z),
                            None,
                        )
                        .map_err(|e| e.to_string())?;
                        Ok(Outcome::Message(format!(
                            "Şekil {} güncellendi ({})",
                            s.id, r.op
                        )))
                    }),
                ));
            }
        }
        if !p.shapes.selected.is_empty() {
            let ids: Vec<u32> = p.shapes.selected.iter().copied().collect();
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(format!("Seçili şekilleri sil ({})", ids.len())),
                )
                .clicked()
            {
                let dir = p.dir.clone();
                action = Some((
                    "Şekil sil",
                    Box::new(move |_| {
                        for id in &ids {
                            planpaint::delete_shape(&dir, Actor::User, *id, None)
                                .map_err(|e| e.to_string())?;
                        }
                        Ok(Outcome::Message(format!(
                            "{} şekil silindi (geri alınabilir)",
                            ids.len()
                        )))
                    }),
                ));
            }
            ui.weak(
                "Boyamak ya da korumak için Boya sekmesini kullanın; seçili şekillere uygulanır.",
            );
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("⬆ Öne")).clicked()
                    && let Some(&id) = p.shapes.selected.iter().next()
                    && let Some(s) = p.shapes.get(id)
                {
                    let new_z = s.z_order + 1;
                    let dir = p.dir.clone();
                    let g = s.points.clone();
                    let kind = s.kind;
                    let geometry = if kind == "rect" {
                        let b = s.bbox_pt;
                        ShapeGeometry::Rect {
                            x0: b[0],
                            y0: b[1],
                            x1: b[2],
                            y1: b[3],
                        }
                    } else {
                        ShapeGeometry::Polygon { points: g }
                    };
                    action = Some((
                        "Öne getir",
                        Box::new(move |_| {
                            let (s, r) = planpaint::transform_shape(
                                &dir,
                                Actor::User,
                                id,
                                geometry,
                                None,
                                Some(new_z),
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(Outcome::Message(format!(
                                "Şekil {} z={} ({})",
                                s.id, s.z_order, r.op
                            )))
                        }),
                    ));
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("⬇ Arkaya"))
                    .clicked()
                    && let Some(&id) = p.shapes.selected.iter().next()
                    && let Some(s) = p.shapes.get(id)
                {
                    let new_z = s.z_order - 1;
                    let dir = p.dir.clone();
                    let g = s.points.clone();
                    let kind = s.kind;
                    let geometry = if kind == "rect" {
                        let b = s.bbox_pt;
                        ShapeGeometry::Rect {
                            x0: b[0],
                            y0: b[1],
                            x1: b[2],
                            y1: b[3],
                        }
                    } else {
                        ShapeGeometry::Polygon { points: g }
                    };
                    action = Some((
                        "Arkaya gönder",
                        Box::new(move |_| {
                            let (s, r) = planpaint::transform_shape(
                                &dir,
                                Actor::User,
                                id,
                                geometry,
                                None,
                                Some(new_z),
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(Outcome::Message(format!(
                                "Şekil {} z={} ({})",
                                s.id, s.z_order, r.op
                            )))
                        }),
                    ));
                }
                if ui
                    .add_enabled(!busy, egui::Button::new("⎘ Kopyala"))
                    .clicked()
                    && let Some(&id) = p.shapes.selected.iter().next()
                    && let Some(s) = p.shapes.get(id)
                {
                    let dir = p.dir.clone();
                    let page = p.page;
                    let name = s.name.clone();
                    let geometry = if s.kind == "rect" {
                        let b = s.bbox_pt;
                        ShapeGeometry::Rect {
                            x0: b[0] + 10.0,
                            y0: b[1] + 10.0,
                            x1: b[2] + 10.0,
                            y1: b[3] + 10.0,
                        }
                    } else {
                        ShapeGeometry::Polygon {
                            points: s
                                .points
                                .iter()
                                .map(|p| [p[0] + 10.0, p[1] + 10.0])
                                .collect(),
                        }
                    };
                    action = Some((
                        "Kopyala",
                        Box::new(move |_| {
                            let (s, r) = planpaint::create_shape(
                                &dir,
                                Actor::User,
                                page,
                                &name,
                                0,
                                geometry,
                                None,
                            )
                            .map_err(|e| e.to_string())?;
                            Ok(Outcome::Message(format!(
                                "Şekil {} kopyalandı ({})",
                                s.id, r.op
                            )))
                        }),
                    ));
                }
            });
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("shapes")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for s in p.shapes.list.iter().rev() {
                    let text = format!(
                        "#{} {}{} · {}{}",
                        s.id,
                        if s.kind == "rect" { "▭" } else { "⬠" },
                        if s.name.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", s.name)
                        },
                        p.studio.area(s.area_pt2),
                        if p.shapes.protected.contains(&s.id) {
                            " · korumalı"
                        } else {
                            ""
                        }
                    );
                    if ui
                        .selectable_label(p.shapes.selected.contains(&s.id), text)
                        .clicked()
                    {
                        picked = Some((s.id, ui.input(|i| i.modifiers.shift)));
                        zoom = Some(s.bbox_pt);
                    }
                }
                if p.shapes.list.is_empty() {
                    ui.weak("Bu sayfada şekil yok.");
                }
            });
        if let Some((id, add)) = picked {
            p.shapes.click(id, add, false);
            p.selection.clear();
        }
        if let Some(b) = zoom {
            p.zoom_to = Some(b);
        }
        if let Some((what, task)) = action {
            self.run_task(what, true, None, task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_tests_and_angle_lock() {
        let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!(inside(&sq, [5.0, 5.0]));
        assert!(!inside(&sq, [15.0, 5.0]));
        let l = lock_angle([0.0, 0.0], [10.0, 1.0]);
        assert!((l[1]).abs() < 1e-9 && (l[0] - 101f64.sqrt()).abs() < 1e-9);
        let d = lock_angle([0.0, 0.0], [10.0, 9.0]);
        assert!((d[0] - d[1]).abs() < 1e-9);
        assert!(crosses([0.0, 0.0], [10.0, 10.0], [0.0, 10.0], [10.0, 0.0]));
        assert!(!crosses([0.0, 0.0], [10.0, 0.0], [10.0, 0.0], [10.0, 10.0]));
    }
}
