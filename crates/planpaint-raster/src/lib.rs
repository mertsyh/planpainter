//! Owned, tightly packed, top-down raster buffers (ADR 0001, ADR 0005).
//!
//! Coordinates are zero-based integer pixels, with the origin at the
//! top-left. Windows are half-open rectangles in the source or destination
//! raster. All constructors reject empty dimensions and pixel counts
//! exceeding u32::MAX.

pub mod compose;
pub mod morph;
pub mod polygon;
pub mod trace;

use planpaint_domain::Window;
use std::alloc::Layout;
use std::fmt;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RasterError {
    EmptyDimensions,
    SizeOverflow,
    AllocationFailed,
    LengthMismatch { expected: usize, actual: usize },
    InvalidMaskValue(u8),
    OutOfBounds { x: u32, y: u32 },
    InvalidWindow(Window),
    TileSizeMismatch,
}

impl fmt::Display for RasterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyDimensions => write!(f, "raster dimensions must be positive"),
            Self::SizeOverflow => write!(f, "raster size exceeds supported limits"),
            Self::AllocationFailed => write!(f, "raster allocation failed"),
            Self::LengthMismatch { expected, actual } => {
                write!(f, "expected {expected} pixels, got {actual}")
            }
            Self::InvalidMaskValue(v) => write!(f, "invalid mask value {v}"),
            Self::OutOfBounds { x, y } => write!(f, "pixel ({x}, {y}) out of bounds"),
            Self::InvalidWindow(w) => write!(f, "invalid raster window {w:?}"),
            Self::TileSizeMismatch => write!(f, "tile dimensions differ from window"),
        }
    }
}

impl std::error::Error for RasterError {}

pub type Result<T> = std::result::Result<T, RasterError>;

fn pixel_count<T>(width: u32, height: u32) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(RasterError::EmptyDimensions);
    }

    // Enforce the same pixel-count limit on 32-bit and 64-bit hosts.
    let count = width.checked_mul(height).ok_or(RasterError::SizeOverflow)?;

    let count = usize::try_from(count).map_err(|_| RasterError::SizeOverflow)?;

    // Also check the byte extent for multi-byte pixels and Vec's limit.
    Layout::array::<T>(count).map_err(|_| RasterError::SizeOverflow)?;

    Ok(count)
}

fn reserved<T>(count: usize) -> Result<Vec<T>> {
    let mut data = Vec::new();
    data.try_reserve_exact(count)
        .map_err(|_| RasterError::AllocationFailed)?;
    Ok(data)
}

fn validate_mask(data: &[u8]) -> Result<()> {
    if let Some(&value) = data.iter().find(|&&v| v > 1) {
        return Err(RasterError::InvalidMaskValue(value));
    }
    Ok(())
}

/// Validate the entire rectangle before copying or modifying any pixels.
fn window_rows(width: u32, height: u32, win: Window) -> Result<impl Iterator<Item = Range<usize>>> {
    let invalid = RasterError::InvalidWindow(win);

    let Some(x1) = win.x0.checked_add(win.width) else {
        return Err(invalid);
    };
    let Some(y1) = win.y0.checked_add(win.height) else {
        return Err(invalid);
    };

    if win.width == 0 || win.height == 0 || x1 > width || y1 > height {
        return Err(invalid);
    }

    // The parent buffer's checked pixel count bounds every row offset.
    Ok((win.y0..y1).map(move |y| {
        let start = (y * width + win.x0) as usize;
        start..start + win.width as usize
    }))
}

macro_rules! raster {
    ($(#[$attr:meta])* $name:ident, $pixel:ty $(, $validate:ident)?) => {
        $(#[$attr])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            width: u32,
            height: u32,
            data: Vec<$pixel>,
        }

        impl $name {
            /// Take ownership of an exact-length, row-major pixel buffer.
            pub fn new(width: u32, height: u32, data: Vec<$pixel>) -> Result<Self> {
                let expected = pixel_count::<$pixel>(width, height)?;

                if data.len() != expected {
                    return Err(RasterError::LengthMismatch {
                        expected,
                        actual: data.len(),
                    });
                }

                $($validate(&data)?;)?

                Ok(Self {
                    width,
                    height,
                    data,
                })
            }

            /// Allocate a raster initialized to one pixel value.
            pub fn filled(width: u32, height: u32, value: $pixel) -> Result<Self> {
                let count = pixel_count::<$pixel>(width, height)?;
                $($validate(&[value])?;)?

                let mut data = reserved(count)?;
                data.resize(count, value);

                Ok(Self {
                    width,
                    height,
                    data,
                })
            }

            pub fn width(&self) -> u32 {
                self.width
            }

            pub fn height(&self) -> u32 {
                self.height
            }

            /// All pixels in row-major order, without padding.
            pub fn data(&self) -> &[$pixel] {
                &self.data
            }

            /// Recover the backing allocation without copying.
            pub fn into_data(self) -> Vec<$pixel> {
                self.data
            }

            /// Return None for coordinates outside the raster.
            pub fn get(&self, x: u32, y: u32) -> Option<$pixel> {
                self.row(y)?.get(x as usize).copied()
            }

            /// Reject invalid coordinates or values without modifying the raster.
            pub fn set(&mut self, x: u32, y: u32, value: $pixel) -> Result<()> {
                if x >= self.width || y >= self.height {
                    return Err(RasterError::OutOfBounds { x, y });
                }

                $($validate(&[value])?;)?

                self.data[(y * self.width + x) as usize] = value;
                Ok(())
            }

            /// Borrow one complete row of pixels.
            pub fn row(&self, y: u32) -> Option<&[$pixel]> {
                if y >= self.height {
                    return None;
                }

                let start = (y * self.width) as usize;
                Some(&self.data[start..start + self.width as usize])
            }

            /// Iterate over complete rows from top to bottom.
            pub fn rows(&self) -> std::slice::ChunksExact<'_, $pixel> {
                self.data.chunks_exact(self.width as usize)
            }

            /// Extract an owned tile. Its local origin is (0, 0).
            pub fn copy_window_from(&self, win: Window) -> Result<Self> {
                let rows = window_rows(self.width, self.height, win)?;
                let count = pixel_count::<$pixel>(win.width, win.height)?;
                let mut data = reserved(count)?;

                for range in rows {
                    data.extend_from_slice(&self.data[range]);
                }

                // The source already satisfies the pixel-value invariant.
                Ok(Self {
                    width: win.width,
                    height: win.height,
                    data,
                })
            }

            /// Replace an exact-size destination window with a tile.
            /// All checks complete before the first write.
            pub fn paste_window(&mut self, win: Window, tile: &Self) -> Result<()> {
                let rows = window_rows(self.width, self.height, win)?;

                if tile.width != win.width || tile.height != win.height {
                    return Err(RasterError::TileSizeMismatch);
                }

                for (range, source) in rows.zip(tile.rows()) {
                    self.data[range].copy_from_slice(source);
                }

                Ok(())
            }
        }
    };
}

raster!(
    /// Grayscale intensity, one byte per pixel. Black is 0, white is 255.
    Gray8,
    u8
);

raster!(
    /// Interleaved red, green and blue, three bytes per pixel.
    Rgb8,
    [u8; 3]
);

raster!(
    /// Binary mask, one byte per pixel. Only 0 and 1 are valid.
    Mask,
    u8,
    validate_mask
);

raster!(
    /// Region labels, one u32 per pixel. Zero means no label.
    LabelMap,
    u32
);

// Mutable slices are available only when every pixel value is valid.
// Mask writes must preserve its binary invariant.
macro_rules! mutable_rows {
    ($name:ident, $pixel:ty) => {
        impl $name {
            pub fn row_mut(&mut self, y: u32) -> Option<&mut [$pixel]> {
                if y >= self.height {
                    return None;
                }

                let start = (y * self.width) as usize;
                Some(&mut self.data[start..start + self.width as usize])
            }
        }
    };
}

mutable_rows!(Gray8, u8);
mutable_rows!(Rgb8, [u8; 3]);
mutable_rows!(LabelMap, u32);

impl Rgb8 {
    /// Packed RGB bytes suitable for encoders.
    pub fn as_bytes(&self) -> &[u8] {
        self.data.as_flattened()
    }
}

/// A binary mask placed at `(x0, y0)` on a canvas: the bounding-box crop
/// used for edited and derived regions (ADR 0003). The mask is never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CropMask {
    x0: u32,
    y0: u32,
    mask: Mask,
}

impl CropMask {
    /// Fails if the mask would extend past `u32` coordinates.
    pub fn new(x0: u32, y0: u32, mask: Mask) -> Result<Self> {
        x0.checked_add(mask.width())
            .ok_or(RasterError::SizeOverflow)?;
        y0.checked_add(mask.height())
            .ok_or(RasterError::SizeOverflow)?;
        Ok(Self { x0, y0, mask })
    }

    /// `[x0, y0, x1, y1)` on the canvas.
    pub fn bbox(&self) -> [u32; 4] {
        [
            self.x0,
            self.y0,
            self.x0 + self.mask.width(),
            self.y0 + self.mask.height(),
        ]
    }

    pub fn mask(&self) -> &Mask {
        &self.mask
    }

    /// Whether canvas pixel `(x, y)` is set.
    pub fn contains(&self, x: u32, y: u32) -> bool {
        match (x.checked_sub(self.x0), y.checked_sub(self.y0)) {
            (Some(mx), Some(my)) => self.mask.get(mx, my) == Some(1),
            _ => false,
        }
    }

    /// Number of set pixels.
    pub fn area(&self) -> u64 {
        self.mask.data().iter().map(|&v| u64::from(v)).sum()
    }
}

/// Pixels of a window that lie outside the outer boundary of one label.
///
/// The window is `bbox` grown by one pixel on each side (clamped to the
/// canvas). A breadth-first flood starts from every window-edge pixel that
/// does not carry `label` and moves 4-connected through pixels that do not
/// carry `label`. Pixels it reaches are outside; pixels it cannot reach
/// (other than `label` itself) are enclosed by the region (holes: furniture,
/// symbols and their ink). Shared by containment, its verification on load,
/// and cell splitting, so all three agree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exterior {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    reached: Vec<bool>,
}

impl Exterior {
    pub fn of(labels: &LabelMap, label: u32, bbox: [u32; 4]) -> Self {
        let (w, h) = (labels.width(), labels.height());
        let x0 = bbox[0].saturating_sub(1);
        let y0 = bbox[1].saturating_sub(1);
        let x1 = bbox[2].saturating_add(1).min(w).max(x0);
        let y1 = bbox[3].saturating_add(1).min(h).max(y0);
        let bw = (x1 - x0) as usize;
        let bh = (y1 - y0) as usize;
        let mut reached = vec![false; bw * bh];
        let mut queue = std::collections::VecDeque::new();
        let is_label = |x: u32, y: u32| labels.get(x, y) == Some(label);
        let seed = |x: u32,
                    y: u32,
                    reached: &mut Vec<bool>,
                    q: &mut std::collections::VecDeque<(u32, u32)>| {
            let k = (y - y0) as usize * bw + (x - x0) as usize;
            if !is_label(x, y) && !reached[k] {
                reached[k] = true;
                q.push_back((x, y));
            }
        };
        if bw > 0 && bh > 0 {
            for y in y0..y1 {
                seed(x0, y, &mut reached, &mut queue);
                seed(x1 - 1, y, &mut reached, &mut queue);
            }
            for x in x0..x1 {
                seed(x, y0, &mut reached, &mut queue);
                seed(x, y1 - 1, &mut reached, &mut queue);
            }
        }
        while let Some((x, y)) = queue.pop_front() {
            let nb = [
                (x > x0).then(|| (x - 1, y)),
                (x + 1 < x1).then(|| (x + 1, y)),
                (y > y0).then(|| (x, y - 1)),
                (y + 1 < y1).then(|| (x, y + 1)),
            ];
            for (nx, ny) in nb.into_iter().flatten() {
                let k = (ny - y0) as usize * bw + (nx - x0) as usize;
                if !reached[k] && !is_label(nx, ny) {
                    reached[k] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
        Self {
            x0,
            y0,
            x1,
            y1,
            reached,
        }
    }

    /// Whether `(x, y)` is enclosed: inside the window and not reached.
    /// Pixels of the label itself also count as enclosed.
    pub fn encloses(&self, x: u32, y: u32) -> bool {
        if !(self.x0..self.x1).contains(&x) || !(self.y0..self.y1).contains(&y) {
            return false;
        }
        let bw = (self.x1 - self.x0) as usize;
        !self.reached[(y - self.y0) as usize * bw + (x - self.x0) as usize]
    }
}

#[cfg(test)]
mod tests;
