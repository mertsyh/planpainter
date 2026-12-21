//! Painting styles as data (task Q3, `docs/PAINTING_STYLE.md` v2.0).
//!
//! A profile names surfaces (hall floor, table, chair, column, ...) with a
//! target sRGB tone, the texture asset that carries it (an ambientCG name
//! such as `Wood068`, looked up as a project material whose id is the
//! lower-case name unless the caller maps it to another id), the real tile
//! size and whether the grain follows the long side. [`Engine::apply_style`]
//! paints every region of an analysis by its kind hint, or by an explicit
//! surface per region, in one batch: a surface whose texture is not defined
//! in the project is painted in its flat target colour and reported as
//! missing, never as a look-alike of another material.

use crate::paint::{
    MaterialPaint, PaintRequest, SolidPaint, active_materials, current_revision, history_err,
};
use crate::{Engine, ErrorKind, RegionKind, Result, err};
use planpaint_domain::{Actor, ChildPolicy, Material, Opacity, PatternSettings, Rgb};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// One surface of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Surface {
    /// `floor-hall`, `table`, `chair`, ...
    pub id: &'static str,
    /// What it is for.
    pub use_for: &'static str,
    /// Texture asset (ambientCG name), `None` for a flat colour.
    pub texture: Option<&'static str>,
    /// Target sRGB tone.
    pub tone: [u8; 3],
    /// Real tile side in metres the texture is shown at; `None` keeps the
    /// material's own tile size.
    pub tile_m: Option<f64>,
    pub opacity: f64,
    /// The texture's width axis follows the long side of each area.
    pub grain: bool,
}

/// A named, versioned painting profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Profile {
    pub id: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    pub surfaces: &'static [Surface],
    /// The surface each region kind gets unless told otherwise; kinds not
    /// listed are left for the painter to assign region by region.
    pub kinds: &'static [(RegionKind, &'static str)],
}

const fn tex(
    id: &'static str,
    use_for: &'static str,
    texture: &'static str,
    tone: [u8; 3],
    tile_m: Option<f64>,
    grain: bool,
) -> Surface {
    Surface {
        id,
        use_for,
        texture: Some(texture),
        tone,
        tile_m,
        opacity: 1.0,
        grain,
    }
}

const fn flat(id: &'static str, use_for: &'static str, tone: [u8; 3], opacity: f64) -> Surface {
    Surface {
        id,
        use_for,
        texture: None,
        tone,
        tile_m: None,
        opacity,
        grain: false,
    }
}

/// Surfaces every profile shares (`PAINTING_STYLE.md` §2).
const COLUMN: Surface = flat(
    "column",
    "cut concrete walls and columns (hatch stays visible)",
    [48, 48, 48],
    1.0,
);
const WALL_EXTERIOR: Surface = flat(
    "wall-exterior",
    "exterior walls, parapets",
    [69, 69, 69],
    1.0,
);
const STAIR: Surface = flat(
    "stair",
    "a whole stair: treads, landings, side strips",
    [226, 227, 226],
    1.0,
);
/// Lifts are always dark grey, never wood or a floor material (maintainer,
/// 2026-12-21); leaving them unpainted is the other choice.
const LIFT_CAR: Surface = flat("lift-car", "lift car", [96, 99, 101], 1.0);
const LIFT_SHAFT: Surface = flat("lift-shaft", "lift shaft, lift pit", [96, 99, 101], 1.0);
const SANITARY: Surface = flat("sanitary", "WC pans, basins, showers", [246, 246, 244], 1.0);

const KINDS: &[(RegionKind, &str)] = &[
    (RegionKind::Room, "floor-room"),
    (RegionKind::Stair, "stair"),
    (RegionKind::Wall, "column"),
];

const STYLE_3: &[Surface] = &[
    tex(
        "floor-hall",
        "corridor, open office, hall, approved terrace",
        "Marble005",
        [232, 232, 229],
        Some(0.8),
        false,
    ),
    tex(
        "floor-room",
        "closed room, meeting room",
        "Marble019",
        [222, 222, 219],
        Some(0.6),
        false,
    ),
    tex(
        "floor-wc",
        "WC floor",
        "Marble019",
        [214, 214, 212],
        Some(0.3),
        false,
    ),
    tex(
        "floor-kitchen",
        "kitchen",
        "Marble005",
        [208, 208, 205],
        Some(0.3),
        false,
    ),
    tex(
        "floor-service",
        "service, storage, plant room",
        "Concrete034",
        [176, 177, 176],
        None,
        false,
    ),
    tex("table", "tables", "Wood068", [150, 133, 108], None, true),
    tex(
        "counter",
        "bar body, curved counter, slats",
        "Wood095",
        [186, 166, 134],
        None,
        true,
    ),
    tex(
        "shelf",
        "bookcase, shelf, dark bench",
        "Wood049",
        [84, 74, 60],
        None,
        true,
    ),
    tex(
        "stone-top",
        "stone counter top",
        "Marble019",
        [240, 240, 238],
        None,
        false,
    ),
    flat("chair", "chairs, upholstery", [52, 56, 64], 1.0),
    flat("wall-interior", "interior walls", [52, 54, 54], 1.0),
    WALL_EXTERIOR,
    COLUMN,
    STAIR,
    LIFT_CAR,
    LIFT_SHAFT,
    flat("glazing", "glazing", [200, 216, 226], 0.85),
    SANITARY,
];

const STYLE_2: &[Surface] = &[
    tex(
        "floor-hall",
        "open circulation",
        "Marble014",
        [212, 204, 190],
        Some(0.6),
        false,
    ),
    tex(
        "floor-room",
        "office, reading, meeting (parquet, one direction per space)",
        "WoodFloor047",
        [184, 170, 152],
        None,
        true,
    ),
    tex(
        "floor-wc",
        "WC, small tiles",
        "Marble021",
        [206, 201, 191],
        Some(0.3),
        false,
    ),
    tex(
        "floor-kitchen",
        "kitchen",
        "Marble020",
        [200, 194, 184],
        None,
        false,
    ),
    tex(
        "floor-service",
        "plant room",
        "Concrete034",
        [176, 177, 176],
        None,
        false,
    ),
    tex("table", "tables", "Wood049", [80, 70, 62], None, true),
    tex("counter", "counters", "Wood049", [80, 70, 62], None, true),
    tex("shelf", "shelves", "Wood049", [80, 70, 62], None, true),
    tex(
        "chair",
        "chairs",
        "Leather025",
        [206, 203, 197],
        None,
        false,
    ),
    flat("wall-interior", "interior walls", [26, 24, 23], 1.0),
    WALL_EXTERIOR,
    COLUMN,
    STAIR,
    LIFT_CAR,
    LIFT_SHAFT,
    flat("glazing", "glazing", [196, 214, 224], 0.85),
    SANITARY,
];

/// The built-in profiles; the first is the default.
pub const PROFILES: &[Profile] = &[
    Profile {
        id: "style-3",
        version: "2.0",
        description: "light marble, oak, anthracite (default)",
        surfaces: STYLE_3,
        kinds: KINDS,
    },
    Profile {
        id: "style-2",
        version: "2.0",
        description: "warm beige stone, dark wood",
        surfaces: STYLE_2,
        kinds: KINDS,
    },
];

/// The profile named `id`.
pub fn profile(id: &str) -> Result<&'static Profile> {
    PROFILES.iter().find(|p| p.id == id).ok_or_else(|| {
        let names: Vec<_> = PROFILES.iter().map(|p| p.id).collect();
        err(
            ErrorKind::Input,
            format!("unknown style profile {id:?}; use one of {names:?}"),
        )
    })
}

impl Profile {
    fn surface(&self, id: &str) -> Result<&'static Surface> {
        self.surfaces.iter().find(|s| s.id == id).ok_or_else(|| {
            err(
                ErrorKind::Input,
                format!("profile {} has no surface {id:?}", self.id),
            )
        })
    }
}

/// What [`Engine::apply_style`] does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleRequest {
    /// A profile id; [`PROFILES`]`[0]` if `None`.
    pub profile: Option<String>,
    /// Analysis whose regions are painted; the latest if `None`.
    pub analysis_revision: Option<u64>,
    /// Per kind: a surface, or `None` to leave that kind out. Kinds not
    /// named keep the profile's mapping.
    pub kinds: BTreeMap<String, Option<String>>,
    /// Per region: a surface, or `None` to leave it out; wins over its kind.
    pub regions: BTreeMap<u32, Option<String>>,
    /// Texture asset (any case) → project material id, where the id is not
    /// the lower-case asset name.
    pub materials: BTreeMap<String, String>,
    /// Plan only: report what would be painted, record nothing.
    pub dry_run: bool,
}

/// One paint of a style.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StylePaint {
    pub surface: &'static str,
    pub regions: Vec<u32>,
    /// The material used, or `None` for the flat target colour.
    pub material: Option<String>,
    pub tone: String,
    /// `op-NNNNNN`; `None` on a dry run.
    pub op: Option<String>,
    pub pixels: u64,
}

/// A surface painted flat because its texture is not defined.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissingTexture {
    pub surface: &'static str,
    pub texture: &'static str,
    /// The material id that was looked for.
    pub material: String,
}

/// The result of [`Engine::apply_style`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StyleReport {
    pub profile: &'static str,
    pub version: &'static str,
    pub analysis_revision: u64,
    /// Project revision after the paints (unchanged on a dry run).
    pub project_revision: u64,
    pub dry_run: bool,
    pub paints: Vec<StylePaint>,
    pub missing: Vec<MissingTexture>,
    /// Regions left unpainted, by kind: kinds the profile does not map
    /// (furniture, strips, symbols) unless assigned region by region.
    pub unassigned: BTreeMap<&'static str, Vec<u32>>,
}

/// Tread pieces: at most this thin (a tread is 25 to 30 cm, 18 pt at 1:50
/// is 32 cm) and this small.
const TREAD_MAX_PT: f64 = 18.0;
const TREAD_MAX_AREA_PT2: f64 = 300.0;

/// Most paints one style call records.
pub const MAX_STYLE_PAINTS: usize = 500;

fn kind_named(name: &str) -> Result<RegionKind> {
    RegionKind::ALL
        .into_iter()
        .find(|k| k.name() == name)
        .ok_or_else(|| err(ErrorKind::Input, format!("unknown region kind {name:?}")))
}

/// Tile scale so a material's tile is shown at `tile_m`, within the
/// allowed range.
fn scale_for(material: &Material, tile_m: f64) -> f64 {
    (tile_m / material.tile_size_m[0] * 100.0).clamp(
        planpaint_domain::material::MIN_SCALE_PERCENT,
        planpaint_domain::material::MAX_SCALE_PERCENT,
    )
}

impl Engine {
    /// Paints an analysis in a style profile in one batch (task Q3). Rooms,
    /// stairs and walls take the profile's surface for their kind; other
    /// kinds and single regions are assigned in the request. Rooms leave
    /// the regions inside them to their own surfaces. A surface with grain
    /// is one paint per region, so each area turns its own way. Thin strips
    /// inside a stair's box (treads cut apart by a walking line) are painted
    /// with the stair.
    pub fn apply_style(
        &self,
        dir: &Path,
        actor: Actor,
        request: StyleRequest,
        expected_revision: Option<u64>,
    ) -> Result<StyleReport> {
        let profile = match &request.profile {
            Some(id) => profile(id)?,
            None => &PROFILES[0],
        };
        let mut by_kind: BTreeMap<&'static str, Option<&'static Surface>> = BTreeMap::new();
        for (kind, surface) in profile.kinds {
            by_kind.insert(kind.name(), Some(profile.surface(surface)?));
        }
        for (kind, surface) in &request.kinds {
            let kind = kind_named(kind)?;
            let surface = surface.as_deref().map(|s| profile.surface(s)).transpose()?;
            by_kind.insert(kind.name(), surface);
        }
        let mut by_region: BTreeMap<u32, Option<&'static Surface>> = BTreeMap::new();
        for (&region, surface) in &request.regions {
            let surface = surface.as_deref().map(|s| profile.surface(s)).transpose()?;
            by_region.insert(region, surface);
        }
        let revision = current_revision(dir, expected_revision)?;
        let analysis = self.regions(dir, request.analysis_revision)?;
        let known: BTreeMap<u32, RegionKind> =
            analysis.regions.iter().map(|r| (r.id, r.kind)).collect();
        if let Some(id) = by_region.keys().find(|id| !known.contains_key(id)) {
            return Err(err(
                ErrorKind::Input,
                format!(
                    "region {id} is not an assessed region of analysis {}",
                    analysis.revision
                ),
            ));
        }
        // Tread pieces a stair merge missed (a walking-line arrow or text
        // across the treads cuts them into short runs): thin, small strips
        // inside a stair region's box take that stair's surface unless the
        // request names them.
        let mut treads: BTreeMap<u32, &'static Surface> = BTreeMap::new();
        for stair in analysis
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Stair)
        {
            let surface = match by_region.get(&stair.id) {
                Some(s) => *s,
                None => by_kind.get(RegionKind::Stair.name()).copied().flatten(),
            };
            let Some(surface) = surface else { continue };
            let [x0, y0, x1, y1] = stair.bbox_pt;
            for r in &analysis.regions {
                let [a0, b0, a1, b1] = r.bbox_pt;
                let thin = (a1 - a0).min(b1 - b0) <= TREAD_MAX_PT;
                if r.kind == RegionKind::Strip
                    && !by_region.contains_key(&r.id)
                    && thin
                    && r.area_pt2 <= TREAD_MAX_AREA_PT2
                    && a0 >= x0 - 2.0
                    && b0 >= y0 - 2.0
                    && a1 <= x1 + 2.0
                    && b1 <= y1 + 2.0
                {
                    treads.insert(r.id, surface);
                }
            }
        }
        // Treads of the same flight just outside the stair's box: a thin,
        // small strip of about the same size (within 30 %) touching a tread
        // already taken (gap ≤ 1.5 pt) joins it, repeated until none does.
        let tread_like = |r: &crate::RegionReport| {
            let [a0, b0, a1, b1] = r.bbox_pt;
            r.kind == RegionKind::Strip
                && !by_region.contains_key(&r.id)
                && (a1 - a0).min(b1 - b0) <= TREAD_MAX_PT
                && r.area_pt2 <= TREAD_MAX_AREA_PT2
        };
        let similar = |p: [f64; 4], q: [f64; 4]| {
            let close = |u: f64, v: f64| (u - v).abs() <= 0.3 * u.max(v);
            let touch = p[0] <= q[2] + 1.5
                && q[0] <= p[2] + 1.5
                && p[1] <= q[3] + 1.5
                && q[1] <= p[3] + 1.5;
            touch && close(p[2] - p[0], q[2] - q[0]) && close(p[3] - p[1], q[3] - q[1])
        };
        loop {
            let mut grown = Vec::new();
            for r in analysis.regions.iter().filter(|r| tread_like(r)) {
                if treads.contains_key(&r.id) {
                    continue;
                }
                let joined = analysis
                    .regions
                    .iter()
                    .find(|t| treads.contains_key(&t.id) && similar(t.bbox_pt, r.bbox_pt));
                if let Some(t) = joined {
                    grown.push((r.id, treads[&t.id]));
                }
            }
            if grown.is_empty() {
                break;
            }
            treads.extend(grown);
        }
        // Each region's surface, in profile order.
        let mut groups: Vec<(&'static Surface, Vec<u32>)> = Vec::new();
        let mut unassigned: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
        for r in &analysis.regions {
            let surface = match by_region.get(&r.id) {
                Some(s) => *s,
                None => treads
                    .get(&r.id)
                    .copied()
                    .or_else(|| by_kind.get(r.kind.name()).copied().flatten()),
            };
            match surface {
                Some(s) => match groups.iter_mut().find(|(g, _)| g.id == s.id) {
                    Some((_, ids)) => ids.push(r.id),
                    None => groups.push((s, vec![r.id])),
                },
                None if !by_region.contains_key(&r.id) => {
                    unassigned.entry(r.kind.name()).or_default().push(r.id)
                }
                None => {}
            }
        }
        let order = |s: &Surface| profile.surfaces.iter().position(|p| p.id == s.id);
        groups.sort_by_key(|(s, _)| order(s));
        let history = planpaint_store_fs::load_history(dir).map_err(history_err)?;
        let library = active_materials(&history);
        let mut missing = Vec::new();
        let mut plan: Vec<(&'static Surface, Vec<u32>, Option<String>, PaintRequest)> = Vec::new();
        for (surface, ids) in groups {
            let material = surface.texture.map(|t| {
                let id = request
                    .materials
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(t))
                    .map_or_else(|| t.to_ascii_lowercase(), |(_, v)| v.clone());
                (t, id)
            });
            let defined = match &material {
                Some((t, id)) => match library.get(id) {
                    Some(m) => Some(m),
                    None => {
                        missing.push(MissingTexture {
                            surface: surface.id,
                            texture: t,
                            material: id.clone(),
                        });
                        None
                    }
                },
                None => None,
            };
            let opacity = Opacity::new(surface.opacity)
                .ok_or_else(|| err(ErrorKind::Engine, "bad profile opacity"))?;
            let make = |regions: Vec<u32>| -> PaintRequest {
                match defined {
                    Some(m) => {
                        let settings = PatternSettings {
                            scale_percent: surface
                                .tile_m
                                .map_or(m.defaults.scale_percent, |t| scale_for(m, t)),
                            opacity,
                            tone: Some(Rgb(surface.tone)),
                            grain: surface.grain,
                            ..m.defaults
                        };
                        PaintRequest::Material(MaterialPaint {
                            analysis_revision: Some(analysis.revision),
                            regions,
                            children: ChildPolicy::Exclude,
                            material: m.id.clone(),
                            settings: Some(settings),
                        })
                    }
                    None => PaintRequest::Solid(SolidPaint {
                        analysis_revision: Some(analysis.revision),
                        regions,
                        children: ChildPolicy::Exclude,
                        color: Rgb(surface.tone),
                        opacity,
                    }),
                }
            };
            let used = defined.map(|m| m.id.clone());
            if defined.is_some() && surface.grain {
                for id in ids {
                    plan.push((surface, vec![id], used.clone(), make(vec![id])));
                }
            } else {
                plan.push((surface, ids.clone(), used, make(ids)));
            }
        }
        if plan.is_empty() {
            return Err(err(ErrorKind::Input, "the style assigns no region"));
        }
        let ops: Vec<Option<crate::OpReport>> = if request.dry_run {
            vec![None; plan.len()]
        } else {
            let paints = plan.iter().map(|p| p.3.clone()).collect();
            self.record_paints(dir, actor, paints, Some(revision), MAX_STYLE_PAINTS)?
                .into_iter()
                .map(Some)
                .collect()
        };
        let project_revision = ops
            .iter()
            .flatten()
            .map(|o| o.project_revision)
            .max()
            .unwrap_or(revision);
        Ok(StyleReport {
            profile: profile.id,
            version: profile.version,
            analysis_revision: analysis.revision,
            project_revision,
            dry_run: request.dry_run,
            paints: plan
                .into_iter()
                .zip(ops)
                .map(|((surface, regions, material, _), op)| StylePaint {
                    surface: surface.id,
                    regions,
                    material,
                    tone: Rgb(surface.tone).to_hex(),
                    pixels: op.as_ref().map_or(0, |o| o.pixels),
                    op: op.map(|o| o.op),
                })
                .collect(),
            missing,
            unassigned,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_are_consistent() {
        for p in PROFILES {
            for (_, s) in p.kinds {
                p.surface(s).unwrap();
            }
            for (i, s) in p.surfaces.iter().enumerate() {
                assert!(
                    p.surfaces[..i].iter().all(|o| o.id != s.id),
                    "{} {}",
                    p.id,
                    s.id
                );
                assert!(Opacity::new(s.opacity).is_some());
                assert!(!s.grain || s.texture.is_some());
            }
        }
        assert_eq!(PROFILES[0].id, "style-3");
        assert!(profile("style-9").is_err());
    }
}
