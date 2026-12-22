//! Painting tools (task 4.1): paints, history, materials, scale, painted
//! preview and export. Every write is recorded as the agent, so the D-024
//! approval policy applies; refusals come back as `approval` errors.

use crate::{Args, CONTRACT, Server, ToolError, ToolResult, input};
use planpaint::{
    Actor, BlendMode, ChildPolicy, DEFAULT_BUDGET_BYTES, ExportFormat, Layers, MAX_BATCH,
    MAX_STYLE_PAINTS, MaterialPaint, Opacity, PaintRequest, PatternSettings, RatioSource, Rgb,
    ShapeFill, ShapePaint, SolidPaint, StyleRequest,
};
use serde_json::{Map, Value, json};

/// Longest side of a painted preview, pixels.
pub(crate) const MAX_PREVIEW_PX: f64 = 1600.0;
/// Most regions one paint may name.
const MAX_REGIONS: usize = 10_000;
/// Highest export dpi over MCP (bounds memory per call).
const MAX_EXPORT_DPI: u64 = 600;
const MAX_STEM: usize = 100;

impl Args<'_> {
    fn number(&self, key: &str) -> Result<Option<f64>, ToolError> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|f| f.is_finite())
                .map(Some)
                .ok_or_else(|| input(format!("{key} must be a number"))),
        }
    }

    fn string(&self, key: &str) -> Result<Option<&str>, ToolError> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .map(Some)
                .ok_or_else(|| input(format!("{key} must be a string"))),
        }
    }

    fn flag(&self, key: &str) -> Result<Option<bool>, ToolError> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_bool()
                .map(Some)
                .ok_or_else(|| input(format!("{key} must be true or false"))),
        }
    }

    fn ids(&self, key: &str) -> Result<Vec<u32>, ToolError> {
        let err = || input(format!("{key} must be an array of region ids"));
        let list = self.0.get(key).and_then(Value::as_array).ok_or_else(err)?;
        if list.is_empty() || list.len() > MAX_REGIONS {
            return Err(input(format!("{key} must name 1 to {MAX_REGIONS} regions")));
        }
        list.iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(err)
            })
            .collect()
    }

    fn children(&self) -> Result<ChildPolicy, ToolError> {
        match self.0.get("children") {
            None | Some(Value::Null) => Ok(ChildPolicy::Include),
            Some(Value::String(s)) if s == "include" => Ok(ChildPolicy::Include),
            Some(Value::String(s)) if s == "exclude" => Ok(ChildPolicy::Exclude),
            Some(Value::Array(_)) => {
                let mut ids = self.ids("children")?;
                ids.sort_unstable();
                ids.dedup();
                Ok(ChildPolicy::Select(ids))
            }
            _ => Err(input(
                "children must be \"include\", \"exclude\" or an array of region ids",
            )),
        }
    }

    fn opacity(&self) -> Result<Option<Opacity>, ToolError> {
        self.number("opacity")?
            .map(|o| Opacity::new(o).ok_or_else(|| input("opacity must be in [0, 1]")))
            .transpose()
    }

    fn expected(&self) -> Result<Option<u64>, ToolError> {
        self.uint("expected_revision", None, 0, u64::MAX)
    }

    fn page(&self) -> Result<usize, ToolError> {
        Ok(self
            .uint("page", Some(1), 1, u64::from(u32::MAX))?
            .unwrap_or(1) as usize
            - 1)
    }

    fn layers(&self) -> Result<Option<Layers>, ToolError> {
        let Some(v) = self.0.get("layers").filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let err = || input("layers must be an array of drawing, solid, material, annotations");
        let mut l = Layers {
            drawing: false,
            solid: false,
            material: false,
            annotations: false,
        };
        for name in v.as_array().ok_or_else(err)? {
            match name.as_str() {
                Some("drawing") => l.drawing = true,
                Some("solid") => l.solid = true,
                Some("material") => l.material = true,
                Some("annotations") => l.annotations = true,
                _ => return Err(err()),
            }
        }
        Ok(Some(l))
    }
}

const SOLID_KEYS: &[&str] = &[
    "regions",
    "color",
    "opacity",
    "children",
    "analysis_revision",
    "expected_revision",
];
const MATERIAL_KEYS: &[&str] = &[
    "regions",
    "material",
    "opacity",
    "rotation_degrees",
    "scale_percent",
    "blend",
    "tone",
    "grain",
    "offset_m",
    "children",
    "analysis_revision",
    "expected_revision",
];
const SHAPE_SOLID_KEYS: &[&str] = &["shapes", "color", "opacity", "expected_revision"];
const SHAPE_MATERIAL_KEYS: &[&str] = &[
    "shapes",
    "material",
    "opacity",
    "rotation_degrees",
    "scale_percent",
    "blend",
    "tone",
    "grain",
    "offset_m",
    "expected_revision",
];
const MAX_SHAPES: usize = 1_000;

/// Keys of one batch item: no project or expected revision of its own.
fn item_keys(keys: &[&'static str]) -> Vec<&'static str> {
    keys.iter()
        .copied()
        .filter(|&k| k != "expected_revision")
        .chain(["type"])
        .collect()
}

fn with_project(keys: &[&'static str]) -> Vec<&'static str> {
    std::iter::once("project")
        .chain(keys.iter().copied())
        .collect()
}

fn shape_ids(args: &Args<'_>) -> Result<Vec<u32>, ToolError> {
    let err = || input("shapes must be an array of shape ids");
    let list = args
        .0
        .get("shapes")
        .and_then(Value::as_array)
        .ok_or_else(err)?;
    if list.is_empty() || list.len() > MAX_SHAPES {
        return Err(input(format!("shapes must name 1 to {MAX_SHAPES} shapes")));
    }
    list.iter()
        .map(|v| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(err)
        })
        .collect()
}

fn shape_solid(args: &Args<'_>) -> Result<PaintRequest, ToolError> {
    let color = args
        .string("color")?
        .and_then(Rgb::from_hex)
        .ok_or_else(|| input("color must be \"#RRGGBB\""))?;
    Ok(PaintRequest::Shape(ShapePaint {
        shapes: shape_ids(args)?,
        fill: ShapeFill::Solid {
            color,
            opacity: args.opacity()?.unwrap_or(Opacity::FULL),
        },
    }))
}

fn shape_material(
    args: &Args<'_>,
    dir: &std::path::Path,
    expected: &mut Option<u64>,
) -> Result<PaintRequest, ToolError> {
    let material = args
        .string("material")?
        .ok_or_else(|| input("material (an id from list_materials) is required"))?
        .to_string();
    let opacity = args.opacity()?;
    let rotation = args.number("rotation_degrees")?;
    let scale = args.number("scale_percent")?;
    let blend = args
        .string("blend")?
        .map(|b| BlendMode::parse(b).ok_or_else(|| input("blend must be multiply or normal")))
        .transpose()?;
    let tone = args
        .string("tone")?
        .map(|t| Rgb::from_hex(t).ok_or_else(|| input("tone must be \"#RRGGBB\"")))
        .transpose()?;
    let grain = args.flag("grain")?;
    let offset = match args.0.get("offset_m") {
        None | Some(Value::Null) => None,
        Some(v) => match v
            .as_array()
            .map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>())
        {
            Some(a) if a.len() == 2 && a.iter().all(|x| x.is_some_and(f64::is_finite)) => {
                Some([a[0].unwrap(), a[1].unwrap()])
            }
            _ => return Err(input("offset_m must be [dx, dy] in metres")),
        },
    };
    let settings = if opacity.is_some()
        || rotation.is_some()
        || scale.is_some()
        || blend.is_some()
        || tone.is_some()
        || grain.is_some()
        || offset.is_some()
    {
        if expected.is_none() {
            *expected = Some(planpaint::history(dir)?.revision);
        }
        let d = planpaint::material_defaults(dir, &material)?;
        Some(PatternSettings {
            opacity: opacity.unwrap_or(d.opacity),
            rotation_degrees: rotation.unwrap_or(d.rotation_degrees),
            scale_percent: scale.unwrap_or(d.scale_percent),
            blend: blend.unwrap_or(d.blend),
            tone: tone.or(d.tone),
            grain: grain.unwrap_or(d.grain),
            offset_m: offset.unwrap_or(d.offset_m),
            ..d
        })
    } else {
        None
    };
    Ok(PaintRequest::Shape(ShapePaint {
        shapes: shape_ids(args)?,
        fill: ShapeFill::Material { material, settings },
    }))
}

fn solid(args: &Args<'_>) -> Result<PaintRequest, ToolError> {
    let color = args
        .string("color")?
        .and_then(Rgb::from_hex)
        .ok_or_else(|| input("color must be \"#RRGGBB\""))?;
    Ok(PaintRequest::Solid(SolidPaint {
        analysis_revision: args.uint("analysis_revision", None, 1, u64::MAX)?,
        regions: args.ids("regions")?,
        children: args.children()?,
        color,
        opacity: args.opacity()?.unwrap_or(Opacity::FULL),
    }))
}

/// A material paint; overrides apply to the material's defaults, read at
/// the revision the paint must still find, which is pinned in `expected`.
fn material(
    args: &Args<'_>,
    dir: &std::path::Path,
    expected: &mut Option<u64>,
) -> Result<PaintRequest, ToolError> {
    let material = args
        .string("material")?
        .ok_or_else(|| input("material (an id from list_materials) is required"))?
        .to_string();
    let opacity = args.opacity()?;
    let rotation = args.number("rotation_degrees")?;
    let scale = args.number("scale_percent")?;
    let blend = args
        .string("blend")?
        .map(|b| BlendMode::parse(b).ok_or_else(|| input("blend must be multiply or normal")))
        .transpose()?;
    let tone = args
        .string("tone")?
        .map(|t| Rgb::from_hex(t).ok_or_else(|| input("tone must be \"#RRGGBB\"")))
        .transpose()?;
    let grain = args.flag("grain")?;
    let offset = match args.0.get("offset_m") {
        None | Some(Value::Null) => None,
        Some(v) => match v
            .as_array()
            .map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>())
        {
            Some(a) if a.len() == 2 && a.iter().all(|x| x.is_some_and(f64::is_finite)) => {
                Some([a[0].unwrap(), a[1].unwrap()])
            }
            _ => return Err(input("offset_m must be [dx, dy] in metres")),
        },
    };
    let regions = args.ids("regions")?;
    let children = args.children()?;
    let analysis_revision = args.uint("analysis_revision", None, 1, u64::MAX)?;
    if args
        .expected()?
        .is_some_and(|e| expected.is_some_and(|x| x != e))
    {
        return Err(input("expected_revision differs from the batch's"));
    }
    let settings = if opacity.is_some()
        || rotation.is_some()
        || scale.is_some()
        || blend.is_some()
        || tone.is_some()
        || grain.is_some()
        || offset.is_some()
    {
        if expected.is_none() {
            *expected = Some(planpaint::history(dir)?.revision);
        }
        let d = planpaint::material_defaults(dir, &material)?;
        Some(PatternSettings {
            opacity: opacity.unwrap_or(d.opacity),
            rotation_degrees: rotation.unwrap_or(d.rotation_degrees),
            scale_percent: scale.unwrap_or(d.scale_percent),
            blend: blend.unwrap_or(d.blend),
            tone: tone.or(d.tone),
            grain: grain.unwrap_or(d.grain),
            offset_m: offset.unwrap_or(d.offset_m),
            ..d
        })
    } else {
        None
    };
    Ok(PaintRequest::Material(MaterialPaint {
        analysis_revision,
        regions,
        children,
        material,
        settings,
    }))
}

fn op(project: &str, r: &planpaint::OpReport) -> Value {
    json!({"contract": CONTRACT, "project": project, "op": r.op,
        "revision": r.project_revision, "analysis_revision": r.analysis_revision,
        "pixels": r.pixels, "area_pt2": r.area_pt2})
}

impl Server {
    pub(crate) fn paint_solid(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &with_project(SOLID_KEYS))?;
        let name = args.project()?;
        let request = solid(&args)?;
        let expected = args.expected()?;
        let dir = self.dir(name)?;
        let r = self
            .engine()?
            .paint_batch(&dir, Actor::Agent, vec![request], expected)?;
        Ok((op(name, &r[0]), None))
    }

    pub(crate) fn paint_material(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &with_project(MATERIAL_KEYS))?;
        let name = args.project()?;
        let mut expected = args.expected()?;
        let dir = self.dir(name)?;
        let request = material(&args, &dir, &mut expected)?;
        let r = self
            .engine()?
            .paint_batch(&dir, Actor::Agent, vec![request], expected)?;
        Ok((op(name, &r[0]), None))
    }

    pub(crate) fn paint_shape_solid(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &with_project(SHAPE_SOLID_KEYS))?;
        let name = args.project()?;
        let request = shape_solid(&args)?;
        let expected = args.expected()?;
        let dir = self.dir(name)?;
        let r = self
            .engine()?
            .paint_batch(&dir, Actor::Agent, vec![request], expected)?;
        Ok((op(name, &r[0]), None))
    }

    pub(crate) fn paint_shape_material(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &with_project(SHAPE_MATERIAL_KEYS))?;
        let name = args.project()?;
        let mut expected = args.expected()?;
        let dir = self.dir(name)?;
        let request = shape_material(&args, &dir, &mut expected)?;
        let r = self
            .engine()?
            .paint_batch(&dir, Actor::Agent, vec![request], expected)?;
        Ok((op(name, &r[0]), None))
    }

    pub(crate) fn protect_shapes(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "shapes", "expected_revision"])?;
        let name = args.project()?;
        let shapes = shape_ids(&args)?;
        let expected = args.expected()?;
        let dir = self.dir(name)?;
        let r = planpaint::protect_shapes(&dir, Actor::Agent, &shapes, true, expected)?;
        Ok((op(name, &r), None))
    }

    pub(crate) fn list_shapes(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "page"])?;
        let name = args.project()?;
        let page = args
            .uint("page", None, 1, u64::from(u32::MAX))?
            .map(|p| p as usize - 1);
        let dir = self.dir(name)?;
        let shapes = planpaint::shapes(&dir, page)?;
        Ok((
            json!({"contract": CONTRACT, "project": name, "shapes": shapes}),
            None,
        ))
    }

    /// Several paints, all or nothing (task 4.2).
    pub(crate) fn paint_batch(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "paints", "expected_revision"])?;
        let name = args.project()?;
        let mut expected = args.expected()?;
        let items = args
            .0
            .get("paints")
            .and_then(Value::as_array)
            .filter(|l| !l.is_empty() && l.len() <= MAX_BATCH)
            .ok_or_else(|| {
                input(format!(
                    "paints must be an array of 1 to {MAX_BATCH} paints"
                ))
            })?;
        let dir = self.dir(name)?;
        let mut requests = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let at = |e: ToolError| ToolError {
                kind: e.kind,
                message: format!("paint {}: {}", i + 1, e.message),
            };
            let kind = item.get("type").and_then(Value::as_str);
            let request = match kind {
                Some("solid") => {
                    let keys = item_keys(SOLID_KEYS);
                    solid(&Args::new(item, &keys).map_err(at)?).map_err(at)?
                }
                Some("material") => {
                    let keys = item_keys(MATERIAL_KEYS);
                    let a = Args::new(item, &keys).map_err(at)?;
                    material(&a, &dir, &mut expected).map_err(at)?
                }
                Some("shape_solid") => {
                    let keys = item_keys(SHAPE_SOLID_KEYS);
                    shape_solid(&Args::new(item, &keys).map_err(at)?).map_err(at)?
                }
                Some("shape_material") => {
                    let keys = item_keys(SHAPE_MATERIAL_KEYS);
                    let a = Args::new(item, &keys).map_err(at)?;
                    shape_material(&a, &dir, &mut expected).map_err(at)?
                }
                _ => {
                    return Err(at(input(
                        "type must be solid, material, shape_solid or shape_material",
                    )));
                }
            };
            requests.push(request);
        }
        let r = self
            .engine()?
            .paint_batch(&dir, Actor::Agent, requests, expected)?;
        let ops: Vec<Value> = r
            .iter()
            .map(|o| {
                json!({"op": o.op, "analysis_revision": o.analysis_revision,
                    "pixels": o.pixels, "area_pt2": o.area_pt2})
            })
            .collect();
        Ok((
            json!({"contract": CONTRACT, "project": name,
                "revision": r[0].project_revision, "paints": ops}),
            None,
        ))
    }

    /// The built-in style profiles (task Q3).
    pub(crate) fn list_styles(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project"])?;
        let name = args.project()?;
        self.locate(name)?;
        Ok((
            json!({"contract": CONTRACT, "project": name, "profiles": planpaint::PROFILES}),
            None,
        ))
    }

    /// Delivery check of a painted page (task Q4).
    pub(crate) fn check_delivery(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "page"])?;
        let name = args.project()?;
        let page = args.page()?;
        let dir = self.dir(name)?;
        let r = self
            .engine()?
            .delivery_check(&dir, page, DEFAULT_BUDGET_BYTES)?;
        let mut v = json!(r);
        if let Some(o) = v.as_object_mut() {
            o.insert("contract".into(), json!(CONTRACT));
            o.insert("project".into(), json!(name));
        }
        Ok((v, None))
    }

    /// Paints an analysis in a style profile in one batch (task Q3).
    pub(crate) fn apply_style(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &[
                "project",
                "profile",
                "kinds",
                "regions",
                "materials",
                "dry_run",
                "analysis_revision",
                "expected_revision",
            ],
        )?;
        let name = args.project()?;
        let map = |key: &str| -> Result<Vec<(String, Option<String>)>, ToolError> {
            let err = || input(format!("{key} must be an object of strings or nulls"));
            match args.0.get(key) {
                None | Some(Value::Null) => Ok(Vec::new()),
                Some(Value::Object(o)) => o
                    .iter()
                    .map(|(k, v)| match v {
                        Value::Null => Ok((k.clone(), None)),
                        Value::String(s) => Ok((k.clone(), Some(s.clone()))),
                        _ => Err(err()),
                    })
                    .collect(),
                Some(_) => Err(err()),
            }
        };
        let regions = map("regions")?
            .into_iter()
            .map(|(k, v)| {
                k.parse::<u32>()
                    .ok()
                    .filter(|&n| n > 0)
                    .map(|n| (n, v))
                    .ok_or_else(|| input(format!("regions: {k:?} is not a region id")))
            })
            .collect::<Result<_, _>>()?;
        let materials = map("materials")?
            .into_iter()
            .map(|(k, v)| {
                v.map(|v| (k, v))
                    .ok_or_else(|| input("materials values are material ids"))
            })
            .collect::<Result<_, _>>()?;
        let request = StyleRequest {
            profile: args.string("profile")?.map(str::to_string),
            analysis_revision: args.uint("analysis_revision", None, 1, u64::MAX)?,
            kinds: map("kinds")?.into_iter().collect(),
            regions,
            materials,
            dry_run: args.flag("dry_run")?.unwrap_or(false),
        };
        let expected = args.expected()?;
        let dir = self.dir(name)?;
        let r = self
            .engine()?
            .apply_style(&dir, Actor::Agent, request, expected)?;
        let mut v = json!(r);
        if let Some(o) = v.as_object_mut() {
            o.insert("contract".into(), json!(CONTRACT));
            o.insert("project".into(), json!(name));
            o.insert("revision".into(), json!(r.project_revision));
        }
        Ok((v, None))
    }

    /// Protects regions from paint (task 4.4). Agents may protect any
    /// region; lifting protection is the user's.
    pub(crate) fn protect(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &[
                "project",
                "regions",
                "children",
                "analysis_revision",
                "expected_revision",
            ],
        )?;
        let name = args.project()?;
        let request = planpaint::Protection {
            analysis_revision: args.uint("analysis_revision", None, 1, u64::MAX)?,
            regions: args.ids("regions")?,
            children: args.children()?,
            on: true,
        };
        let expected = args.expected()?;
        let dir = self.dir(name)?;
        let r = planpaint::protect(&dir, Actor::Agent, request, expected)?;
        Ok((op(name, &r), None))
    }

    /// Undoes or redoes `count` operations (default 1; a batch's length
    /// reverses the whole batch). Stops at the first refusal and reports
    /// how far it got.
    pub(crate) fn undo_redo(&mut self, arguments: &Value, redo: bool) -> ToolResult {
        let args = Args::new(arguments, &["project", "count", "expected_revision"])?;
        let name = args.project()?;
        let count = args
            .uint("count", Some(1), 1, MAX_STYLE_PAINTS as u64)?
            .unwrap_or(1);
        let mut expected = args.expected()?;
        let dir = self.dir(name)?;
        let (mut head, mut revision, mut done) = (None, None, 0u64);
        while done < count {
            // Agents move only across their own operations (Codex 4A review).
            let step = if redo {
                planpaint::redo_as(&dir, Actor::Agent, expected).map(|(h, r)| (Some(h), r))
            } else {
                planpaint::undo_as(&dir, Actor::Agent, expected)
            };
            match step {
                Ok((h, r)) => {
                    head = h;
                    revision = Some(r);
                    expected = Some(r);
                    done += 1;
                }
                Err(e) if done == 0 => return Err(e.into()),
                Err(e) => {
                    let e = ToolError::from(e);
                    return Err(ToolError {
                        kind: e.kind,
                        message: format!(
                            "{} {done} of {count} operations, then: {} (project revision {})",
                            if redo { "redid" } else { "undid" },
                            e.message,
                            revision.unwrap_or_default()
                        ),
                    });
                }
            }
        }
        Ok((
            json!({"contract": CONTRACT, "project": name, "head": head,
                "revision": revision, "count": done}),
            None,
        ))
    }

    pub(crate) fn get_history(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project"])?;
        let name = args.project()?;
        let dir = self.dir(name)?;
        let h = planpaint::history(&dir)?;
        let mut v = json!(h);
        insert(&mut v, name);
        Ok((v, None))
    }

    pub(crate) fn list_materials(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project"])?;
        let name = args.project()?;
        let dir = self.dir(name)?;
        let m = planpaint::materials(&dir)?;
        Ok((
            json!({"contract": CONTRACT, "project": name, "materials": m}),
            None,
        ))
    }

    pub(crate) fn get_scale(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "page"])?;
        let name = args.project()?;
        let page = args.page()?;
        let dir = self.dir(name)?;
        let s = planpaint::page_scale(&dir, page)?;
        Ok((
            json!({"contract": CONTRACT, "project": name, "page": page + 1, "scale": s}),
            None,
        ))
    }

    /// Agents may record a scale read from the page (`detected`) or a
    /// manual one, or calibrate; `declared` is the user's word only.
    pub(crate) fn set_scale(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &[
                "project",
                "page",
                "ratio",
                "source",
                "calibration",
                "expected_revision",
            ],
        )?;
        let name = args.project()?;
        let page = args.page()?;
        let expected = args.expected()?;
        let scale = match (args.number("ratio")?, args.0.get("calibration")) {
            (Some(n), None) => {
                let source = match args.string("source")?.unwrap_or("manual") {
                    "detected" => RatioSource::Detected,
                    "manual" => RatioSource::Manual,
                    _ => {
                        return Err(input(
                            "source must be detected or manual (declared is the user's)",
                        ));
                    }
                };
                planpaint::ratio(n, source)?
            }
            (None, Some(c)) if args.0.get("source").is_none() => {
                let err = || input("calibration must be {from: [x, y], to: [x, y], length_m}");
                let point = |k: &str| -> Result<[f64; 2], ToolError> {
                    let a = c.get(k).and_then(Value::as_array).ok_or_else(err)?;
                    match a.as_slice() {
                        [x, y] => Ok([x.as_f64().ok_or_else(err)?, y.as_f64().ok_or_else(err)?]),
                        _ => Err(err()),
                    }
                };
                let length = c.get("length_m").and_then(Value::as_f64).ok_or_else(err)?;
                planpaint::calibration(point("from")?, point("to")?, length)?
            }
            _ => return Err(input("give either ratio (with source) or calibration")),
        };
        let dir = self.dir(name)?;
        let r = self
            .engine()?
            .set_scale(&dir, Actor::Agent, page, scale, expected)?;
        let mut v = json!(r);
        insert(&mut v, name);
        if let Some(o) = v.as_object_mut() {
            o.insert("page".into(), json!(page + 1));
        }
        Ok((v, None))
    }

    /// The painted page, at most `MAX_PREVIEW_PX` on its longer side, with
    /// its legend and quality report; nothing is written.
    pub(crate) fn get_painted_preview(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(arguments, &["project", "page", "layers"])?;
        let name = args.project()?;
        let page = args.page()?;
        let layers = args.layers()?.unwrap_or_default();
        let dir = self.dir(name)?;
        let engine = self.engine()?;
        let info = engine.inspect(&dir)?;
        let size = info
            .pages
            .get(page)
            .and_then(|p| p.size_pt)
            .ok_or_else(|| input(format!("page {} is not available", page + 1)))?;
        let longest = size[0].max(size[1]).max(1.0);
        let dpi = ((MAX_PREVIEW_PX * 72.0 / longest).floor() as u32).clamp(1, 150);
        let c = engine.compose_layers(&dir, page, Some(dpi), layers, DEFAULT_BUDGET_BYTES)?;
        let bytes = c.preview.png()?;
        Ok((
            json!({"contract": CONTRACT, "project": name, "page": page + 1,
                "revision": c.preview.revision, "dpi": c.preview.dpi,
                "width": c.preview.image.width(), "height": c.preview.image.height(),
                "layers": c.layers, "legend": c.legend, "quality": c.quality}),
            Some(bytes),
        ))
    }

    /// Writes `exports/<stem>.<format>`; never replaces an existing file.
    pub(crate) fn export(&mut self, arguments: &Value) -> ToolResult {
        let args = Args::new(
            arguments,
            &["project", "format", "stem", "page", "dpi", "layers", "ink"],
        )?;
        let name = args.project()?;
        let format = args.string("format")?.unwrap_or("png");
        let stem = args
            .string("stem")?
            .ok_or_else(|| input("stem (the file name without extension) is required"))?;
        if stem.is_empty()
            || stem.len() > MAX_STEM
            || stem.starts_with('.')
            || !stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(input(
                "stem must be letters, digits, '-', '_' or '.', not starting with '.'",
            ));
        }
        let dpi = args.uint("dpi", None, 1, MAX_EXPORT_DPI)?.map(|d| d as u32);
        let page_given = args.0.get("page").is_some_and(|v| !v.is_null());
        let page = args.page()?;
        let layers = args.layers()?;
        if layers.is_some_and(|l| l.annotations) {
            return Err(input(
                "exports never carry labels or text: the drawing stays as drawn, only painted",
            ));
        }
        let ext = match format {
            "png" | "tiff" | "pdf" => format,
            _ => return Err(input("format must be png, tiff or pdf")),
        };
        let neutral_ink = match args.0.get("ink").and_then(Value::as_str) {
            None => true,
            Some(_) if ext != "pdf" => {
                return Err(input(
                    "ink applies to pdf; png and tiff are always grey linework",
                ));
            }
            Some("neutral") => true,
            Some("original") => false,
            Some(_) => return Err(input("ink must be neutral or original")),
        };
        if args
            .0
            .get("ink")
            .is_some_and(|v| !v.is_null() && !v.is_string())
        {
            return Err(input("ink must be neutral or original"));
        }
        if ext == "pdf" && (page_given || layers.is_some()) {
            return Err(input(
                "pdf exports every painted page with its drawing; page and layers apply to png and tiff",
            ));
        }
        let dir = self.dir(name)?;
        let relative = format!("exports/{stem}.{ext}");
        // Reserve the name atomically, so two servers exporting the same
        // stem cannot replace each other's file (Codex 4A review); the
        // export then replaces only this empty reservation.
        let exports = dir.join("exports");
        let io_err = |e: std::io::Error| ToolError {
            kind: "io",
            message: format!("{relative}: {e}"),
        };
        if !exports.exists() {
            std::fs::create_dir(&exports).map_err(io_err)?;
        }
        if planpaint::is_link(&exports) {
            return Err(input("exports/ is a link"));
        }
        let target = exports.join(format!("{stem}.{ext}"));
        match std::fs::File::create_new(&target) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(ToolError {
                    kind: "conflict",
                    message: format!("{relative} exists; choose another stem"),
                });
            }
            Err(e) => return Err(io_err(e)),
        }
        let result = self.write_export(&dir, ext, stem, page, dpi, layers, neutral_ink, &relative);
        if result.is_err() && std::fs::metadata(&target).is_ok_and(|m| m.len() == 0) {
            let _ = std::fs::remove_file(&target);
        }
        let mut v = result?;
        insert(&mut v, name);
        Ok((v, None))
    }
}

impl Server {
    #[allow(clippy::too_many_arguments)]
    fn write_export(
        &mut self,
        dir: &std::path::Path,
        ext: &str,
        stem: &str,
        page: usize,
        dpi: Option<u32>,
        layers: Option<Layers>,
        neutral_ink: bool,
        relative: &str,
    ) -> Result<Value, ToolError> {
        let engine = self.engine()?;
        if ext == "pdf" {
            let r = engine.export_pdf_with(dir, dpi, stem, neutral_ink, DEFAULT_BUDGET_BYTES)?;
            let mut v = json!(r);
            if let Some(o) = v.as_object_mut() {
                // Project-relative paths only (ADR 0006).
                o.insert("path".into(), json!(relative));
            }
            return Ok(v);
        }
        // Print resolution unless asked otherwise (task Q1).
        let dpi = match dpi {
            Some(d) => d,
            None => engine.export_dpi(dir, page, DEFAULT_BUDGET_BYTES)?,
        };
        let c = engine.compose_layers(
            dir,
            page,
            Some(dpi),
            layers.unwrap_or_default(),
            DEFAULT_BUDGET_BYTES,
        )?;
        let f = if ext == "png" {
            ExportFormat::Png
        } else {
            ExportFormat::Tiff
        };
        c.preview.export_as(dir, stem, f)?;
        Ok(
            json!({"path": relative, "page": page + 1, "revision": c.preview.revision,
            "dpi": c.preview.dpi, "width": c.preview.image.width(),
            "height": c.preview.image.height(), "layers": c.layers,
            "legend": c.legend, "quality": c.quality}),
        )
    }
}

/// Adds the contract and project name to a report object.
fn insert(v: &mut Value, project: &str) {
    if let Some(o) = v.as_object_mut() {
        o.insert("contract".into(), json!(CONTRACT));
        o.insert("project".into(), json!(project));
    }
}

/// Tool schemas of this module.
pub(crate) fn tools(project: &Value) -> Vec<Value> {
    let expected = json!({"type": "integer", "minimum": 0, "description": "Refuse the write unless the project is at this revision (from get_history or the last write)."});
    let regions = json!({"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 1, "maxItems": MAX_REGIONS,
        "description": "Region ids from list_regions or get_detail_view, of any state. Protected regions are never painted."});
    let children = json!({"description": "Regions drawn inside the targets (furniture, fixtures, stair treads): \"include\" (default), \"exclude\" or an array of ids to include.",
        "anyOf": [{"enum": ["include", "exclude"]}, {"type": "array", "items": {"type": "integer", "minimum": 1}}]});
    let analysis = json!({"type": "integer", "minimum": 1, "description": "Analysis revision the ids belong to; default: the latest."});
    let layers = json!({"type": "array", "items": {"enum": ["drawing", "solid", "material", "annotations"]}});
    let page = json!({"type": "integer", "minimum": 1, "default": 1});
    let obj = |name: &str, description: &str, properties: Value, required: &[&str]| {
        let mut p: Map<String, Value> = properties.as_object().cloned().unwrap_or_default();
        p.insert("project".into(), project.clone());
        let mut req = vec!["project"];
        req.extend_from_slice(required);
        json!({"name": name, "description": description, "inputSchema": {"type": "object",
            "properties": p, "required": req, "additionalProperties": false}})
    };
    vec![
        obj(
            "paint_solid",
            "Paint regions with a colour (sRGB Multiply: lines stay visible). Recorded as the agent.",
            json!({"regions": regions, "color": {"type": "string", "pattern": "^#[0-9A-Fa-f]{6}$"},
                "opacity": {"type": "number", "minimum": 0, "maximum": 1, "default": 1},
                "children": children, "analysis_revision": analysis, "expected_revision": expected}),
            &["regions", "color"],
        ),
        obj(
            "paint_material",
            "Paint regions with a defined material's texture at real size (the page needs a scale). Overrides apply to the material's defaults.",
            json!({"regions": regions, "material": {"type": "string"},
                "opacity": {"type": "number", "minimum": 0, "maximum": 1},
                "rotation_degrees": {"type": "number"}, "scale_percent": {"type": "number"},
                "blend": {"enum": ["multiply", "normal"]},
                "tone": {"type": "string", "pattern": "^#[0-9A-Fa-f]{6}$", "description": "Target colour: the texture's mean colour is moved to it, its grain and veining kept."},
                "grain": {"type": "boolean", "description": "Turn the texture's width axis along the long side of the painted area (wood grain along a table); rotation_degrees is added on top."},
                "offset_m": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Shift of the pattern [dx, dy] in metres, to line tiles up with a wall or a doorway."},
                "children": children, "analysis_revision": analysis, "expected_revision": expected}),
            &["regions", "material"],
        ),
        obj(
            "paint_batch",
            "Several paints at once, all or nothing: every item is checked (regions, material, scale) and then all are recorded together as consecutive operations at one project revision; if any item is refused nothing is recorded and the error names it. undo with count = the number of paints reverses the whole batch.",
            json!({"paints": {"type": "array", "minItems": 1, "maxItems": MAX_BATCH,
                    "items": {"type": "object", "description": "A paint_solid or paint_material argument object without project and expected_revision, plus type.",
                        "properties": {"type": {"enum": ["solid", "material"]}}, "required": ["type", "regions"]}},
                "expected_revision": expected}),
            &["paints"],
        ),
        obj(
            "list_styles",
            "The built-in painting profiles (style-3 default, style-2): each surface with its use, texture asset, target tone, tile size and grain, and which region kinds map to which surface.",
            json!({}),
            &[],
        ),
        obj(
            "apply_style",
            "Paint the analysis in a style profile in one batch: rooms, stairs and walls by their kind (room -> floor-room, stair -> stair, wall -> column unless kinds says otherwise), other regions by the surfaces you assign in regions. A surface's texture is the project material named like its asset in lower case (marble019, wood068) or as mapped in materials; textures are shown in the surface's tone and tile size, wood along each area's long side. A texture not defined is painted in the flat target colour and listed under missing. Regions inside a painted region keep their own surface; unassigned regions are listed by kind. dry_run plans without painting. undo with count = the number of paints reverses it.",
            json!({"profile": {"type": "string", "default": "style-3"},
                "kinds": {"type": "object", "description": "Region kind -> surface id, or null to leave that kind unpainted.",
                    "additionalProperties": {"type": ["string", "null"]}},
                "regions": {"type": "object", "description": "Region id (as a string key) -> surface id, or null to leave it unpainted; wins over its kind.",
                    "additionalProperties": {"type": ["string", "null"]}},
                "materials": {"type": "object", "description": "Texture asset (for example Wood068) -> project material id.",
                    "additionalProperties": {"type": "string"}},
                "dry_run": {"type": "boolean", "default": false},
                "analysis_revision": analysis, "expected_revision": expected}),
            &[],
        ),
        obj(
            "check_delivery",
            "Before export: per region of the page's newest analysis, the rooms, stairs, walls (of at least 200 pt2) and furniture that are neither painted nor protected, and stairs painted in more than one fill; plus the fills each kind uses, to compare rooms of one kind. ok is true when nothing is reported.",
            json!({"page": page}),
            &[],
        ),
        obj(
            "protect",
            "Protect regions from every paint, earlier or later (stairs, wet areas, details the user wants untouched). Only the user can lift protection.",
            json!({"regions": regions, "children": children, "analysis_revision": analysis,
                "expected_revision": expected}),
            &["regions"],
        ),
        obj(
            "undo",
            "Undo the newest count active operations (default 1), if an agent recorded them (the user's operations are the user's to undo).",
            json!({"count": {"type": "integer", "minimum": 1, "maximum": MAX_STYLE_PAINTS, "default": 1},
                "expected_revision": expected}),
            &[],
        ),
        obj(
            "redo",
            "Redo the newest count undone operations (default 1), if an agent recorded them.",
            json!({"count": {"type": "integer", "minimum": 1, "maximum": MAX_STYLE_PAINTS, "default": 1},
                "expected_revision": expected}),
            &[],
        ),
        obj(
            "get_history",
            "Every operation, oldest first, with actor, type, targets, a summary and whether it is active; the project revision and what undo/redo would do.",
            json!({}),
            &[],
        ),
        obj(
            "list_materials",
            "The defined materials with tile size and default pattern settings.",
            json!({}),
            &[],
        ),
        obj(
            "get_scale",
            "The drawing scale of a page, if set.",
            json!({"page": page}),
            &[],
        ),
        obj(
            "set_scale",
            "Set a page's drawing scale: a ratio 1:N read from the page (source detected) or entered (manual), or a calibration between two page points of known real length.",
            json!({"page": page, "ratio": {"type": "number", "exclusiveMinimum": 0},
                "source": {"enum": ["detected", "manual"], "default": "manual"},
                "calibration": {"type": "object", "properties": {
                    "from": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                    "to": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                    "length_m": {"type": "number", "exclusiveMinimum": 0}},
                    "required": ["from", "to", "length_m"], "additionalProperties": false},
                "expected_revision": expected}),
            &[],
        ),
        obj(
            "list_shapes",
            "The manual shapes (rectangles and polygons) in the project, with id, page, name, kind, points, bbox, area and who created them.",
            json!({"page": page}),
            &[],
        ),
        obj(
            "paint_shape_solid",
            "Paint manual shapes with a colour.",
            json!({"shapes": {"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 1, "maxItems": MAX_SHAPES,
                    "description": "Shape ids from list_shapes or list_regions."},
                "color": {"type": "string", "pattern": "^#[0-9A-Fa-f]{6}$"},
                "opacity": {"type": "number", "minimum": 0, "maximum": 1, "default": 1},
                "expected_revision": expected}),
            &["shapes", "color"],
        ),
        obj(
            "paint_shape_material",
            "Paint manual shapes with a material texture.",
            json!({"shapes": {"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 1, "maxItems": MAX_SHAPES,
                    "description": "Shape ids from list_shapes or list_regions."},
                "material": {"type": "string"},
                "opacity": {"type": "number", "minimum": 0, "maximum": 1},
                "rotation_degrees": {"type": "number"}, "scale_percent": {"type": "number"},
                "blend": {"enum": ["multiply", "normal"]},
                "tone": {"type": "string", "pattern": "^#[0-9A-Fa-f]{6}$"},
                "grain": {"type": "boolean"},
                "offset_m": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2},
                "expected_revision": expected}),
            &["shapes", "material"],
        ),
        obj(
            "protect_shapes",
            "Protect manual shapes from paint. Only the user can lift protection.",
            json!({"shapes": {"type": "array", "items": {"type": "integer", "minimum": 1}, "minItems": 1, "maxItems": MAX_SHAPES},
                "expected_revision": expected}),
            &["shapes"],
        ),
        obj(
            "get_painted_preview",
            "The painted page as it will be exported (at most 1600 px) with the list of paints and the quality report: changed pixels outside paint, lightened lines and line contrast per paint must be checked before exporting. Add the annotations layer to see which paint is which; it is for checking only.",
            json!({"page": page, "layers": layers}),
            &[],
        ),
        obj(
            "export",
            "Write exports/<stem>.png|tiff (one page; layers drawing, solid, material) or exports/<stem>.pdf (the source PDF with every page's paint as an overlay, reopened and checked; give no page or layers). In the pdf the drawing's coloured CAD pens are turned grey (ink neutral, default); ink original keeps them when their colours carry meaning. Exports never carry text or labels. Never replaces an existing file.",
            json!({"format": {"enum": ["png", "tiff", "pdf"], "default": "png"},
                "stem": {"type": "string", "pattern": "^[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}$"},
                "page": page, "dpi": {"type": "integer", "minimum": 1, "maximum": MAX_EXPORT_DPI},
                "layers": layers,
                "ink": {"enum": ["neutral", "original"], "default": "neutral"}}),
            &["stem"],
        ),
    ]
}
