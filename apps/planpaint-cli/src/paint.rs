//! Painting commands (task 3.11): `scale`, `material`, `paint`, `undo`,
//! `redo`, `history` and `export`. All write as the user.

use crate::{Args, Failure, usage};
use planpaint::{
    Actor, BlendMode, ChildPolicy, DEFAULT_BUDGET_BYTES, Engine, ExportFormat, Layers,
    MaterialPaint, MaterialRequest, Opacity, PatternSettings, RatioSource, Rgb, SolidPaint,
    StyleRequest,
};
use serde_json::{Value, json};
use std::path::PathBuf;

type Outcome = Result<(Value, String), Failure>;

impl Args {
    fn optional<T: std::str::FromStr>(&mut self, key: &str) -> Result<Option<T>, Failure> {
        match self.take(key) {
            None => Ok(None),
            Some(v) => v
                .parse()
                .map(Some)
                .map_err(|_| usage(format!("--{key}: invalid value {v:?}"))),
        }
    }

    /// 0-based page from the 1-based --page (default 1).
    fn page(&mut self) -> Result<usize, Failure> {
        let page: usize = self.number("page", 1).map_err(usage)?;
        if page == 0 {
            return Err(usage("--page is 1-based".into()));
        }
        Ok(page - 1)
    }

    fn budget(&mut self) -> Result<u64, Failure> {
        let mib: u64 = self
            .number("budget-mib", DEFAULT_BUDGET_BYTES >> 20)
            .map_err(usage)?;
        Ok(mib.saturating_mul(1 << 20))
    }

    fn expected_revision(&mut self) -> Result<Option<u64>, Failure> {
        self.optional("expect-revision")
    }
}

/// Comma-separated numbers; `what` names the option in errors.
fn list<T: std::str::FromStr>(v: &str, what: &str, n: Option<usize>) -> Result<Vec<T>, Failure> {
    let parts = v
        .split(',')
        .map(|p| p.trim().parse::<T>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| usage(format!("--{what}: invalid value {v:?}")))?;
    match n {
        Some(n) if parts.len() != n => Err(usage(format!(
            "--{what} needs {n} comma-separated numbers, got {v:?}"
        ))),
        _ if parts.is_empty() => Err(usage(format!("--{what} is empty"))),
        _ => Ok(parts),
    }
}

fn opacity(v: Option<f64>) -> Result<Option<Opacity>, Failure> {
    v.map(|o| Opacity::new(o).ok_or_else(|| usage(format!("--opacity must be in [0, 1], got {o}"))))
        .transpose()
}

pub(crate) fn scale(mut args: Args, engine: impl FnOnce() -> Result<Engine, Failure>) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let page = args.page()?;
    let ratio: Option<f64> = args.optional("ratio")?;
    let source = args.take("source");
    let calibrate = args.take("calibrate");
    let length: Option<f64> = args.optional("length-m")?;
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    let scale = match (ratio, calibrate, length) {
        (None, None, None) => {
            let current = planpaint::page_scale(&dir, page)?;
            let text = match &current {
                Some(s) => format!("page {}: 1:{} ({})", page + 1, s.denominator, s.source),
                None => format!("page {}: no drawing scale", page + 1),
            };
            return Ok((json!({"page": page + 1, "scale": current}), text));
        }
        (Some(n), None, None) => {
            let source = match source.as_deref() {
                None => RatioSource::Manual,
                Some(s) => RatioSource::parse(s)
                    .ok_or_else(|| usage(format!("--source: invalid value {s:?}")))?,
            };
            planpaint::ratio(n, source)?
        }
        (None, Some(points), Some(length)) if source.is_none() => {
            let p: Vec<f64> = list(&points, "calibrate", Some(4))?;
            planpaint::calibration([p[0], p[1]], [p[2], p[3]], length)?
        }
        _ => {
            return Err(usage(
                "use --ratio N [--source S], or --calibrate X0,Y0,X1,Y1 --length-m L".into(),
            ));
        }
    };
    let r = engine()?.set_scale(&dir, Actor::User, page, scale, expected)?;
    let text = format!(
        "set page {} to 1:{} ({}) as {}",
        page + 1,
        r.denominator,
        r.source,
        r.op
    );
    Ok((json!(r), text))
}

pub(crate) fn material(mut args: Args) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let id = args.take("id");
    let texture = args.take("texture").map(PathBuf::from);
    let tile = args.take("tile-m");
    let category = args.take("category");
    let license = args.take("license");
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    let (Some(id), Some(texture), Some(tile)) = (id, texture, tile) else {
        let all = planpaint::materials(&dir)?;
        let mut text = format!("{} material(s)", all.len());
        for m in &all {
            text.push_str(&format!(
                "\n  {} ({}): {} x {} m, texture {} x {} px, license {}",
                m.id,
                m.category,
                m.tile_size_m[0],
                m.tile_size_m[1],
                m.texture_px[0],
                m.texture_px[1],
                m.license
            ));
        }
        return Ok((json!({"materials": all}), text));
    };
    let t: Vec<f64> = list(&tile, "tile-m", Some(2))?;
    let r = planpaint::define_material(
        &dir,
        Actor::User,
        &texture,
        MaterialRequest {
            id,
            category: category.unwrap_or_else(|| "floor".into()),
            tile_size_m: [t[0], t[1]],
            origin_url: None,
            license,
            defaults: PatternSettings::default(),
        },
        expected,
    )?;
    let text = format!("defined material {:?} as {}", r.id, r.op);
    Ok((json!(r), text))
}

pub(crate) fn paint(mut args: Args, engine: impl FnOnce() -> Result<Engine, Failure>) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let mut regions = Vec::new();
    while let Some(v) = args.take("region") {
        regions.extend(list::<u32>(&v, "region", None)?);
    }
    if regions.is_empty() {
        return Err(usage("name at least one --region".into()));
    }
    let children = children(args.take("children").as_deref())?;
    let analysis_revision: Option<u64> = args.optional("analysis")?;
    let color = args.take("color");
    let material = args.take("material");
    let opacity = opacity(args.optional("opacity")?)?;
    let rotation: Option<f64> = args.optional("rotation")?;
    let scale_percent: Option<f64> = args.optional("scale-percent")?;
    let blend = match args.take("blend") {
        None => None,
        Some(b) => Some(
            BlendMode::parse(&b).ok_or_else(|| usage(format!("--blend: invalid value {b:?}")))?,
        ),
    };
    let tone = match args.take("tone") {
        None => None,
        Some(t) => Some(
            Rgb::from_hex(&t).ok_or_else(|| usage(format!("--tone needs #RRGGBB, got {t:?}")))?,
        ),
    };
    let grain = args.take("grain").is_some();
    let offset = match args.take("offset") {
        None => None,
        Some(v) => {
            let parts: Vec<Option<f64>> = v.split(',').map(|p| p.trim().parse().ok()).collect();
            match parts[..] {
                [Some(x), Some(y)] if x.is_finite() && y.is_finite() => Some([x, y]),
                _ => return Err(usage(format!("--offset needs DX,DY in metres, got {v:?}"))),
            }
        }
    };
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    // Every usage error before PDFium starts (task G0.6): the checks below
    // repeat these, after the engine is running.
    match (&color, &material) {
        (Some(c), None) => {
            if Rgb::from_hex(c).is_none() {
                return Err(usage(format!("--color needs #RRGGBB, got {c:?}")));
            }
            if rotation.is_some()
                || scale_percent.is_some()
                || blend.is_some()
                || tone.is_some()
                || grain
                || offset.is_some()
            {
                return Err(usage(
                    "--rotation, --scale-percent, --blend, --tone, --grain and --offset need --material"
                        .into(),
                ));
            }
        }
        (None, Some(_)) => {}
        _ => return Err(usage("use either --color #RRGGBB or --material ID".into())),
    }
    let engine = engine()?;
    let r = match (color, material) {
        (Some(c), None) => {
            if rotation.is_some()
                || scale_percent.is_some()
                || blend.is_some()
                || tone.is_some()
                || grain
                || offset.is_some()
            {
                return Err(usage(
                    "--rotation, --scale-percent, --blend, --tone, --grain and --offset need --material"
                        .into(),
                ));
            }
            let color = Rgb::from_hex(&c)
                .ok_or_else(|| usage(format!("--color needs #RRGGBB, got {c:?}")))?;
            engine.paint_solid(
                &dir,
                Actor::User,
                SolidPaint {
                    analysis_revision,
                    regions,
                    children,
                    color,
                    opacity: opacity.unwrap_or(Opacity::FULL),
                },
                expected,
            )?
        }
        (None, Some(m)) => {
            let overrides = opacity.is_some()
                || rotation.is_some()
                || scale_percent.is_some()
                || blend.is_some()
                || tone.is_some()
                || grain
                || offset.is_some();
            // Overrides apply to the material's defaults, read at the
            // revision the paint must still find.
            let (settings, expected) = if overrides {
                let expected = match expected {
                    Some(e) => e,
                    None => planpaint::history(&dir)?.revision,
                };
                let defaults = planpaint::material_defaults(&dir, &m)?;
                let settings = PatternSettings {
                    opacity: opacity.unwrap_or(defaults.opacity),
                    rotation_degrees: rotation.unwrap_or(defaults.rotation_degrees),
                    scale_percent: scale_percent.unwrap_or(defaults.scale_percent),
                    blend: blend.unwrap_or(defaults.blend),
                    tone: tone.or(defaults.tone),
                    grain: grain || defaults.grain,
                    offset_m: offset.unwrap_or(defaults.offset_m),
                    ..defaults
                };
                (Some(settings), Some(expected))
            } else {
                (None, expected)
            };
            engine.paint_material(
                &dir,
                Actor::User,
                MaterialPaint {
                    analysis_revision,
                    regions,
                    children,
                    material: m,
                    settings,
                },
                expected,
            )?
        }
        _ => return Err(usage("use either --color #RRGGBB or --material ID".into())),
    };
    let text = format!(
        "painted {} px ({:.1} pt2) as {}, project revision {}",
        r.pixels, r.area_pt2, r.op, r.project_revision
    );
    Ok((json!(r), text))
}

pub(crate) fn protect(mut args: Args, on: bool) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let mut regions = Vec::new();
    while let Some(v) = args.take("region") {
        regions.extend(list::<u32>(&v, "region", None)?);
    }
    if regions.is_empty() {
        return Err(usage("name at least one --region".into()));
    }
    let children = children(args.take("children").as_deref())?;
    let analysis_revision: Option<u64> = args.optional("analysis")?;
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    let r = planpaint::protect(
        &dir,
        Actor::User,
        planpaint::Protection {
            analysis_revision,
            regions,
            children,
            on,
        },
        expected,
    )?;
    let text = format!(
        "{} {} px ({:.1} pt2) as {}, project revision {}",
        if on {
            "protected"
        } else {
            "lifted protection of"
        },
        r.pixels,
        r.area_pt2,
        r.op,
        r.project_revision
    );
    Ok((json!(r), text))
}

fn children(v: Option<&str>) -> Result<ChildPolicy, Failure> {
    Ok(match v {
        None | Some("include") => ChildPolicy::Include,
        Some("exclude") => ChildPolicy::Exclude,
        Some(ids) => {
            let mut ids: Vec<u32> = list(ids, "children", None)?;
            ids.sort_unstable();
            ids.dedup();
            ChildPolicy::Select(ids)
        }
    })
}

pub(crate) fn undo_redo(mut args: Args, redo: bool) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    let (head, revision) = if redo {
        let (head, rev) = planpaint::redo(&dir, expected)?;
        (Some(head), rev)
    } else {
        planpaint::undo(&dir, expected)?
    };
    let text = format!(
        "{}: head {}, project revision {revision}",
        if redo { "redone" } else { "undone" },
        head.as_deref().unwrap_or("(empty)")
    );
    Ok((json!({"head": head, "revision": revision}), text))
}

pub(crate) fn history(args: Args) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    args.finish(1).map_err(usage)?;
    let h = planpaint::history(&dir)?;
    let mut text = format!(
        "project revision {}, head {}{}",
        h.revision,
        h.head.as_deref().unwrap_or("(empty)"),
        h.redo
            .as_deref()
            .map(|r| format!(", redo {r}"))
            .unwrap_or_default()
    );
    for e in &h.operations {
        let regions = if e.regions.is_empty() {
            String::new()
        } else {
            format!(
                " regions {:?} of analysis {}",
                e.regions,
                e.analysis_revision.unwrap_or(0)
            )
        };
        text.push_str(&format!(
            "\n  {} {} {:<15} {:<5} {}{regions}",
            if e.active { "*" } else { " " },
            e.op,
            e.kind,
            e.actor,
            e.summary
        ));
    }
    Ok((json!(h), text))
}

fn layers(v: &str) -> Result<Layers, Failure> {
    let mut l = Layers {
        drawing: false,
        solid: false,
        material: false,
        annotations: false,
    };
    for name in v.split(',').map(str::trim) {
        match name {
            "drawing" => l.drawing = true,
            "solid" => l.solid = true,
            "material" => l.material = true,
            "annotations" => l.annotations = true,
            _ => {
                return Err(usage(format!(
                    "--layers: unknown layer {name:?} (drawing, solid, material, annotations)"
                )));
            }
        }
    }
    Ok(l)
}

pub(crate) fn export(mut args: Args, engine: impl FnOnce() -> Result<Engine, Failure>) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    // Whether --page was given at all: `--format pdf --page 1` must not
    // quietly export every page (Codex 3D review).
    let page_given = args.options.iter().any(|(k, _)| k == "page");
    let page = args.page()?;
    let dpi: Option<u32> = args.optional("dpi")?;
    let budget = args.budget()?;
    let format = args.take("format").unwrap_or_else(|| "png".into());
    let layers = match args.take("layers") {
        None => None,
        Some(v) => Some(layers(&v)?),
    };
    let stem = args.take("out");
    args.finish(1).map_err(usage)?;
    if format == "pdf" && (layers.is_some() || page_given) {
        return Err(usage(
            "pdf exports every painted page with its drawing; --page and --layers apply to png and tiff"
                .into(),
        ));
    }
    if !matches!(format.as_str(), "png" | "tiff" | "pdf") {
        return Err(usage(format!(
            "--format must be png, tiff or pdf, got {format:?}"
        )));
    }
    let engine = engine()?;
    let image = match format.as_str() {
        "png" => ExportFormat::Png,
        "tiff" => ExportFormat::Tiff,
        "pdf" => {
            let stem = stem.unwrap_or_else(|| "painted".into());
            let r = engine.export_pdf(&dir, dpi, &stem, budget)?;
            let mut text = format!(
                "wrote {} ({} bytes{})",
                r.path,
                r.output_bytes,
                if r.signed_source {
                    "; the source was signed, its signature no longer covers the file"
                } else {
                    ""
                }
            );
            for p in &r.pages {
                text.push_str(&format!(
                    "\n  page {} at {} dpi: {} fill(s), {} image(s), core failures {}/{}, outside changed {}, edge failures {}/{}, missing paints {}{}",
                    p.page,
                    p.dpi,
                    p.fills,
                    p.images,
                    p.area_core_failures,
                    p.area_core,
                    p.outside_core_changed,
                    p.edge_failures,
                    p.edge,
                    p.paints_missing,
                    if p.aligned { "" } else { "  NOT ALIGNED" }
                ));
            }
            if !r.aligned {
                text.push_str(
                    "\nwarning: the reopened PDF does not match the reference composition",
                );
            }
            return Ok((json!(r), text));
        }
        other => {
            return Err(usage(format!(
                "--format: invalid value {other:?} (png, tiff, pdf)"
            )));
        }
    };
    // Print resolution unless asked otherwise (task Q1).
    let dpi = match dpi {
        Some(d) => d,
        None => engine.export_dpi(&dir, page, budget)?,
    };
    let c = engine.compose_layers(&dir, page, Some(dpi), layers.unwrap_or_default(), budget)?;
    let stem = stem.unwrap_or_else(|| {
        format!(
            "painted-{:04}-{}dpi-r{}",
            page + 1,
            c.preview.dpi,
            c.preview.revision
        )
    });
    let path = c.preview.export_as(&dir, &stem, image)?;
    let quality = &c.quality;
    let mut text = format!(
        "wrote {} ({} x {} px, revision {})",
        path.display(),
        c.preview.image.width(),
        c.preview.image.height(),
        c.preview.revision
    );
    for e in &c.legend {
        text.push_str(&format!(
            "\n  {:>3}. {} {:<8} {} {} px",
            e.number,
            e.op,
            format!("{:?}", e.layer).to_lowercase(),
            e.color.as_deref().or(e.material.as_deref()).unwrap_or(""),
            e.visible_pixels
        ));
    }
    text.push_str(&format!(
        "\nquality: {} ({} px changed outside paint, {} dark px lightened)",
        if quality.safe { "safe" } else { "NOT SAFE" },
        quality.changed_outside_paint,
        quality.dark_lightened
    ));
    for w in &quality.warnings {
        text.push_str(&format!("\n  warning: {w}"));
    }
    Ok((
        json!({
            "path": path,
            "page": page + 1,
            "dpi": c.preview.dpi,
            "revision": c.preview.revision,
            "layers": c.layers,
            "legend": c.legend,
            "quality": quality,
        }),
        text,
    ))
}

pub(crate) fn styles(args: Args) -> Outcome {
    args.finish(0).map_err(usage)?;
    let mut text = String::new();
    for p in planpaint::PROFILES {
        text.push_str(&format!("{} v{}: {}\n", p.id, p.version, p.description));
        for s in p.surfaces {
            let [r, g, b] = s.tone;
            text.push_str(&format!(
                "  {:<14} {:<13} {r:>3},{g:>3},{b:>3}{}{}  {}\n",
                s.id,
                s.texture.unwrap_or("flat"),
                s.tile_m.map_or(String::new(), |t| format!("  {t} m")),
                if s.grain { "  grain" } else { "" },
                s.use_for
            ));
        }
        let kinds: Vec<String> = p
            .kinds
            .iter()
            .map(|(k, s)| format!("{}={s}", k.name()))
            .collect();
        text.push_str(&format!("  kinds: {}\n", kinds.join(", ")));
    }
    Ok((
        json!({"profiles": planpaint::PROFILES}),
        text.trim_end().into(),
    ))
}

/// `KEY=VALUE`, with `none` as no value.
fn pair(v: &str, what: &str) -> Result<(String, Option<String>), Failure> {
    let (k, val) = v
        .split_once('=')
        .filter(|(k, val)| !k.is_empty() && !val.is_empty())
        .ok_or_else(|| usage(format!("--{what} needs KEY=VALUE, got {v:?}")))?;
    Ok((k.into(), (val != "none").then(|| val.to_string())))
}

pub(crate) fn style(mut args: Args, engine: impl FnOnce() -> Result<Engine, Failure>) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let mut request = StyleRequest {
        profile: args.take("profile"),
        analysis_revision: args.optional("analysis")?,
        dry_run: args.take("dry-run").is_some(),
        ..Default::default()
    };
    while let Some(v) = args.take("kind") {
        let (k, s) = pair(&v, "kind")?;
        request.kinds.insert(k, s);
    }
    while let Some(v) = args.take("region") {
        let (k, s) = pair(&v, "region")?;
        let id = k
            .parse::<u32>()
            .map_err(|_| usage(format!("--region: {k:?} is not a region id")))?;
        request.regions.insert(id, s);
    }
    while let Some(v) = args.take("material") {
        let (k, s) = pair(&v, "material")?;
        let s = s.ok_or_else(|| usage("--material needs ASSET=ID".into()))?;
        request.materials.insert(k, s);
    }
    let expected = args.expected_revision()?;
    args.finish(1).map_err(usage)?;
    let r = engine()?.apply_style(&dir, Actor::User, request, expected)?;
    let mut text = format!(
        "{} {} v{} on analysis {}: {} paint(s), project revision {}",
        if r.dry_run { "planned" } else { "painted" },
        r.profile,
        r.version,
        r.analysis_revision,
        r.paints.len(),
        r.project_revision
    );
    for p in &r.paints {
        text.push_str(&format!(
            "\n  {:<14} {} {:?} {}",
            p.surface,
            p.material.as_deref().unwrap_or("flat"),
            p.regions,
            p.op.as_deref().unwrap_or("")
        ));
    }
    for m in &r.missing {
        text.push_str(&format!(
            "\n  missing: {} ({}, material id {}) painted flat",
            m.texture, m.surface, m.material
        ));
    }
    for (kind, ids) in &r.unassigned {
        text.push_str(&format!("\n  unassigned {kind}: {ids:?}"));
    }
    Ok((json!(r), text))
}

pub(crate) fn check(mut args: Args, engine: impl FnOnce() -> Result<Engine, Failure>) -> Outcome {
    let dir = args.dir(0, "project-dir").map_err(usage)?;
    let page = args.page()?;
    let budget = args.budget()?;
    args.finish(1).map_err(usage)?;
    let r = engine()?.delivery_check(&dir, page, budget)?;
    let mut text = format!(
        "page {} analysis {}: {} of {} regions painted, {} protected; {}",
        r.page,
        r.analysis_revision,
        r.painted_regions,
        r.regions,
        r.protected_regions,
        if r.ok { "ok" } else { "NOT ok" }
    );
    for w in &r.warnings {
        text.push_str(&format!(
            "
  {w}"
        ));
    }
    for k in &r.kinds {
        for f in &k.fills {
            text.push_str(&format!(
                "
  {:<9} {:<22} {:?}",
                k.kind, f.fill, f.regions
            ));
        }
    }
    Ok((json!(r), text))
}
