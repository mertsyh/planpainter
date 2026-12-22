//! Immutable analysis revisions (task 2.4, ADR 0003; hardened after the
//! Codex 2B review).
//!
//! ```text
//! analyses/<revision>.json   record (never rewritten)
//! analyses/counter           highest revision ever allocated (decimal)
//! assets/<sha256>.png        label map: RGBA 8-bit, each pixel one u32 label (LE)
//! assets/<sha256>.json       region list (planpaint-regions v1)
//! ```
//!
//! The record stores the analysis identity as its canonical bytes. Page,
//! source, canvas size, algorithm, parameters and barrier geometry are all
//! read back from those bytes, so no separately stored field can disagree
//! with the hashed identity. Barrier provenance is stored beside them and
//! must describe exactly the same geometry.
//!
//! Assets are named by the SHA-256 of their bytes and verified on load. A
//! record is published with a no-clobber hard link, and revision numbers come
//! from a durable counter, so a number is never reused, even after a record is
//! deleted. Every file is size-checked before it is read and every large
//! buffer is reserved fallibly. `project.json` is not touched.

use crate::{Error, Result, digest, io, read_bounded, write_atomic};
use planpaint_domain::space::Point;
use planpaint_domain::{
    AnalysisFacts, AnalysisIdentity, Barrier, BarrierSource, Region, Regions, Sha256,
    barrier_geometry,
};
use planpaint_raster::{Exterior, LabelMap};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const RECORD_FORMAT: &str = "planpaint-analysis";
const REGIONS_FORMAT: &str = "planpaint-regions";
/// Record schema. v1 (first 2.4 commit) stored identity fields separately
/// and was only ever written by tests; it is rejected.
const RECORD_VERSION: u64 = 2;
const REGIONS_VERSION: u64 = 1;

/// Largest canvas an analysis may have: 200 M pixels (A0 at 300 dpi is
/// about 140 M). Bounds the label map to 800 MB in memory.
pub const MAX_ANALYSIS_PIXELS: u64 = 200_000_000;
const MAX_RECORD_BYTES: u64 = 16 << 20;
const MAX_REGIONS_BYTES: u64 = 256 << 20;
const MAX_COUNTER_BYTES: u64 = 32;

/// A stored analysis, fully verified against its assets.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredAnalysis {
    pub revision: u64,
    pub page: usize,
    /// SHA-256 of [`AnalysisIdentity::canonical_bytes`].
    pub identity: Sha256,
    /// Render resolution, from the identity.
    pub dpi: f64,
    pub algorithm: String,
    pub parameters: String,
    /// Barriers with provenance, as saved.
    pub barriers: Vec<Barrier>,
    pub labels: LabelMap,
    pub regions: Regions,
}

/// Record fields only, without loading assets.
#[derive(Clone, Debug, PartialEq)]
pub struct AnalysisSummary {
    pub revision: u64,
    pub page: usize,
    pub identity: Sha256,
    pub source: Sha256,
    /// Render resolution, from the identity.
    pub dpi: f64,
    pub algorithm: String,
    pub parameters: String,
    pub barriers: Vec<Barrier>,
    pub width: u32,
    pub height: u32,
    pub region_count: usize,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct RecordDto {
    format: String,
    schema_version: u64,
    revision: u64,
    /// Lowercase hex of the analysis identity canonical bytes.
    identity: String,
    /// SHA-256 of those bytes; must match on load (catches corruption).
    identity_sha256: String,
    barriers: Vec<BarrierDto>,
    region_count: u64,
    label_map_sha256: String,
    regions_sha256: String,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct BarrierDto {
    from: [f64; 2],
    to: [f64; 2],
    source: SourceDto,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum SourceDto {
    User,
    Agent,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct RegionsDto {
    format: String,
    schema_version: u64,
    width: u32,
    height: u32,
    regions: Vec<RegionDto>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct RegionDto {
    id: u32,
    area: u64,
    bbox: [u32; 4],
    touches_border: bool,
    kept: bool,
    parent: Option<u32>,
    /// Task 4.12; written only when true, so records without ink regions
    /// keep their bytes and older records read as free space.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ink: bool,
    /// Task Q2; written only when true, like `ink`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stair: bool,
}

fn invalid(m: impl Into<String>) -> Error {
    Error::InvalidAnalysis(m.into())
}

fn analyses_dir(dir: &Path) -> PathBuf {
    dir.join("analyses")
}

fn record_path(dir: &Path, revision: u64) -> PathBuf {
    analyses_dir(dir).join(format!("{revision}.json"))
}

fn counter_path(dir: &Path) -> PathBuf {
    analyses_dir(dir).join("counter")
}

fn asset_path(dir: &Path, sha: &Sha256, ext: &str) -> PathBuf {
    dir.join("assets").join(format!("{}.{ext}", sha.to_hex()))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let (pairs, _) = s.as_bytes().as_chunks::<2>();
    pairs
        .iter()
        .map(|p| Some(digit(p[0])? << 4 | digit(p[1])?))
        .collect()
}

fn check_size(width: u32, height: u32) -> Result<u64> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return Err(invalid(format!("canvas {width} x {height} is empty")));
    }
    if pixels > MAX_ANALYSIS_PIXELS {
        return Err(invalid(format!(
            "canvas {width} x {height} exceeds {MAX_ANALYSIS_PIXELS} pixels"
        )));
    }
    Ok(pixels)
}

/// Checks that every label refers to a kept region and that each kept
/// region's pixel count and bounding box match its record exactly.
fn check_consistency(labels: &LabelMap, regions: &Regions) -> Result<()> {
    if (labels.width(), labels.height()) != (regions.width(), regions.height()) {
        return Err(invalid("label map and region list sizes differ"));
    }
    let n = regions.len();
    let mut area = vec![0u64; n];
    let mut bbox = vec![[u32::MAX, u32::MAX, 0u32, 0u32]; n];
    let w = labels.width() as usize;
    for (i, &l) in labels.data().iter().enumerate() {
        if l == 0 {
            continue;
        }
        let k = l as usize;
        if k > n {
            return Err(invalid(format!("label {l} has no region")));
        }
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        area[k - 1] += 1;
        let b = &mut bbox[k - 1];
        b[0] = b[0].min(x);
        b[1] = b[1].min(y);
        b[2] = b[2].max(x + 1);
        b[3] = b[3].max(y + 1);
    }
    // Parents must really enclose their children (Codex 2C review): the
    // child's first pixel must be enclosed by the parent's outer boundary,
    // using the same flood as containment. A connected child disjoint from
    // its parent is then wholly inside it.
    let mut first = vec![None; n];
    for (i, &l) in labels.data().iter().enumerate() {
        if l != 0 && first[l as usize - 1].is_none() {
            first[l as usize - 1] = Some(((i % w) as u32, (i / w) as u32));
        }
    }
    let mut children: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    for r in regions.as_slice() {
        if let Some(p) = r.parent {
            children.entry(p).or_default().push(r.id);
        }
    }
    for (parent, kids) in children {
        let bbox = regions.get(parent).expect("validated parent").bbox;
        let exterior = Exterior::of(labels, parent, bbox);
        for kid in kids {
            let enclosed = first[kid as usize - 1].is_some_and(|(x, y)| exterior.encloses(x, y));
            if !enclosed {
                return Err(invalid(format!(
                    "region {kid} is not enclosed by its parent {parent}"
                )));
            }
        }
    }
    for r in regions.as_slice() {
        let i = r.id as usize - 1;
        if r.kept {
            if area[i] != r.area || bbox[i] != r.bbox {
                return Err(invalid(format!(
                    "region {} does not match the label map",
                    r.id
                )));
            }
        } else if area[i] != 0 {
            return Err(invalid(format!("dropped region {} has pixels", r.id)));
        }
    }
    Ok(())
}

fn encode_labels(labels: &LabelMap) -> Result<Vec<u8>> {
    let bad = |e: png::EncodingError| invalid(e.to_string());
    let mut bytes = Vec::with_capacity(labels.data().len() * 4);
    for &l in labels.data() {
        bytes.extend_from_slice(&l.to_le_bytes());
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, labels.width(), labels.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(bad)?;
    writer.write_image_data(&bytes).map_err(bad)?;
    writer.finish().map_err(bad)?;
    Ok(out)
}

/// Upper bound on a label PNG's file size: raw pixels, one filter byte per
/// row, and generous room for deflate and chunk overhead.
fn max_png_bytes(width: u32, height: u32) -> u64 {
    let raw = u64::from(width) * u64::from(height) * 4 + u64::from(height);
    (raw + raw / 64 + (1 << 20)).min(MAX_PNG_BYTES)
}

/// Absolute ceiling for a label PNG, independent of any recorded size:
/// the largest canvas, one filter byte per row of a 1-pixel-wide canvas,
/// and overhead.
const MAX_PNG_BYTES: u64 = MAX_ANALYSIS_PIXELS * 5 + (MAX_ANALYSIS_PIXELS * 5) / 64 + (1 << 20);

/// Decodes only an RGBA8 PNG of exactly `width × height`; the decoder may
/// allocate no more than that image needs, so a hostile file cannot dictate
/// a large allocation.
fn decode_labels(png_bytes: &[u8], width: u32, height: u32) -> Result<LabelMap> {
    let bad = |e: png::DecodingError| invalid(format!("label map: {e}"));
    let pixels = check_size(width, height)?;
    let need = usize::try_from(pixels * 4).map_err(|_| invalid("label map too large"))?;
    let limits = png::Limits {
        bytes: need.saturating_add(1 << 20),
    };
    let decoder = png::Decoder::new_with_limits(std::io::Cursor::new(png_bytes), limits);
    let mut reader = decoder.read_info().map_err(bad)?;
    let info = reader.info();
    if (info.width, info.height) != (width, height)
        || info.color_type != png::ColorType::Rgba
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(invalid("label map is not RGBA8 of the recorded size"));
    }
    // Row by row into the label buffer (task G0.4, Codex 4A #7): the peak is
    // the labels plus one row, not a second full RGBA copy.
    let oom = |_| invalid("label map: out of memory");
    let mut data: Vec<u32> = Vec::new();
    data.try_reserve_exact(pixels as usize).map_err(oom)?;
    if reader.info().interlaced {
        // Not written by PlanPaint, but valid PNG: interlaced passes give
        // partial rows, so decode the whole frame (8 bytes a pixel at peak).
        let mut buf = Vec::new();
        buf.try_reserve_exact(need).map_err(oom)?;
        buf.resize(need, 0);
        let frame = reader.next_frame(&mut buf).map_err(bad)?;
        if frame.buffer_size() != need {
            return Err(invalid("label map has an unexpected row layout"));
        }
        data.extend(
            buf.as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c)),
        );
        return LabelMap::new(width, height, data).map_err(|e| invalid(format!("label map: {e}")));
    }
    while let Some(row) = reader.next_row().map_err(bad)? {
        let row = row.data();
        if row.len() != width as usize * 4 {
            return Err(invalid("label map has an unexpected row layout"));
        }
        data.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c)),
        );
    }
    if data.len() as u64 != pixels {
        return Err(invalid("label map has an unexpected row layout"));
    }
    LabelMap::new(width, height, data).map_err(|e| invalid(format!("label map: {e}")))
}

fn encode_regions(regions: &Regions) -> Result<Vec<u8>> {
    let dto = RegionsDto {
        format: REGIONS_FORMAT.into(),
        schema_version: REGIONS_VERSION,
        width: regions.width(),
        height: regions.height(),
        regions: regions
            .as_slice()
            .iter()
            .map(|r| RegionDto {
                id: r.id,
                area: r.area,
                bbox: r.bbox,
                touches_border: r.touches_border,
                kept: r.kept,
                parent: r.parent,
                ink: r.ink,
                stair: r.stair,
            })
            .collect(),
    };
    let mut out = serde_json::to_vec(&dto).map_err(|e| invalid(e.to_string()))?;
    out.push(b'\n');
    Ok(out)
}

fn decode_regions(bytes: &[u8]) -> Result<Regions> {
    let dto: RegionsDto =
        serde_json::from_slice(bytes).map_err(|e| invalid(format!("regions: {e}")))?;
    if dto.format != REGIONS_FORMAT || dto.schema_version != REGIONS_VERSION {
        return Err(invalid("regions: unsupported format or version"));
    }
    let list = dto
        .regions
        .into_iter()
        .map(|r| Region {
            id: r.id,
            area: r.area,
            bbox: r.bbox,
            touches_border: r.touches_border,
            kept: r.kept,
            parent: r.parent,
            ink: r.ink,
            stair: r.stair,
        })
        .collect();
    Regions::new(dto.width, dto.height, list).map_err(|e| invalid(format!("regions: {e}")))
}

/// Writes an asset under its content address. An existing file with that
/// name is reused only if its bytes hash to the same digest.
fn put_asset(dir: &Path, bytes: &[u8], ext: &str) -> Result<Sha256> {
    let sha = digest(bytes);
    let path = asset_path(dir, &sha, ext);
    match read_bounded(&path, bytes.len() as u64) {
        Ok(existing) if digest(&existing) == sha => return Ok(sha),
        Ok(_) | Err(Error::InvalidAnalysis(_)) => {}
        Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    write_atomic(&path, bytes)?;
    Ok(sha)
}

fn get_asset(dir: &Path, sha: &Sha256, ext: &str, max: u64) -> Result<Vec<u8>> {
    let path = asset_path(dir, sha, ext);
    let bytes = read_bounded(&path, max)?;
    if digest(&bytes) != *sha {
        return Err(invalid(format!("asset {} is corrupt", path.display())));
    }
    Ok(bytes)
}

fn parse_sha(hex: &str, what: &str) -> Result<Sha256> {
    Sha256::from_hex(hex).ok_or_else(|| invalid(format!("{what} is not 64 hex digits")))
}

fn barrier_dto(b: &Barrier) -> BarrierDto {
    BarrierDto {
        from: [b.from().x, b.from().y],
        to: [b.to().x, b.to().y],
        source: match b.source() {
            BarrierSource::User => SourceDto::User,
            BarrierSource::Agent => SourceDto::Agent,
        },
    }
}

/// A record parsed and cross-checked against its identity bytes.
struct Record {
    dto: RecordDto,
    facts: AnalysisFacts,
    identity: Sha256,
    barriers: Vec<Barrier>,
}

fn read_record(dir: &Path, revision: u64) -> Result<Record> {
    let path = record_path(dir, revision);
    let bytes = read_bounded(&path, MAX_RECORD_BYTES)?;
    let at = |m: &str| invalid(format!("{}: {m}", path.display()));
    let dto: RecordDto = serde_json::from_slice(&bytes).map_err(|e| at(&e.to_string()))?;
    if dto.format != RECORD_FORMAT {
        return Err(at("wrong format"));
    }
    if dto.schema_version > RECORD_VERSION {
        return Err(Error::UnsupportedVersion(dto.schema_version));
    }
    if dto.schema_version != RECORD_VERSION || dto.revision != revision {
        return Err(at("version or revision mismatch"));
    }
    let identity_bytes = unhex(&dto.identity).ok_or_else(|| at("identity is not hex"))?;
    if parse_sha(&dto.identity_sha256, "identity_sha256")? != digest(&identity_bytes) {
        return Err(at("identity does not match its digest"));
    }
    let facts = AnalysisFacts::parse(&identity_bytes).ok_or_else(|| at("identity is malformed"))?;
    check_size(facts.render.width, facts.render.height)?;
    usize::try_from(facts.render.page).map_err(|_| at("page out of range"))?;
    let barriers = dto
        .barriers
        .iter()
        .map(|b| {
            let source = match b.source {
                SourceDto::User => BarrierSource::User,
                SourceDto::Agent => BarrierSource::Agent,
            };
            Barrier::new(
                Point::new(b.from[0], b.from[1]),
                Point::new(b.to[0], b.to[1]),
                source,
            )
            .map_err(|e| at(&e.to_string()))
        })
        .collect::<Result<Vec<_>>>()?;
    if barrier_geometry(&barriers) != facts.barrier_geometry {
        return Err(at("barriers do not match the identity"));
    }
    Ok(Record {
        identity: digest(&identity_bytes),
        dto,
        facts,
        barriers,
    })
}

/// Revision numbers present in `analyses/`, ascending. Other files are ignored.
fn revisions(dir: &Path) -> Result<Vec<u64>> {
    let adir = analyses_dir(dir);
    let entries = match fs::read_dir(&adir) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(&adir)(e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io(&adir))?;
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        // Canonical decimal only: no sign, no leading zeros.
        if let Ok(n) = stem.parse::<u64>()
            && n > 0
            && n.to_string() == stem
        {
            out.push(n);
        }
    }
    out.sort_unstable();
    Ok(out)
}

fn read_counter(dir: &Path) -> Result<u64> {
    let path = counter_path(dir);
    match read_bounded(&path, MAX_COUNTER_BYTES) {
        Ok(bytes) => std::str::from_utf8(&bytes)
            .ok()
            .map(str::trim_end)
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| invalid("analyses/counter is malformed")),
        Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e),
    }
}

fn summary(r: Record) -> AnalysisSummary {
    AnalysisSummary {
        revision: r.dto.revision,
        page: r.facts.render.page as usize, // checked in read_record
        identity: r.identity,
        source: r.facts.render.source,
        dpi: r.facts.render.dpi,
        algorithm: r.facts.algorithm,
        parameters: r.facts.parameters,
        barriers: r.barriers,
        width: r.facts.render.width,
        height: r.facts.render.height,
        region_count: r.dto.region_count as usize,
    }
}

/// All analyses of the project, oldest first (records only; assets unread).
pub fn list_analyses(dir: &Path) -> Result<Vec<AnalysisSummary>> {
    revisions(dir)?
        .into_iter()
        .map(|n| Ok(summary(read_record(dir, n)?)))
        .collect()
}

/// Stores an analysis and returns its revision. The page comes from the
/// identity, whose source must be this project's PDF. If an analysis with the
/// same identity exists, it is loaded and fully verified, and must hold the
/// same label map and regions; then its revision is returned and nothing is
/// written. The label map must be consistent with the regions.
pub fn save_analysis(
    dir: &Path,
    identity: &AnalysisIdentity,
    labels: &LabelMap,
    regions: &Regions,
) -> Result<u64> {
    let project = crate::open(dir)?;
    if identity.render().source() != project.source.sha256 {
        return Err(invalid("the analysis identity is for another source PDF"));
    }
    let canvas = identity.render().canvas();
    if (canvas.width, canvas.height) != (labels.width(), labels.height()) {
        return Err(invalid("label map size differs from the render canvas"));
    }
    check_size(canvas.width, canvas.height)?;
    check_consistency(labels, regions)?;
    let identity_bytes = identity.canonical_bytes();
    let identity_sha = digest(&identity_bytes);

    for s in list_analyses(dir)? {
        if s.identity == identity_sha {
            let existing = load_analysis(dir, s.revision)?;
            if existing.labels != *labels || existing.regions != *regions {
                return Err(invalid(format!(
                    "revision {} has the same identity but different results",
                    s.revision
                )));
            }
            return Ok(s.revision);
        }
    }

    // Enforce the load limits before publishing, so a saved revision can
    // always be loaded (Codex 2C review).
    let label_png = encode_labels(labels)?;
    let regions_json = encode_regions(regions)?;
    if label_png.len() as u64 > max_png_bytes(canvas.width, canvas.height) {
        return Err(invalid("label map PNG exceeds the load limit"));
    }
    if regions_json.len() as u64 > MAX_REGIONS_BYTES {
        return Err(invalid("region list exceeds the load limit"));
    }
    let label_sha = put_asset(dir, &label_png, "png")?;
    let regions_sha = put_asset(dir, &regions_json, "json")?;

    let adir = analyses_dir(dir);
    fs::create_dir_all(&adir).map_err(io(&adir))?;
    let highest = revisions(dir)?.last().copied().unwrap_or(0);
    let overflow = || invalid("revision counter overflow");
    let mut revision = read_counter(dir)?
        .max(highest)
        .checked_add(1)
        .ok_or_else(overflow)?;
    loop {
        // Reserve the number durably before publishing, so it is never
        // handed out again even if this record is later deleted.
        write_atomic(&counter_path(dir), format!("{revision}\n").as_bytes())?;
        let record = RecordDto {
            format: RECORD_FORMAT.into(),
            schema_version: RECORD_VERSION,
            revision,
            identity: hex(&identity_bytes),
            identity_sha256: identity_sha.to_hex(),
            barriers: identity.barriers().iter().map(barrier_dto).collect(),
            region_count: regions.len() as u64,
            label_map_sha256: label_sha.to_hex(),
            regions_sha256: regions_sha.to_hex(),
        };
        let mut bytes = serde_json::to_vec_pretty(&record).map_err(|e| invalid(e.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX_RECORD_BYTES {
            return Err(invalid("analysis record too large (too many barriers)"));
        }
        // Write a private temporary file, then hard-link it to the final name:
        // the link fails if the name exists, so records are never overwritten.
        let tmp = adir.join(format!(
            "{revision}.{}.{}.tmp",
            std::process::id(),
            identity_sha.to_hex()
        ));
        write_atomic(&tmp, &bytes)?;
        let target = record_path(dir, revision);
        let linked = fs::hard_link(&tmp, &target);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => return Ok(revision),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                revision = revision.checked_add(1).ok_or_else(overflow)?;
            }
            Err(e) => return Err(io(&target)(e)),
        }
    }
}

/// Loads and fully verifies one analysis: record against its identity bytes,
/// size limits, asset digests, region validation and label-map consistency.
pub fn load_analysis(dir: &Path, revision: u64) -> Result<StoredAnalysis> {
    load_analysis_budget(dir, revision, None)
}

/// Like [`load_analysis`] but refuses to allocate when the label map and
/// regions would exceed `budget_bytes`.
pub fn load_analysis_budget(
    dir: &Path,
    revision: u64,
    budget_bytes: Option<u64>,
) -> Result<StoredAnalysis> {
    let project = crate::open(dir)?;
    let r = read_record(dir, revision)?;
    if r.facts.render.source != project.source.sha256 {
        return Err(invalid("the analysis belongs to another source PDF"));
    }
    let (width, height) = (r.facts.render.width, r.facts.render.height);
    if let Some(budget) = budget_bytes {
        // Label map: 4 bytes/pixel; regions metadata: ~128 bytes each.
        let label_bytes = u64::from(width) * u64::from(height) * 4;
        let region_bytes = r.dto.region_count * 128;
        let need = label_bytes.saturating_add(region_bytes);
        if need > budget {
            return Err(invalid(format!(
                "analysis needs {need} bytes, more than the budget of {budget}"
            )));
        }
    }
    let label_sha = parse_sha(&r.dto.label_map_sha256, "label_map_sha256")?;
    let regions_sha = parse_sha(&r.dto.regions_sha256, "regions_sha256")?;
    let regions = decode_regions(&get_asset(dir, &regions_sha, "json", MAX_REGIONS_BYTES)?)?;
    if (regions.width(), regions.height()) != (width, height)
        || regions.len() as u64 != r.dto.region_count
    {
        return Err(invalid("record and region list disagree"));
    }
    let png = get_asset(dir, &label_sha, "png", max_png_bytes(width, height))?;
    let labels = decode_labels(&png, width, height)?;
    drop(png);
    check_consistency(&labels, &regions)?;
    let s = summary(r);
    Ok(StoredAnalysis {
        revision: s.revision,
        page: s.page,
        identity: s.identity,
        dpi: s.dpi,
        algorithm: s.algorithm,
        parameters: s.parameters,
        barriers: s.barriers,
        labels,
        regions,
    })
}
