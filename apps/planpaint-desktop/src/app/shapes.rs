//! Manual shapes on the canvas (task G4, ADR 0008): the rectangle and
//! polygon tools, shape selection and the shape inspector.

use super::{App, Project, Tool};
use crate::engine::{Outcome, Task};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, vec2};
use planpaint::{Actor, ShapeGeometry, ShapeInfo};
use std::collections::BTreeSet;

const SHAPE: Color32 = Color32::from_rgb(0, 150, 140);
const SHAPE_SELECTED: Color32 = Color32::from_rgb(0, 200, 255);
const BAD: Color32 = Color32::from_rgb(220, 50, 50);
/// Snap distance, screen points.
const SNAP: f32 = 8.0;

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
            if selected {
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
        ui.heading("Şekiller");
        ui.weak("Dikdörtgen: sürükleyin (Shift: kare). Çokgen: tıklayın; ilk noktaya, Enter'a ya da çift tıklayınca kapanır; Backspace son noktayı siler; Shift 45°'ye kilitler.");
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
