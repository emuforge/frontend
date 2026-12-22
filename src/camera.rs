//! **This device's camera**, for the room of a game that plays from the server.
//!
//! [`open`] opens one and hands each picture over on a thread of its own ([`Shot`]: the planes as
//! the camera gives them, copied nowhere); dropping what it returns lets the camera go. Nothing is
//! opened before. [`Small::take`] makes a picture the size that a room sends, cut to its shape.
//!
//! Each system's own interface is used, and opened when it is needed: V4L2 on Linux
//! ([`v4l2`]), AVFoundation on macOS and iOS, Media Foundation on Windows. A program without a
//! camera, or on a system without the interface, starts all the same.

use crate::room_ui::Device;

#[cfg(target_vendor = "apple")]
#[allow(unsafe_code, reason = "Objective-C is called there, and each call says why it is right")]
mod avfoundation;
#[cfg(target_os = "windows")]
#[allow(unsafe_code, reason = "COM is called there, and each call says why it is right")]
mod mediafoundation;
#[cfg(target_os = "linux")]
#[allow(unsafe_code, reason = "the kernel's calls are made there, and each says why it is right")]
mod v4l2;

/// What is asked of a camera: at least the size a room sends, and not much more.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
const ASKED: (u32, u32) = (320, 240);
/// How many pictures a second are asked for.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
const ASKED_RATE: u32 = 15;

/// One of a picture's three parts, in someone else's memory.
#[derive(Clone, Copy, Debug)]
pub struct Plane<'a> {
    /// Its bytes, from its first sample on.
    pub data: &'a [u8],
    /// The bytes from one sample to the next.
    pub step: usize,
    /// The bytes from one row to the next.
    pub stride: usize,
    /// How many samples a row has.
    pub width: usize,
    /// How many rows it has.
    pub height: usize,
}

/// A picture as a camera gives it: brightness and two colours (BT.601, as cameras do).
#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    /// Y, Cb and Cr.
    pub planes: [Plane<'a>; 3],
    /// Whether they go from 0 to 255 (JPEG), and not from 16 to 235 and 240.
    pub full: bool,
}

impl<'a> Shot<'a> {
    /// YUYV: each two dots have their colours in common. `None` where there is too little.
    #[must_use]
    pub fn yuyv(data: &'a [u8], stride: usize, (width, height): (usize, usize)) -> Option<Self> {
        let whole = stride.checked_mul(height.checked_sub(1)?)?.checked_add(width / 2 * 4)?;
        if width < 2 || data.len() < whole || stride < width / 2 * 4 {
            return None;
        }
        let chroma = |at| Plane { data: &data[at..], step: 4, stride, width: width / 2, height };
        let y = Plane { data, step: 2, stride, width: width / 2 * 2, height };
        Some(Self { planes: [y, chroma(1), chroma(3)], full: false })
    }

    /// NV12: the brightness, then both colours in turn at half its size.
    #[must_use]
    pub fn nv12(
        (y, y_stride): (&'a [u8], usize),
        (uv, uv_stride): (&'a [u8], usize),
        (width, height): (usize, usize),
        full: bool,
    ) -> Option<Self> {
        let (w, h) = (width / 2, height / 2);
        if w == 0
            || h == 0
            || y.len() < y_stride * (height - 1) + width
            || uv.len() < uv_stride * (h - 1) + w * 2
        {
            return None;
        }
        let y = Plane { data: y, step: 1, stride: y_stride, width, height };
        let chroma =
            |at| Plane { data: &uv[at..], step: 2, stride: uv_stride, width: w, height: h };
        Some(Self { planes: [y, chroma(0), chroma(1)], full })
    }

    /// Three planes one after another in `data` (I420), or with the colours swapped (YV12).
    #[must_use]
    pub fn planar(data: &'a [u8], stride: usize, (width, height): (usize, usize)) -> Option<Self> {
        let (w, h, half) = (width / 2, height / 2, stride / 2);
        let (u, v) = (stride * height, stride * height + half * h);
        if w == 0 || h == 0 || half < w || data.len() < v + half * (h - 1) + w {
            return None;
        }
        let chroma =
            |at: usize| Plane { data: &data[at..], step: 1, stride: half, width: w, height: h };
        let y = Plane { data, step: 1, stride, width, height };
        Some(Self { planes: [y, chroma(u), chroma(v)], full: false })
    }

    /// Y, Cb and Cr of each dot together, from 0 to 255, as a JPEG decodes to.
    #[must_use]
    pub fn jpeg(data: &'a [u8], (width, height): (usize, usize)) -> Option<Self> {
        if width == 0 || height == 0 || data.len() < width * height * 3 {
            return None;
        }
        let plane = |at| Plane { data: &data[at..], step: 3, stride: width * 3, width, height };
        Some(Self { planes: [plane(0), plane(1), plane(2)], full: true })
    }
}

/// A picture of the size that a room sends, as the encoder takes it: 4:2:0 in three planes, BT.709
/// from 16 to 235, which is what a room's pictures are decoded as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Small {
    /// Its width, which is even.
    pub width: usize,
    /// Its height, which is even.
    pub height: usize,
    /// The brightness.
    pub y: Vec<u8>,
    /// The blue difference, at half the size.
    pub u: Vec<u8>,
    /// The red difference, at half the size.
    pub v: Vec<u8>,
}

impl Small {
    /// A black one.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        let colours = (width / 2) * (height / 2);
        Self {
            width,
            height,
            y: vec![16; width * height],
            u: vec![128; colours],
            v: vec![128; colours],
        }
    }

    /// Takes a camera's picture: its middle, in this one's shape, each dot the mean of what it
    /// covers (of nine places in it at most).
    pub fn take(&mut self, shot: &Shot<'_>) {
        let (w, h) = (self.width, self.height);
        shrink(&shot.planes[0], (w, h), &mut self.y);
        shrink(&shot.planes[1], (w / 2, h / 2), &mut self.u);
        shrink(&shot.planes[2], (w / 2, h / 2), &mut self.v);
        // From BT.601 to BT.709, and to the smaller range.
        let (scale_y, scale_c, least) =
            if shot.full { (219.0 / 255.0, 224.0 / 255.0, 0.0) } else { (1.0, 1.0, 16.0) };
        let (y, u, v) = (&mut self.y, &mut self.u, &mut self.v);
        for row in 0..h / 2 {
            for col in 0..w / 2 {
                let at = row * (w / 2) + col;
                let cb = (f32::from(u[at]) - 128.0) * scale_c;
                let cr = (f32::from(v[at]) - 128.0) * scale_c;
                let shift = 16.0 - 0.11555 * cb - 0.20794 * cr;
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let at = (row * 2 + dy) * w + col * 2 + dx;
                    y[at] = ((f32::from(y[at]) - least) * scale_y + shift).round() as u8;
                }
                u[at] = (1.01864 * cb + 0.11462 * cr + 128.0).round() as u8;
                v[at] = (0.07505 * cb + 1.02533 * cr + 128.0).round() as u8;
            }
        }
    }

    /// The picture as RGBA, for this device's own tile.
    #[must_use]
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * 4);
        for (at, &y) in self.y.iter().enumerate() {
            let (row, col) = (at / self.width, at % self.width);
            let colour = (row / 2) * (self.width / 2) + col / 2;
            let y = (f32::from(y) - 16.0) * 1.164_38;
            let cb = f32::from(self.u[colour]) - 128.0;
            let cr = f32::from(self.v[colour]) - 128.0;
            out.extend([
                (y + 1.792_74 * cr) as u8,
                (y - 0.213_25 * cb - 0.532_91 * cr) as u8,
                (y + 2.112_4 * cb) as u8,
                255,
            ]);
        }
        out
    }
}

impl openh264::formats::YUVSource for Small {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.width, self.width / 2, self.width / 2)
    }

    fn y(&self) -> &[u8] {
        &self.y
    }

    fn u(&self) -> &[u8] {
        &self.u
    }

    fn v(&self) -> &[u8] {
        &self.v
    }
}

/// The part of `from` samples that covers `to` of them after the other side is scaled by `num / den`.
fn cut(from: usize, to: usize, (num, den): (usize, usize)) -> (usize, usize) {
    let used = (to * num / den).clamp(1, from);
    ((from - used) / 2, used)
}

/// Fills `out` (`width` by `height`) with the middle of a plane.
fn shrink(plane: &Plane<'_>, (width, height): (usize, usize), out: &mut [u8]) {
    // The camera's samples for one here, the smaller of both sides', so that both are filled.
    let scale = if plane.width * height < plane.height * width {
        (plane.width, width)
    } else {
        (plane.height, height)
    };
    let (left, across) = cut(plane.width, width, scale);
    let (top, down) = cut(plane.height, height, scale);
    // Up to three places in what a dot covers, from its first to its last sample.
    let places = |at: usize, first: usize, used: usize, all: usize| -> ([usize; 3], usize) {
        let from = first + at * used / all;
        let to = (first + (at + 1) * used / all).max(from + 1);
        let n = (to - from).min(3);
        (std::array::from_fn(|i| from + i * (to - from) / n.max(1)), n)
    };
    let columns: Vec<_> = (0..width).map(|x| places(x, left, across, width)).collect();
    for (y, row) in out.chunks_exact_mut(width).take(height).enumerate() {
        let (rows, n_rows) = places(y, top, down, height);
        for (to, (cols, n_cols)) in row.iter_mut().zip(&columns) {
            let mut sum = 0u32;
            for &r in &rows[..n_rows] {
                let line = &plane.data[r * plane.stride..];
                for &c in &cols[..*n_cols] {
                    sum += u32::from(line[c * plane.step]);
                }
            }
            let n = (n_rows * n_cols) as u32;
            *to = ((sum + n / 2) / n) as u8;
        }
    }
}

/// How many pictures a second go to the room. A camera often gives more, whatever is asked of it.
pub const RATE: u32 = 15;

/// Thins a camera's pictures out to [`RATE`], evenly.
#[derive(Default)]
pub(crate) struct Pace {
    next: Option<std::time::Instant>,
}

impl Pace {
    /// Whether the picture that is here now is one of them.
    pub(crate) fn due(&mut self, now: std::time::Instant) -> bool {
        let every = std::time::Duration::from_secs(1) / RATE;
        // A picture that is a little early is the one: the camera's next would be late.
        let early = every / 4;
        match self.next {
            Some(next) if now + early < next => return false,
            // On its own beat, unless the camera fell behind it.
            Some(next) if next + every > now => self.next = Some(next + every),
            _ => self.next = Some(now + every),
        }
        true
    }
}

/// A camera's JPEG, as Y, Cb and Cr of each dot together, and its size.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
fn jpeg(data: &[u8]) -> Option<(Vec<u8>, (usize, usize))> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::YCbCr);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(data, options);
    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    Some((pixels, (width, height)))
}

/// What keeps a camera open: it is let go when this is dropped, and no picture comes after that.
pub trait Camera: Send {
    /// Whether the camera went away: no more pictures come.
    fn is_gone(&self) -> bool {
        false
    }
}

/// Where a camera's pictures go, on the camera's own thread.
pub type Take = Box<dyn FnMut(&Shot<'_>) + Send>;

/// The cameras there are. The system may take a moment to say.
#[must_use]
pub fn list() -> Vec<Device> {
    #[cfg(target_os = "linux")]
    return v4l2::list();
    #[cfg(target_vendor = "apple")]
    return avfoundation::list();
    #[cfg(target_os = "windows")]
    return mediafoundation::list();
    #[cfg(not(any(target_os = "linux", target_vendor = "apple", target_os = "windows")))]
    Vec::new()
}

/// Asks the player whether the app may use the microphone, where the system wants that, and waits
/// for the answer.
///
/// # Errors
/// It may not, in words for the player.
pub fn microphone_allowed() -> Result<(), String> {
    #[cfg(target_vendor = "apple")]
    avfoundation::allowed(&avfoundation::MICROPHONE)?;
    #[cfg(target_os = "ios")]
    avfoundation::record_and_play()?;
    Ok(())
}

/// Opens a camera by its [`Device::id`], or the first one where `id` is empty.
///
/// # Errors
/// Why it cannot be used, in words for the player.
pub fn open(id: &str, take: Take) -> Result<Box<dyn Camera>, String> {
    #[cfg(target_os = "linux")]
    return v4l2::open(id, take);
    #[cfg(target_vendor = "apple")]
    return avfoundation::open(id, take);
    #[cfg(target_os = "windows")]
    return mediafoundation::open(id, take);
    #[cfg(not(any(target_os = "linux", target_vendor = "apple", target_os = "windows")))]
    {
        let _ = (id, take);
        Err("The app does not send a camera on this system yet".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of a dot of a small picture.
    fn dot(small: &Small, x: usize, y: usize) -> [u8; 3] {
        let at = (y * small.width + x) * 4;
        let rgba = small.rgba();
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    }

    /// Y, Cb and Cr of a colour in BT.601, from 0 to 255.
    fn jpeg_of([r, g, b]: [f32; 3]) -> [u8; 3] {
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        [y, 128.0 + 0.564 * (b - y), 128.0 + 0.713 * (r - y)].map(|v| v.round() as u8)
    }

    #[test]
    fn a_wide_pictures_middle_fills_the_tile_in_its_own_colours() {
        // 160 by 90: grey at the sides, which a 4:3 tile leaves out, red on the left of the middle
        // and blue on its right.
        let (w, h) = (160, 90);
        let mut data = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                data.extend(match x {
                    0..20 | 140..160 => jpeg_of([128.0; 3]),
                    20..80 => jpeg_of([200.0, 30.0, 30.0]),
                    _ => jpeg_of([30.0, 30.0, 200.0]),
                });
            }
        }
        let mut small = Small::new(240, 180);
        small.take(&Shot::jpeg(&data, (w, h)).unwrap());
        for (x, expected) in
            [(2, [200, 30, 30]), (110, [200, 30, 30]), (130, [30, 30, 200]), (237, [30, 30, 200])]
        {
            for y in [0, 90, 179] {
                let got = dot(&small, x, y);
                assert!(
                    got.iter().zip(&expected).all(|(a, b): (&u8, &u8)| a.abs_diff(*b) <= 4),
                    "{x},{y}: {got:?} and not {expected:?}"
                );
            }
        }
    }

    #[test]
    fn a_cameras_pictures_are_thinned_out_evenly() {
        let start = std::time::Instant::now();
        for (rate, least, most) in
            [(30, 74, 76), (60, 74, 76), (25, 72, 78), (15, 74, 76), (10, 50, 50)]
        {
            let mut pace = Pace::default();
            // Five seconds of a camera whose pictures come up to 3 ms early or late.
            let taken = (0..rate * 5)
                .filter(|&n: &u32| {
                    let at = f64::from(n) / f64::from(rate) + f64::from(n * 5 % 7) * 0.0004;
                    pace.due(start + std::time::Duration::from_secs_f64(at))
                })
                .count();
            assert!((least..=most).contains(&taken), "{rate}: {taken}");
        }
    }

    #[test]
    fn each_layout_gives_the_same_picture() {
        let (w, h) = (64usize, 48usize);
        // Brightness from left to right, one colour.
        let bright = |x: usize| 16 + (x * 200 / w) as u8;
        let (cb, cr) = (100u8, 170u8);
        let stride = w * 2 + 8;
        let mut yuyv = vec![0; stride * h];
        let mut y = vec![0; w * h];
        for row in 0..h {
            for x in 0..w {
                yuyv[row * stride + x * 2] = bright(x);
                yuyv[row * stride + x * 2 + 1] = if x % 2 == 0 { cb } else { cr };
                y[row * w + x] = bright(x);
            }
        }
        let uv: Vec<u8> = (0..w * h / 2).map(|i| if i % 2 == 0 { cb } else { cr }).collect();
        let mut i420 = y.clone();
        i420.extend(std::iter::repeat_n(cb, w * h / 4));
        i420.extend(std::iter::repeat_n(cr, w * h / 4));
        let all = [
            Shot::yuyv(&yuyv, stride, (w, h)).unwrap(),
            Shot::nv12((&y, w), (&uv, w), (w, h), false).unwrap(),
            Shot::planar(&i420, w, (w, h)).unwrap(),
        ];
        let taken: Vec<_> = all
            .iter()
            .map(|shot| {
                let mut small = Small::new(24, 18);
                small.take(shot);
                small
            })
            .collect();
        assert_eq!(taken[0], taken[1]);
        assert_eq!(taken[1], taken[2]);
        assert!(taken[0].y.windows(2).take(23).all(|p| p[0] < p[1]));
        // Too little data is no picture.
        assert!(Shot::yuyv(&yuyv[..stride * h - 9], stride, (w, h)).is_none());
        assert!(Shot::nv12((&y[1..], w), (&uv, w), (w, h), false).is_none());
        assert!(Shot::planar(&i420[1..], w, (w, h)).is_none());
        assert!(Shot::jpeg(&i420, (w, h)).is_none());
    }
}
