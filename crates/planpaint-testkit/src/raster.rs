//! Ground-truth label maps rasterized directly from the scene geometry.
//!
//! Pixel convention: pixel (i, j) covers the canonical-space square whose centre is
//! `((i + 0.5) · 72 / dpi, (j + 0.5) · 72 / dpi)`. A pixel belongs to a polygon when its
//! centre is inside it (half-open, even-odd rule). This makes the maps exact for
//! geometry aligned to the pixel grid and independent of any PDF renderer.

use crate::geometry::Polygon;
use crate::scene::Scene;

/// Outside the building / unpainted background.
pub const LABEL_OUTSIDE: u16 = 0;
/// Solid wall.
pub const LABEL_WALL: u16 = 1;
/// First room label; room `n` (0-based, scene order) has label `LABEL_FIRST_ROOM + n`.
pub const LABEL_FIRST_ROOM: u16 = 2;
/// Ambiguous area (door openings): excluded from metrics.
pub const LABEL_IGNORE: u16 = u16::MAX;

/// Upper bound on label-map size, to keep test tooling memory bounded (~300 MB).
pub const MAX_PIXELS: u64 = 150_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelMap {
    pub dpi: u32,
    pub width: u32,
    pub height: u32,
    /// Row-major, `width * height` entries.
    pub data: Vec<u16>,
}

/// Pixel dimension for a canonical length at a DPI (rounded to nearest, minimum 1).
/// Renderers may round differently; task 0.4 must check this against PDFium.
pub fn pixel_len(len_pt: f64, dpi: u32) -> u32 {
    ((len_pt * f64::from(dpi) / 72.0).round() as u32).max(1)
}

impl LabelMap {
    pub fn get(&self, x: u32, y: u32) -> u16 {
        self.data[(y as usize) * (self.width as usize) + x as usize]
    }

    pub fn count(&self, label: u16) -> usize {
        self.data.iter().filter(|&&v| v == label).count()
    }

    /// 16-bit grayscale PNG holding the raw label values.
    pub fn to_png16(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut bytes = Vec::with_capacity(self.data.len() * 2);
        for v in &self.data {
            bytes.extend_from_slice(&v.to_be_bytes());
        }
        encode(
            self.width,
            self.height,
            png::ColorType::Grayscale,
            png::BitDepth::Sixteen,
            &bytes,
        )
    }

    /// Reads a map written by [`Self::to_png16`] (real-plan truth, task 2.11).
    /// The DPI is not stored in the PNG and is given by the caller.
    pub fn from_png16(bytes: &[u8], dpi: u32) -> Result<Self, String> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .map_err(|e| e.to_string())?;
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        if (info.color_type, info.bit_depth) != (png::ColorType::Grayscale, png::BitDepth::Sixteen)
        {
            return Err("label maps are 16-bit grayscale".into());
        }
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(format!("{width} x {height} exceeds MAX_PIXELS"));
        }
        let size = reader.output_buffer_size().ok_or("image too large")?;
        let mut buf = vec![0; size];
        reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let data = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect::<Vec<_>>();
        if data.len() != width as usize * height as usize {
            return Err("label map size mismatch".into());
        }
        Ok(Self {
            dpi,
            width,
            height,
            data,
        })
    }

    /// Colour preview for humans. Not used by metrics.
    pub fn to_preview_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        const ROOM_COLOURS: [[u8; 3]; 8] = [
            [244, 204, 161],
            [170, 214, 236],
            [198, 228, 170],
            [236, 186, 206],
            [222, 210, 160],
            [190, 182, 232],
            [160, 222, 208],
            [240, 170, 150],
        ];
        let mut bytes = Vec::with_capacity(self.data.len() * 3);
        for &v in &self.data {
            let rgb = match v {
                LABEL_OUTSIDE => [255, 255, 255],
                LABEL_WALL => [40, 40, 40],
                LABEL_IGNORE => [255, 0, 255],
                room => ROOM_COLOURS[usize::from(room - LABEL_FIRST_ROOM) % ROOM_COLOURS.len()],
            };
            bytes.extend_from_slice(&rgb);
        }
        encode(
            self.width,
            self.height,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &bytes,
        )
    }
}

fn encode(
    width: u32,
    height: u32,
    color: png::ColorType,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(color);
        enc.set_depth(depth);
        let mut writer = enc.write_header()?;
        writer.write_image_data(data)?;
        writer.finish()?;
    }
    Ok(out)
}

/// Rasterize the ground truth. Paint order: rooms, then walls, then openings,
/// so walls and openings win wherever geometry touches.
pub fn rasterize(scene: &Scene, dpi: u32) -> Result<LabelMap, String> {
    if dpi == 0 {
        return Err("dpi must be positive".into());
    }
    let width = pixel_len(scene.page.width_pt, dpi);
    let height = pixel_len(scene.page.height_pt, dpi);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!(
            "label map {width}x{height} at {dpi} dpi exceeds {MAX_PIXELS} pixels"
        ));
    }
    let mut map = LabelMap {
        dpi,
        width,
        height,
        data: vec![LABEL_OUTSIDE; width as usize * height as usize],
    };
    let scale = f64::from(dpi) / 72.0;
    for (n, room) in scene.rooms.iter().enumerate() {
        let label = LABEL_FIRST_ROOM + u16::try_from(n).map_err(|_| "too many rooms")?;
        fill_polygon(&mut map, &room.polygon, scale, label);
    }
    for wall in &scene.walls {
        fill_polygon(&mut map, wall, scale, LABEL_WALL);
    }
    for opening in &scene.openings {
        fill_polygon(&mut map, &opening.polygon, scale, LABEL_IGNORE);
    }
    Ok(map)
}

fn fill_polygon(map: &mut LabelMap, poly: &Polygon, scale: f64, label: u16) {
    let b = poly.bounds();
    let row_start = (b.min_y * scale).floor().max(0.0) as usize;
    let row_end = ((b.max_y * scale).ceil() as usize + 1).min(map.height as usize);
    let width = map.width as usize;
    let mut xs: Vec<f64> = Vec::new();
    for j in row_start..row_end {
        let yc = (j as f64 + 0.5) / scale;
        xs.clear();
        for (p, q) in poly.edges() {
            if (p.y <= yc && q.y > yc) || (q.y <= yc && p.y > yc) {
                xs.push(p.x + (yc - p.y) * (q.x - p.x) / (q.y - p.y));
            }
        }
        xs.sort_by(f64::total_cmp);
        for span in xs.as_chunks::<2>().0 {
            // Pixel centre (i + 0.5) / scale in [x0, x1).
            let i0 = (span[0] * scale - 0.5).ceil().max(0.0) as usize;
            let i1 = ((span[1] * scale - 0.5).ceil().max(0.0) as usize).min(width);
            if i0 < i1 {
                map.data[j * width + i0..j * width + i1].fill(label);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::PageSetup;
    use crate::scene::Room;

    fn scene_with(rooms: Vec<Polygon>) -> Scene {
        Scene {
            page: PageSetup {
                width_pt: 100.0,
                height_pt: 50.0,
                ..PageSetup::a3_landscape()
            },
            walls: vec![],
            rooms: rooms
                .into_iter()
                .enumerate()
                .map(|(i, polygon)| Room {
                    name: format!("R{i}"),
                    polygon,
                })
                .collect(),
            openings: vec![],
            furniture: vec![],
            hatches: vec![],
            texts: vec![],
        }
    }

    #[test]
    fn grid_aligned_rect_is_exact_at_any_integer_scale() {
        let s = scene_with(vec![Polygon::rect(10.0, 5.0, 30.0, 20.0)]);
        for dpi in [72, 144, 216] {
            let m = rasterize(&s, dpi).unwrap();
            let k = (dpi / 72) as usize;
            assert_eq!(m.count(LABEL_FIRST_ROOM), 600 * k * k, "dpi {dpi}");
        }
    }

    #[test]
    fn pixel_centre_convention() {
        // Rect from x=0.4 to 1.6 at 72 dpi covers only pixel 0 (centre 0.5) and 1 (1.5).
        let s = scene_with(vec![Polygon::rect(0.4, 0.4, 1.2, 1.2)]);
        let m = rasterize(&s, 72).unwrap();
        assert_eq!(m.count(LABEL_FIRST_ROOM), 4);
        assert_eq!(m.get(0, 0), LABEL_FIRST_ROOM);
        assert_eq!(m.get(2, 0), LABEL_OUTSIDE);
    }

    #[test]
    fn dimensions_follow_dpi() {
        let s = scene_with(vec![]);
        let m = rasterize(&s, 144).unwrap();
        assert_eq!((m.width, m.height), (200, 100));
    }

    #[test]
    fn rejects_zero_dpi_and_huge_maps() {
        let s = scene_with(vec![]);
        assert!(rasterize(&s, 0).is_err());
        let mut big = s.clone();
        big.page.width_pt = 100_000.0;
        big.page.height_pt = 100_000.0;
        assert!(rasterize(&big, 300).is_err());
    }

    #[test]
    fn png16_round_trips() {
        let map = LabelMap {
            dpi: 150,
            width: 3,
            height: 2,
            data: vec![0, 1, 2, 300, LABEL_IGNORE, 65_534],
        };
        let back = LabelMap::from_png16(&map.to_png16().unwrap(), 150).unwrap();
        assert_eq!(back, map);
        let preview = map.to_preview_png().unwrap();
        assert!(
            LabelMap::from_png16(&preview, 150).is_err(),
            "RGB is refused"
        );
    }
}
