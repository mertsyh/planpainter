//! Catalog of synthetic plan fixtures.
//!
//! Page transforms and pen variants reuse the same canonical drawing and
//! ground-truth geometry.

use crate::geometry::{PagePoint, Polygon};
use crate::page::{LayerVisibility, PageSetup, Pen, Rotation, mm_to_pt};
use crate::scene::{DoorSwing, Hatch, Opening, Room, Scene, TextItem};

#[derive(Clone, Debug, PartialEq)]
pub struct FixtureSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub scene: Scene,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Polygon {
    Polygon::rect(x, y, w, h)
}

fn text(s: &str, x: f64, y: f64, size: f64) -> TextItem {
    TextItem {
        text: s.to_string(),
        at: PagePoint::new(x, y),
        size,
    }
}

fn room(name: &str, polygon: Polygon) -> Room {
    Room {
        name: name.to_string(),
        polygon,
    }
}

fn door(gap: Polygon, hinge: (f64, f64), radius: f64, open_angle_deg: f64) -> Opening {
    Opening {
        polygon: gap,
        swing: Some(DoorSwing {
            hinge: PagePoint::new(hinge.0, hinge.1),
            radius,
            open_angle_deg,
        }),
    }
}

/// Two rectangular rooms joined by a plain gap: the minimal leakage case.
pub fn basic_two_rooms() -> Scene {
    Scene {
        page: PageSetup {
            width_pt: mm_to_pt(297.0),
            height_pt: mm_to_pt(210.0),
            ..PageSetup::a3_landscape()
        },
        walls: vec![
            rect(100.0, 100.0, 500.0, 10.0),
            rect(100.0, 390.0, 500.0, 10.0),
            rect(100.0, 110.0, 10.0, 280.0),
            rect(590.0, 110.0, 10.0, 280.0),
            rect(345.0, 110.0, 10.0, 100.0),
            rect(345.0, 250.0, 10.0, 140.0),
        ],
        rooms: vec![
            room("LEFT", rect(110.0, 110.0, 235.0, 280.0)),
            room("RIGHT", rect(355.0, 110.0, 235.0, 280.0)),
        ],
        openings: vec![Opening {
            polygon: rect(345.0, 210.0, 10.0, 40.0),
            swing: None,
        }],
        furniture: vec![],
        hatches: vec![],
        texts: vec![
            text("LEFT", 200.0, 250.0, 12.0),
            text("RIGHT", 440.0, 250.0, 12.0),
        ],
    }
}

/// Five-room apartment: an L-shaped room, a closet, door gaps with swings, furniture
/// outlines, room labels, a dimension string outside the building, and a hatched floor.
pub fn apartment(page: PageSetup) -> Scene {
    let bedroom = Polygon::new(vec![
        PagePoint::new(506.0, 110.0),
        PagePoint::new(874.0, 110.0),
        PagePoint::new(874.0, 226.0),
        PagePoint::new(990.0, 226.0),
        PagePoint::new(990.0, 400.0),
        PagePoint::new(506.0, 400.0),
    ]);
    Scene {
        page,
        walls: vec![
            // Exterior (10 pt), entrance gap at x 800..840 in the bottom wall.
            rect(100.0, 100.0, 900.0, 10.0),
            rect(100.0, 690.0, 700.0, 10.0),
            rect(840.0, 690.0, 160.0, 10.0),
            rect(100.0, 110.0, 10.0, 580.0),
            rect(990.0, 110.0, 10.0, 580.0),
            // Living | bedroom partition, gap y 300..340.
            rect(500.0, 110.0, 6.0, 190.0),
            rect(500.0, 340.0, 6.0, 350.0),
            // Bedroom | kitchen partition, gap x 700..740.
            rect(506.0, 400.0, 194.0, 6.0),
            rect(740.0, 400.0, 250.0, 6.0),
            // Living | bath partition, gap x 250..290.
            rect(110.0, 450.0, 140.0, 6.0),
            rect(290.0, 450.0, 210.0, 6.0),
            // Closet walls, gap y 140..180.
            rect(874.0, 110.0, 6.0, 30.0),
            rect(874.0, 180.0, 6.0, 46.0),
            rect(880.0, 220.0, 110.0, 6.0),
        ],
        rooms: vec![
            room("LIVING", rect(110.0, 110.0, 390.0, 340.0)),
            room("BEDROOM", bedroom),
            room("CLOSET", rect(880.0, 110.0, 110.0, 110.0)),
            room("BATH", rect(110.0, 456.0, 390.0, 234.0)),
            room("KITCHEN", rect(506.0, 406.0, 484.0, 284.0)),
        ],
        openings: vec![
            door(rect(800.0, 690.0, 40.0, 10.0), (800.0, 690.0), 40.0, -90.0),
            door(rect(500.0, 300.0, 6.0, 40.0), (506.0, 300.0), 40.0, 0.0),
            door(rect(700.0, 400.0, 40.0, 6.0), (740.0, 406.0), 40.0, 90.0),
            door(rect(250.0, 450.0, 40.0, 6.0), (250.0, 450.0), 40.0, -90.0),
            door(rect(874.0, 140.0, 6.0, 40.0), (880.0, 140.0), 40.0, 0.0),
        ],
        furniture: vec![
            rect(150.0, 150.0, 180.0, 60.0),  // sofa
            rect(250.0, 300.0, 100.0, 60.0),  // table
            rect(600.0, 150.0, 140.0, 180.0), // bed
            rect(130.0, 600.0, 160.0, 70.0),  // bathtub
            rect(530.0, 640.0, 240.0, 40.0),  // kitchen counter
        ],
        hatches: vec![Hatch {
            area: rect(110.0, 456.0, 390.0, 234.0),
            spacing: 12.0,
        }],
        texts: vec![
            text("LIVING", 260.0, 260.0, 14.0),
            text("A=12.5 m2", 262.0, 280.0, 8.0),
            text("BEDROOM", 760.0, 300.0, 14.0),
            text("CLOSET", 905.0, 170.0, 9.0),
            text("BATH", 330.0, 540.0, 14.0),
            text("KITCHEN", 620.0, 520.0, 14.0),
            text("9.00 m", 520.0, 85.0, 8.0),
        ],
    }
}

/// All fixtures, in a stable order.
pub fn catalog() -> Vec<FixtureSpec> {
    let base = PageSetup::a3_landscape();
    let mut out = vec![
        FixtureSpec {
            name: "basic-two-rooms",
            description: "Two rooms joined by a plain wall gap; A4 landscape, no rotation.",
            scene: basic_two_rooms(),
        },
        FixtureSpec {
            name: "apartment",
            description: "Five-room apartment, A3 landscape, no page transforms.",
            scene: apartment(base.clone()),
        },
    ];
    for (name, rotation) in [
        ("apartment-rot90", Rotation::R90),
        ("apartment-rot180", Rotation::R180),
        ("apartment-rot270", Rotation::R270),
    ] {
        out.push(FixtureSpec {
            name,
            description: "Apartment written with a /Rotate value; same displayed page and truth.",
            scene: apartment(PageSetup {
                rotation,
                ..base.clone()
            }),
        });
    }
    out.extend([
        FixtureSpec {
            name: "apartment-cropbox",
            description: "Apartment with a CropBox inset in a larger MediaBox, and a marker outside the CropBox.",
            scene: apartment(PageSetup { crop_margin: 36.0, ..base.clone() }),
        },
        FixtureSpec {
            name: "apartment-userunit2",
            description: "Apartment written with /UserUnit 2; same displayed page and truth.",
            scene: apartment(PageSetup { user_unit: 2.0, ..base.clone() }),
        },
        FixtureSpec {
            name: "apartment-white-bg",
            description: "Apartment with an opaque white full-page rectangle drawn first (common in CAD exports).",
            scene: apartment(PageSetup { white_background: true, ..base.clone() }),
        },
        FixtureSpec {
            name: "apartment-ocg-visible",
            description: "Apartment with furniture in an optional-content layer, visible by default.",
            scene: apartment(PageSetup {
                furniture_layer: Some(LayerVisibility::Visible),
                ..base.clone()
            }),
        },
        FixtureSpec {
            name: "apartment-ocg-hidden",
            description: "Apartment with furniture in an optional-content layer, hidden by default.",
            scene: apartment(PageSetup {
                furniture_layer: Some(LayerVisibility::Hidden),
                ..base.clone()
            }),
        },
        FixtureSpec {
            name: "apartment-combined",
            description: "Apartment with /Rotate 270, CropBox inset, /UserUnit 2, white background, and a furniture layer.",
            scene: apartment(PageSetup {
                rotation: Rotation::R270,
                crop_margin: 36.0,
                user_unit: 2.0,
                white_background: true,
                furniture_layer: Some(LayerVisibility::Visible),
                ..base.clone()
            }),
        },
        FixtureSpec {
            name: "apartment-grey-hairlines",
            description: "Apartment with unfilled 0.1 pt mid-grey wall outlines (RGB 0.55).",
            scene: apartment(PageSetup {
                wall_pens: vec![Pen::new([0.55; 3], 0.1)],
                ..base.clone()
            }),
        },
        FixtureSpec {
            name: "apartment-coloured-pens",
            description: "Apartment with 0.1 pt red, yellow, cyan and green CAD-style wall outlines.",
            scene: apartment(PageSetup {
                // Synthetic light pens for the threshold failure observed in 1.10.
                // Full-coverage darkness is 85–111 using 255 minus mean RGB.
                wall_pens: vec![
                    Pen::new([1.0, 0.35, 0.35], 0.1),
                    Pen::new([1.0, 1.0, 0.0], 0.1),
                    Pen::new([0.0, 1.0, 1.0], 0.1),
                    Pen::new([0.35, 1.0, 0.35], 0.1),
                ],
                ..base
            }),
        },
    ]);
    out
}
