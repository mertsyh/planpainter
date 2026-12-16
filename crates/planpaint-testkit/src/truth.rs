//! Machine-readable ground truth written next to each fixture PDF.

use crate::fixtures::FixtureSpec;
use crate::geometry::{PagePoint, Polygon};
use crate::page::LayerVisibility;
use crate::raster::{LABEL_FIRST_ROOM, LABEL_IGNORE, LABEL_OUTSIDE, LABEL_WALL, LabelMap};
use serde::Serialize;

pub const TRUTH_FORMAT: &str = "planpaint-fixture-truth";
pub const TRUTH_SCHEMA_VERSION: u32 = 1;

pub const CONVENTIONS: &str = "Coordinates are in canonical page space: displayed page \
(after /Rotate), CropBox-relative, origin top-left, y down, unit = PDF point x UserUnit. \
Label-map pixel (i, j) has its centre at ((i + 0.5) * 72 / dpi, (j + 0.5) * 72 / dpi) and \
belongs to a polygon when that centre is inside it. Label maps are 16-bit grayscale PNGs.";

#[derive(Clone, Debug, Serialize)]
pub struct GroundTruth {
    pub format: &'static str,
    pub schema_version: u32,
    pub fixture: String,
    pub description: String,
    pub coordinate_space: &'static str,
    pub conventions: &'static str,
    pub page: PageTruth,
    pub labels: Vec<LabelEntry>,
    pub rooms: Vec<RoomTruth>,
    pub openings: Vec<OpeningTruth>,
    pub texts: Vec<TextTruth>,
    pub label_maps: Vec<LabelMapTruth>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PageTruth {
    pub width_pt: f64,
    pub height_pt: f64,
    pub rotation_degrees: u32,
    pub user_unit: f64,
    pub media_box: [f64; 4],
    pub crop_box: [f64; 4],
    pub white_background: bool,
    /// `"visible"`, `"hidden"`, or absent when furniture is not on a layer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub furniture_layer: Option<&'static str>,
    /// A black square is drawn in the MediaBox margin; it must not appear in a render.
    pub outside_crop_marker: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LabelEntry {
    pub value: u16,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RoomTruth {
    pub label: u16,
    pub name: String,
    pub polygon: Polygon,
    pub area_pt2: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct OpeningTruth {
    pub polygon: Polygon,
    pub has_door_swing: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct TextTruth {
    pub text: String,
    pub baseline_start: PagePoint,
    pub size_pt: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LabelMapTruth {
    pub dpi: u32,
    pub width: u32,
    pub height: u32,
    pub file: String,
    pub preview_file: String,
}

pub fn label_map_file(fixture: &str, dpi: u32) -> String {
    format!("{fixture}.labels-{dpi}dpi.png")
}

pub fn preview_file(fixture: &str, dpi: u32) -> String {
    format!("{fixture}.preview-{dpi}dpi.png")
}

pub fn build(spec: &FixtureSpec, maps: &[LabelMap]) -> GroundTruth {
    let scene = &spec.scene;
    let page = &scene.page;

    let mut labels = vec![
        LabelEntry {
            value: LABEL_OUTSIDE,
            kind: "outside",
            name: None,
        },
        LabelEntry {
            value: LABEL_WALL,
            kind: "wall",
            name: None,
        },
    ];
    let mut rooms = Vec::with_capacity(scene.rooms.len());
    for (n, room) in scene.rooms.iter().enumerate() {
        let label = LABEL_FIRST_ROOM + n as u16;
        labels.push(LabelEntry {
            value: label,
            kind: "room",
            name: Some(room.name.clone()),
        });
        rooms.push(RoomTruth {
            label,
            name: room.name.clone(),
            polygon: room.polygon.clone(),
            area_pt2: room.polygon.area(),
        });
    }
    labels.push(LabelEntry {
        value: LABEL_IGNORE,
        kind: "ignore",
        name: None,
    });

    GroundTruth {
        format: TRUTH_FORMAT,
        schema_version: TRUTH_SCHEMA_VERSION,
        fixture: spec.name.to_string(),
        description: spec.description.to_string(),
        coordinate_space: "page_pt",
        conventions: CONVENTIONS,
        page: PageTruth {
            width_pt: page.width_pt,
            height_pt: page.height_pt,
            rotation_degrees: page.rotation.degrees(),
            user_unit: page.user_unit,
            media_box: page.media_box().to_array(),
            crop_box: page.crop_box().to_array(),
            white_background: page.white_background,
            furniture_layer: page
                .furniture_layer
                .filter(|_| !scene.furniture.is_empty())
                .map(|v| match v {
                    LayerVisibility::Visible => "visible",
                    LayerVisibility::Hidden => "hidden",
                }),
            outside_crop_marker: page.crop_margin > 0.0,
        },
        labels,
        rooms,
        openings: scene
            .openings
            .iter()
            .map(|o| OpeningTruth {
                polygon: o.polygon.clone(),
                has_door_swing: o.swing.is_some(),
            })
            .collect(),
        texts: scene
            .texts
            .iter()
            .map(|t| TextTruth {
                text: t.text.clone(),
                baseline_start: t.at,
                size_pt: t.size,
            })
            .collect(),
        label_maps: maps
            .iter()
            .map(|m| LabelMapTruth {
                dpi: m.dpi,
                width: m.width,
                height: m.height,
                file: label_map_file(spec.name, m.dpi),
                preview_file: preview_file(spec.name, m.dpi),
            })
            .collect(),
    }
}
