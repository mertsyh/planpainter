//! Binary morphology on row-major `bool` masks.

/// Marks `out[i]` when the window of `half` pixels on both sides of `i`
/// along one line (`len` pixels, `stride` apart, from `start`) holds only
/// `true` pixels of `inp`.
fn erode_line(
    inp: &[bool],
    out: &mut [bool],
    start: usize,
    stride: usize,
    len: usize,
    half: usize,
) {
    let span = 2 * half + 1;
    let mut run = 0usize;
    for k in 0..len {
        out[start + k * stride] = false;
    }
    for k in 0..len {
        run = if inp[start + k * stride] { run + 1 } else { 0 };
        if run >= span {
            out[start + (k - half) * stride] = true;
        }
    }
}

/// Marks `out[i]` when some `true` pixel of `inp` lies within `half` pixels
/// of `i` along one line.
fn dilate_line(
    inp: &[bool],
    out: &mut [bool],
    start: usize,
    stride: usize,
    len: usize,
    half: usize,
) {
    // Distance to the nearest earlier and later `true` pixel.
    let mut last: Option<usize> = None;
    for k in 0..len {
        if inp[start + k * stride] {
            last = Some(k);
        }
        out[start + k * stride] = last.is_some_and(|l| k - l <= half);
    }
    let mut next: Option<usize> = None;
    for k in (0..len).rev() {
        if inp[start + k * stride] {
            next = Some(k);
        }
        if next.is_some_and(|n| n - k <= half) {
            out[start + k * stride] = true;
        }
    }
}

/// Opening of `mask` with a `(2·half + 1)²` square: the union of all such
/// squares that fit inside `mask`.
pub fn open_square(mask: &[bool], w: usize, h: usize, half: usize) -> Vec<bool> {
    let mut a = vec![false; w * h];
    let mut b = vec![false; w * h];
    for y in 0..h {
        erode_line(mask, &mut a, y * w, 1, w, half);
    }
    for x in 0..w {
        erode_line(&a, &mut b, x, w, h, half);
    }
    for y in 0..h {
        dilate_line(&b, &mut a, y * w, 1, w, half);
    }
    for x in 0..w {
        dilate_line(&a, &mut b, x, w, h, half);
    }
    // The opening lies inside the mask; the AND only guards the reasoning.
    for (o, &m) in b.iter_mut().zip(mask) {
        *o &= m;
    }
    b
}
