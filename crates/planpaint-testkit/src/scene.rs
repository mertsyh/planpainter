//! Scene description of a synthetic architectural plan, in canonical page space.

use crate::geometry::{PagePoint, Polygon};
use crate::page::PageSetup;
use std::collections::BTreeSet;

/// A room with a known interior. Its polygon is the floor area between walls.
/// Furniture outlines, text, hatches, and door swings inside a room belong to the room
/// (the floor continues underneath them).
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    pub polygon: Polygon,
}

/// A door swing: the open leaf plus a quarter-circle arc back to the closed position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorSwing {
    pub hinge: PagePoint,
    pub radius: f64,
    /// Direction of the open leaf in degrees, in canonical space (x right, y down,
    /// so positive angles turn clockwise on screen). The closed position is at
    /// `open_angle_deg + 90`.
    pub open_angle_deg: f64,
}

/// A gap in a wall (door or passage). Its polygon is ambiguous ground truth
/// and is labelled "ignore".
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub polygon: Polygon,
    pub swing: Option<DoorSwing>,
}

/// Parallel 45° hatch lines clipped to an area.
#[derive(Clone, Debug, PartialEq)]
pub struct Hatch {
    pub area: Polygon,
    pub spacing: f64,
}

/// Text drawn with the standard Helvetica font. ASCII only.
#[derive(Clone, Debug, PartialEq)]
pub struct TextItem {
    pub text: String,
    /// Start of the baseline.
    pub at: PagePoint,
    pub size: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub page: PageSetup,
    /// Solid-filled wall polygons (poché).
    pub walls: Vec<Polygon>,
    pub rooms: Vec<Room>,
    pub openings: Vec<Opening>,
    /// Stroked furniture outlines.
    pub furniture: Vec<Polygon>,
    pub hatches: Vec<Hatch>,
    pub texts: Vec<TextItem>,
}

/// Maximum number of rooms, so that labels fit in u16 next to the reserved values.
pub const MAX_ROOMS: usize = (u16::MAX - 3) as usize;

impl Scene {
    pub fn validate(&self) -> Result<(), String> {
        self.page.validate()?;
        let (w, h) = (self.page.width_pt, self.page.height_pt);
        let check_point = |what: &str, p: PagePoint| -> Result<(), String> {
            if !(p.x.is_finite() && p.y.is_finite()) {
                return Err(format!("{what}: non-finite coordinate"));
            }
            if p.x < 0.0 || p.y < 0.0 || p.x > w || p.y > h {
                return Err(format!("{what}: point ({}, {}) outside the page", p.x, p.y));
            }
            Ok(())
        };
        let check_polygon = |what: &str, poly: &Polygon| -> Result<(), String> {
            if poly.points.len() < 3 {
                return Err(format!("{what}: polygon needs at least 3 points"));
            }
            poly.points.iter().try_for_each(|&p| check_point(what, p))?;
            if poly.area() <= 0.0 {
                return Err(format!("{what}: polygon has zero area"));
            }
            Ok(())
        };

        for wall in &self.walls {
            check_polygon("wall", wall)?;
        }
        if self.rooms.len() > MAX_ROOMS {
            return Err(format!("too many rooms (max {MAX_ROOMS})"));
        }
        let mut names = BTreeSet::new();
        for room in &self.rooms {
            if room.name.trim().is_empty() {
                return Err("room name must not be empty".into());
            }
            if !names.insert(room.name.as_str()) {
                return Err(format!("duplicate room name {:?}", room.name));
            }
            check_polygon(&format!("room {:?}", room.name), &room.polygon)?;
        }
        for opening in &self.openings {
            check_polygon("opening", &opening.polygon)?;
            if let Some(s) = opening.swing {
                check_point("door hinge", s.hinge)?;
                if !(s.radius.is_finite() && s.radius > 0.0 && s.open_angle_deg.is_finite()) {
                    return Err("door swing needs a finite positive radius and finite angle".into());
                }
            }
        }
        for f in &self.furniture {
            check_polygon("furniture", f)?;
        }
        for hatch in &self.hatches {
            check_polygon("hatch", &hatch.area)?;
            if !(hatch.spacing.is_finite() && hatch.spacing > 0.0) {
                return Err("hatch spacing must be finite and positive".into());
            }
        }
        for t in &self.texts {
            check_point("text", t.at)?;
            if t.text.is_empty() || !t.text.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
                return Err(format!(
                    "text {:?} must be non-empty printable ASCII",
                    t.text
                ));
            }
            if !(t.size.is_finite() && t.size > 0.0) {
                return Err("text size must be finite and positive".into());
            }
        }
        Ok(())
    }
}
