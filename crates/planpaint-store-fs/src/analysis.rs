//! Immutable analysis revisions (task 2.4, ADR 0003).
//!
//! ```text
//! analyses/<revision>.json   record: identity, page, asset digests (never rewritten)
//! assets/<sha256>.png        label map: RGBA 8-bit, each pixel one u32 label (LE)
//! assets/<sha256>.json       region list (planpaint-regions v1)
//! ```
//!
//! Assets are named by the SHA-256 of their bytes and verified on load. A
//! record is published with a no-clobber hard link, so a revision number is
//! never reused or overwritten, even by a concurrent writer. Saving an
//! analysis whose identity already has a revision returns that revision.
//! `project.json` is not touched (its schema stays v1).

use crate::{Error, Result, digest, io, write_atomic};
use planpaint_domain::{AnalysisIdentity, Region, Regions, Sha256};
use planpaint_raster::LabelMap;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const RECORD_FORMAT: &str = "planpaint-analysis";
const REGIONS_FORMAT: &str = "planpaint-regions";
const VERSION: u64 = 1;

/// A stored analysis, fully verified against its assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredAnalysis {
    pub revision: u64,
    pub page: usize,
    /// SHA-256 of [`AnalysisIdentity::canonical_bytes`].
    pub identity: Sha256,
    pub algorithm: String,
    pub parameters: String,
    pub labels: LabelMap,
    pub regions: Regions,
}

/// Record fields only, without loading assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalysisSummary {
    pub revision: u64,
    pub page: usize,
    pub identity: Sha256,
    pub algorithm: String,
    pub parameters: String,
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
    page: u64,
    identity_sha256: String,
    algorithm: String,
    parameters: String,
    width: u32,
    height: u32,
    region_count: u64,
    label_map_sha256: String,
    regions_sha256: String,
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

fn asset_path(dir: &Path, sha: &Sha256, ext: &str) -> PathBuf {
    dir.join("assets").join(format!("{}.{ext}", sha.to_hex()))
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

/// Decodes only an RGBA8 PNG of exactly `width × height`; the decoder may
/// allocate no more than that image needs, so a hostile file cannot dictate
/// a large allocation.
fn decode_labels(png_bytes: &[u8], width: u32, height: u32) -> Result<LabelMap> {
    let bad = |e: png::DecodingError| invalid(format!("label map: {e}"));
    let pixels = u64::from(width) * u64::from(height);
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
    let mut buf = vec![0u8; need];
    let frame = reader.next_frame(&mut buf).map_err(bad)?;
    if frame.buffer_size() != need {
        return Err(invalid("label map has an unexpected row layout"));
    }
    let data: Vec<u32> = buf
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    LabelMap::new(width, height, data).map_err(|e| invalid(format!("label map: {e}")))
}

fn encode_regions(regions: &Regions) -> Result<Vec<u8>> {
    let dto = RegionsDto {
        format: REGIONS_FORMAT.into(),
        schema_version: VERSION,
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
    if dto.format != REGIONS_FORMAT || dto.schema_version != VERSION {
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
        })
        .collect();
    Regions::new(dto.width, dto.height, list).map_err(|e| invalid(format!("regions: {e}")))
}

/// Writes an asset under its content address. An existing file with that
/// name is reused only if its bytes hash to the same digest.
fn put_asset(dir: &Path, bytes: &[u8], ext: &str) -> Result<Sha256> {
    let sha = digest(bytes);
    let path = asset_path(dir, &sha, ext);
    match fs::read(&path) {
        Ok(existing) if digest(&existing) == sha => return Ok(sha),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(io(&path)(e)),
    }
    write_atomic(&path, bytes)?;
    Ok(sha)
}

fn get_asset(dir: &Path, sha: &Sha256, ext: &str) -> Result<Vec<u8>> {
    let path = asset_path(dir, sha, ext);
    let bytes = fs::read(&path).map_err(io(&path))?;
    if digest(&bytes) != *sha {
        return Err(invalid(format!("asset {} is corrupt", path.display())));
    }
    Ok(bytes)
}

fn parse_sha(hex: &str, what: &str) -> Result<Sha256> {
    Sha256::from_hex(hex).ok_or_else(|| invalid(format!("{what} is not 64 hex digits")))
}

fn read_record(dir: &Path, revision: u64) -> Result<RecordDto> {
    let path = record_path(dir, revision);
    let bytes = fs::read(&path).map_err(io(&path))?;
    let r: RecordDto =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
    if r.format != RECORD_FORMAT {
        return Err(invalid(format!("{}: wrong format", path.display())));
    }
    if r.schema_version > VERSION {
        return Err(Error::UnsupportedVersion(r.schema_version));
    }
    if r.schema_version != VERSION || r.revision != revision {
        return Err(invalid(format!(
            "{}: version or revision mismatch",
            path.display()
        )));
    }
    Ok(r)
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

fn summary(r: RecordDto) -> Result<AnalysisSummary> {
    Ok(AnalysisSummary {
        revision: r.revision,
        page: usize::try_from(r.page).map_err(|_| invalid("page out of range"))?,
        identity: parse_sha(&r.identity_sha256, "identity_sha256")?,
        algorithm: r.algorithm,
        parameters: r.parameters,
        width: r.width,
        height: r.height,
        region_count: usize::try_from(r.region_count)
            .map_err(|_| invalid("region count out of range"))?,
    })
}

/// All analyses of the project, oldest first (records only; assets unread).
pub fn list_analyses(dir: &Path) -> Result<Vec<AnalysisSummary>> {
    revisions(dir)?
        .into_iter()
        .map(|n| summary(read_record(dir, n)?))
        .collect()
}

/// Stores an analysis of `page` and returns its revision. If an analysis
/// with the same identity exists, its revision is returned and nothing is
/// written. The label map must be consistent with the regions.
pub fn save_analysis(
    dir: &Path,
    page: usize,
    identity: &AnalysisIdentity,
    labels: &LabelMap,
    regions: &Regions,
) -> Result<u64> {
    if !dir.join(crate::MANIFEST).is_file() {
        return Err(Error::NotAProject(dir.to_path_buf()));
    }
    let canvas = identity.render().canvas();
    if (canvas.width, canvas.height) != (labels.width(), labels.height()) {
        return Err(invalid("label map size differs from the render canvas"));
    }
    check_consistency(labels, regions)?;
    let identity_sha = digest(&identity.canonical_bytes());

    for s in list_analyses(dir)? {
        if s.identity == identity_sha {
            return Ok(s.revision);
        }
    }

    let label_sha = put_asset(dir, &encode_labels(labels)?, "png")?;
    let regions_sha = put_asset(dir, &encode_regions(regions)?, "json")?;

    let adir = analyses_dir(dir);
    fs::create_dir_all(&adir).map_err(io(&adir))?;
    let mut revision = revisions(dir)?.last().copied().unwrap_or(0) + 1;
    loop {
        let record = RecordDto {
            format: RECORD_FORMAT.into(),
            schema_version: VERSION,
            revision,
            page: page as u64,
            identity_sha256: identity_sha.to_hex(),
            algorithm: identity.algorithm().into(),
            parameters: identity.parameters().into(),
            width: labels.width(),
            height: labels.height(),
            region_count: regions.len() as u64,
            label_map_sha256: label_sha.to_hex(),
            regions_sha256: regions_sha.to_hex(),
        };
        let mut bytes = serde_json::to_vec_pretty(&record).map_err(|e| invalid(e.to_string()))?;
        bytes.push(b'\n');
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
            Err(e) if e.kind() == ErrorKind::AlreadyExists => revision += 1,
            Err(e) => return Err(io(&target)(e)),
        }
    }
}

/// Loads and fully verifies one analysis: record, asset digests, region
/// validation and label-map consistency.
pub fn load_analysis(dir: &Path, revision: u64) -> Result<StoredAnalysis> {
    let r = read_record(dir, revision)?;
    let label_sha = parse_sha(&r.label_map_sha256, "label_map_sha256")?;
    let regions_sha = parse_sha(&r.regions_sha256, "regions_sha256")?;
    let regions = decode_regions(&get_asset(dir, &regions_sha, "json")?)?;
    if (regions.width(), regions.height()) != (r.width, r.height)
        || regions.len() as u64 != r.region_count
    {
        return Err(invalid("record and region list disagree"));
    }
    let labels = decode_labels(&get_asset(dir, &label_sha, "png")?, r.width, r.height)?;
    check_consistency(&labels, &regions)?;
    let s = summary(r)?;
    Ok(StoredAnalysis {
        revision: s.revision,
        page: s.page,
        identity: s.identity,
        algorithm: s.algorithm,
        parameters: s.parameters,
        labels,
        regions,
    })
}
