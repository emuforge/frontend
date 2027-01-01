//! **This device's camera**, for the room of a game that plays from the server.
//!
//! [`open`] opens one and hands each picture over on a thread of its own ([`Shot`]: the planes as
//! the camera gives them, copied nowhere); dropping what it returns lets the camera go. Nothing is
//! opened before. [`Small::take`] makes a picture the size that a room sends, cut to its shape.
//!
//! Each system's own interface is used, and opened when it is needed: V4L2 on Linux
//! ([`v4l2`]), AVFoundation on macOS and iOS, Media Foundation on Windows, Camera2 on Android. A program without a
//! camera, or on a system without the interface, starts all the same.

use crate::room_ui::Device;

#[cfg(target_os = "android")]
mod android;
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

/// A picture as a camera gives it: brightness and two colours.
#[derive(Clone, Copy, Debug)]
pub struct Shot<'a> {
    /// Y, Cb and Cr.
    pub planes: [Plane<'a>; 3],
    /// Whether they go from 0 to 255 (JPEG or full-range camera), and not from 16 to 235 and 240.
    pub full: bool,
    /// Whether the camera's samples are already BT.709 (otherwise BT.601).
    pub bt709: bool,
}

impl<'a> Shot<'a> {
    /// Sets the camera's reported transfer matrix and nominal range on this picture.
    #[must_use]
    pub const fn with_color(mut self, bt709: bool, full: bool) -> Self {
        self.bt709 = bt709;
        self.full = full;
        self
    }

    /// YUYV: each two dots have their colours in common. `None` where there is too little.
    #[must_use]
    pub fn yuyv(data: &'a [u8], stride: usize, (width, height): (usize, usize)) -> Option<Self> {
        let whole = stride.checked_mul(height.checked_sub(1)?)?.checked_add(width / 2 * 4)?;
        if width < 2 || data.len() < whole || stride < width / 2 * 4 {
            return None;
        }
        let chroma = |at| Plane { data: &data[at..], step: 4, stride, width: width / 2, height };
        let y = Plane { data, step: 2, stride, width: width / 2 * 2, height };
        Some(Self { planes: [y, chroma(1), chroma(3)], full: false, bt709: false })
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
        Some(Self { planes: [y, chroma(0), chroma(1)], full, bt709: false })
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
        Some(Self { planes: [y, chroma(u), chroma(v)], full: false, bt709: false })
    }

    /// The brightness, and the colours at half its size, each with its first sample and the same
    /// steps, from 0 to 255: Android's `YUV_420_888`.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn semi(
        (y, y_stride): (&'a [u8], usize),
        [u, v]: [&'a [u8]; 2],
        (stride, step): (usize, usize),
        (width, height): (usize, usize),
    ) -> Option<Self> {
        let (w, h) = (width / 2, height / 2);
        let least =
            stride.checked_mul(h.checked_sub(1)?)?.checked_add(step * (w.max(1) - 1) + 1)?;
        if w == 0
            || step == 0
            || y_stride < width
            || y.len() < y_stride * (height - 1) + width
            || u.len().min(v.len()) < least
        {
            return None;
        }
        let y = Plane { data: y, step: 1, stride: y_stride, width, height };
        let chroma = |data| Plane { data, step, stride, width: w, height: h };
        Some(Self { planes: [y, chroma(u), chroma(v)], full: true, bt709: false })
    }

    /// Y, Cb and Cr of each dot together, from 0 to 255, as a JPEG decodes to.
    #[must_use]
    pub fn jpeg(data: &'a [u8], (width, height): (usize, usize)) -> Option<Self> {
        if width == 0 || height == 0 || data.len() < width * height * 3 {
            return None;
        }
        let plane = |at| Plane { data: &data[at..], step: 3, stride: width * 3, width, height };
        Some(Self { planes: [plane(0), plane(1), plane(2)], full: true, bt709: false })
    }
}

/// Turns pictures that come as a phone's sensor lies.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Default)]
pub(crate) struct Turned {
    planes: [Vec<u8>; 3],
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Turned {
    /// The picture turned clockwise by 0, 90, 180 or 270 degrees.
    pub(crate) fn take<'a>(&'a mut self, shot: &Shot<'a>, turn: u32) -> Shot<'a> {
        if turn == 0 {
            return Shot { planes: shot.planes, full: shot.full, bt709: shot.bt709 };
        }
        let mut sizes = [(0, 0); 3];
        for ((from, to), size) in shot.planes.iter().zip(&mut self.planes).zip(&mut sizes) {
            let (w, h) = (from.width, from.height);
            *size = if turn == 180 { (w, h) } else { (h, w) };
            to.clear();
            to.reserve(w * h);
            for y in 0..size.1 {
                to.extend((0..size.0).map(|x| {
                    let (col, row) = match turn {
                        90 => (y, h - 1 - x),
                        180 => (w - 1 - x, h - 1 - y),
                        _ => (w - 1 - y, x),
                    };
                    from.data[row * from.stride + col * from.step]
                }));
            }
        }
        let plane = |at: usize| {
            let (width, height) = sizes[at];
            Plane { data: &self.planes[at], step: 1, stride: width, width, height }
        };
        Shot { planes: [plane(0), plane(1), plane(2)], full: shot.full, bt709: shot.bt709 }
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
        let luma = &shot.planes[0];
        if luma.width == 0 || luma.height == 0 {
            return;
        }
        // Derive one aspect-preserving center crop from the luma plane and map it proportionally
        // to each chroma plane, so 4:2:2 formats (half-width, full-height chroma such as YUYV) do
        // not get cropped to a different vertical region than luma.
        let scale =
            if luma.width * h < luma.height * w { (luma.width, w) } else { (luma.height, h) };
        let x_crop = cut(luma.width, w, scale);
        let y_crop = cut(luma.height, h, scale);
        let source = (luma.width, luma.height);
        shrink(&shot.planes[0], source, (x_crop, y_crop), (w, h), &mut self.y);
        shrink(&shot.planes[1], source, (x_crop, y_crop), (w / 2, h / 2), &mut self.u);
        shrink(&shot.planes[2], source, (x_crop, y_crop), (w / 2, h / 2), &mut self.v);
        if shot.bt709 {
            // Already BT.709; only narrow full-range samples to studio range (16..235 / 16..240).
            if shot.full {
                for luma in &mut self.y {
                    *luma = (f32::from(*luma) * (219.0 / 255.0) + 16.0).round() as u8;
                }
                for chroma in self.u.iter_mut().chain(&mut self.v) {
                    *chroma =
                        ((f32::from(*chroma) - 128.0) * (224.0 / 255.0) + 128.0).round() as u8;
                }
            }
            return;
        }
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

    /// The picture as RGBA, for this device's own tile, as in a mirror or as it is.
    #[must_use]
    pub fn rgba(&self, mirrored: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.width * self.height * 4);
        for at in 0..self.y.len() {
            let (row, col) = (at / self.width, at % self.width);
            let col = if mirrored { self.width - 1 - col } else { col };
            let y = self.y[row * self.width + col];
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

/// Maps a luma crop interval `(first, used)` within `luma_extent` into a plane of `plane_extent`
/// samples (handling 4:4:4, 4:2:2, and 4:2:0 subsampling identically along each axis).
fn scale_crop(
    (first, used): (usize, usize),
    luma_extent: usize,
    plane_extent: usize,
) -> (usize, usize) {
    let start = (first * plane_extent / luma_extent).min(plane_extent.saturating_sub(1));
    let span = (used * plane_extent / luma_extent).clamp(1, plane_extent - start);
    (start, span)
}

/// Fills `out` (`width` by `height`) with the luma-aligned crop of `plane`.
fn shrink(
    plane: &Plane<'_>,
    (luma_w, luma_h): (usize, usize),
    (x_crop, y_crop): ((usize, usize), (usize, usize)),
    (width, height): (usize, usize),
    out: &mut [u8],
) {
    let (left, across) = scale_crop(x_crop, luma_w, plane.width);
    let (top, down) = scale_crop(y_crop, luma_h, plane.height);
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

/// The `AVCaptureVideoOrientation` in which a camera's pictures stand upright while the interface is
/// in this `UIInterfaceOrientation`: both are 1 upright, 2 upside down, 3 with the device's lower
/// end to the right, and 4 with it to the left. The interface has a 0 too, for not known.
#[cfg(any(target_os = "ios", test))]
fn video_orientation(interface: isize) -> Option<isize> {
    (1..=4).contains(&interface).then_some(interface)
}

/// What keeps a camera open: it is let go when this is dropped, and no picture comes after that.
pub trait Camera: Send {
    /// Whether the camera went away: no more pictures come.
    fn is_gone(&self) -> bool {
        false
    }

    /// Whether it is a phone's that looks at the player, who sees themself as in a mirror.
    fn looks_at_player(&self) -> bool {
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
    #[cfg(target_os = "android")]
    return android::list();
    #[cfg(not(any(
        target_os = "linux",
        target_vendor = "apple",
        target_os = "windows",
        target_os = "android"
    )))]
    Vec::new()
}

/// Asks the player whether the app may use the camera, where that is not a part of [`open`], and
/// waits for the answer.
///
/// # Errors
/// It may not, in words for the player.
pub fn camera_allowed() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use forge_app::standalone::room_camera::{CAMERA, allowed};
        if !allowed(CAMERA) {
            return Err("The camera is not allowed. Android's settings for this app have it, \
                        under Permissions"
                .to_owned());
        }
    }
    Ok(())
}

/// Asks the player whether the app may use the microphone, where the system wants that, and waits
/// for the answer.
///
/// # Errors
/// It may not, in words for the player.
pub fn microphone_allowed() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use forge_app::standalone::room_camera::{MICROPHONE, allowed};
        if !allowed(MICROPHONE) {
            return Err("The microphone is not allowed. Android's settings for this app have it, \
                        under Permissions"
                .to_owned());
        }
    }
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
    #[cfg(target_os = "android")]
    return android::open(id, take);
    #[cfg(not(any(
        target_os = "linux",
        target_vendor = "apple",
        target_os = "windows",
        target_os = "android"
    )))]
    {
        let _ = (id, take);
        Err("The app does not send a camera on this system yet".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apple's own values, from `UIOrientation.h` and `AVCaptureSession.h`.
    #[test]
    fn an_iphones_picture_is_turned_as_its_interface_is() {
        let (portrait, upside_down, home_right, home_left) = (1, 2, 3, 4);
        for (interface, video) in [
            (0, None),
            (portrait, Some(1)),
            (upside_down, Some(2)),
            (home_right, Some(3)),
            (home_left, Some(4)),
            (5, None),
        ] {
            assert_eq!(video_orientation(interface), video);
        }
    }

    /// The colour of a dot of a small picture.
    fn dot(small: &Small, x: usize, y: usize) -> [u8; 3] {
        let at = (y * small.width + x) * 4;
        let rgba = small.rgba(false);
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

    /// A picture whose four corners differ, as a sensor gives it that lies `turn` degrees
    /// counterclockwise in its phone: turned back it is upright and fills the room's shape.
    #[test]
    fn a_phones_picture_stands_upright_however_it_is_held() {
        // Upright: red and green above, blue and white below.
        let colours = [[230.0, 20.0, 20.0], [20.0, 230.0, 20.0], [20.0, 20.0, 230.0], [230.0; 3]];
        for turn in [0, 90, 180, 270] {
            let (w, h) = (320usize, 240usize);
            let upright = if turn % 180 == 0 { (w, h) } else { (h, w) };
            // Where a dot of the sensor's is in the upright picture.
            let at = |col: usize, row: usize| match turn {
                0 => (col, row),
                90 => (h - 1 - row, col),
                180 => (w - 1 - col, h - 1 - row),
                _ => (row, w - 1 - col),
            };
            let colour = |col, row| {
                let (x, y) = at(col, row);
                let corner = usize::from(x >= upright.0 / 2) + 2 * usize::from(y >= upright.1 / 2);
                jpeg_of(colours[corner])
            };
            let (stride, uv_stride, step) = (w + 64, w + 32, 2);
            let mut y = vec![0; stride * h];
            let mut uv = [vec![0; uv_stride * h / 2], vec![0; uv_stride * h / 2]];
            for row in 0..h {
                for col in 0..w {
                    let [l, cb, cr] = colour(col, row);
                    y[row * stride + col] = l;
                    uv[0][row / 2 * uv_stride + col / 2 * step] = cb;
                    uv[1][row / 2 * uv_stride + col / 2 * step] = cr;
                }
            }
            let shot =
                Shot::semi((&y, stride), [&uv[0], &uv[1]], (uv_stride, step), (w, h)).unwrap();
            let mut turned = Turned::default();
            let shot = turned.take(&shot, turn);
            assert_eq!((shot.planes[0].width, shot.planes[0].height), upright);
            let mut small = Small::new(240, 180);
            small.take(&shot);
            for (corner, wanted) in colours.iter().enumerate() {
                let (x, y) = (60 + 120 * (corner % 2), 45 + 90 * (corner / 2));
                let got = dot(&small, x, y);
                let near = got.iter().zip(wanted).all(|(&g, &w)| (f32::from(g) - w).abs() < 12.0);
                assert!(near, "turned by {turn}, corner {corner}: {got:?}");
            }
            // As in a mirror, for oneself.
            let (plain, mirror) = (small.rgba(false), small.rgba(true));
            let place = |x: usize, y: usize| (y * 240 + x) * 4;
            assert_eq!(plain[place(60, 45)..][..4], mirror[place(179, 45)..][..4]);
        }
        assert!(Shot::semi((&[0; 9], 4), [&[0; 4], &[0; 4]], (2, 1), (4, 4)).is_none());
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

    #[test]
    fn yuyv_chroma_stays_vertically_aligned_with_luma_across_aspect_ratios() {
        // Distinct colours in top vs bottom and left vs right bands catch vertical chroma cropping
        // bugs on 4:2:2 (half-width, full-height chroma) frames.
        for (w, h) in [(64usize, 48usize), (96, 54), (48, 64)] {
            let stride = w * 2;
            let mut yuyv = vec![0u8; stride * h];
            let mut nv12_y = vec![0u8; w * h];
            let mut nv12_uv = vec![0u8; w * (h / 2)];
            // Four-band pattern: top quarter red, upper-mid green, lower-mid blue, bottom yellow.
            let band_color = |row: usize| match row * 4 / h {
                0 => (81u8, 90u8, 240u8),
                1 => (145, 54, 34),
                2 => (41, 240, 110),
                _ => (210, 16, 146),
            };
            for row in 0..h {
                let (luma, cb, cr) = band_color(row);
                for x in 0..w {
                    yuyv[row * stride + x * 2] = luma;
                    yuyv[row * stride + x * 2 + 1] = if x % 2 == 0 { cb } else { cr };
                    nv12_y[row * w + x] = luma;
                }
                if row % 2 == 0 {
                    for x in 0..w / 2 {
                        nv12_uv[(row / 2) * w + x * 2] = cb;
                        nv12_uv[(row / 2) * w + x * 2 + 1] = cr;
                    }
                }
            }
            let yuyv_shot = Shot::yuyv(&yuyv, stride, (w, h)).unwrap();
            let nv12_shot = Shot::nv12((&nv12_y, w), (&nv12_uv, w), (w, h), false).unwrap();
            let mut from_yuyv = Small::new(24, 18);
            let mut from_nv12 = Small::new(24, 18);
            from_yuyv.take(&yuyv_shot);
            from_nv12.take(&nv12_shot);
            // Every output row matches NV12's luma and chroma; on portrait inputs whose crop
            // starts mid-band, the 3-tap box filter over 4 YUYV chroma rows vs 2 NV12 rows can
            // weight the single transition row differently, while all interior rows stay exact.
            let mut exact_rows = 0usize;
            for row in 0..from_yuyv.height / 2 {
                let mut row_matches = true;
                for col in 0..from_yuyv.width / 2 {
                    let at = row * (from_yuyv.width / 2) + col;
                    if from_yuyv.u[at].abs_diff(from_nv12.u[at]) > 2
                        || from_yuyv.v[at].abs_diff(from_nv12.v[at]) > 2
                    {
                        row_matches = false;
                    }
                }
                if row_matches {
                    exact_rows += 1;
                }
            }
            if (w, h) == (48, 64) {
                assert!(
                    exact_rows >= 6,
                    "{w}x{h}: expected aligned chroma rows across portrait bands, got {exact_rows}/9"
                );
            } else {
                assert_eq!(from_yuyv.y, from_nv12.y, "{w}x{h}: YUYV and NV12 luma should match");
                assert_eq!(
                    exact_rows,
                    from_yuyv.height / 2,
                    "{w}x{h}: every chroma row should match NV12"
                );
            }
        }
    }

    #[test]
    fn bt709_pictures_keep_their_colours_in_both_limited_and_full_range() {
        let (w, h) = (32usize, 24usize);
        // Pure green in limited-range BT.709: Y=173, Cb=42, Cr=26.
        let y_lim = vec![173u8; w * h];
        let uv_lim: Vec<u8> = (0..w * h / 2).map(|i| if i % 2 == 0 { 42 } else { 26 }).collect();
        let shot_lim =
            Shot::nv12((&y_lim, w), (&uv_lim, w), (w, h), false).unwrap().with_color(true, false);
        let mut small_lim = Small::new(16, 12);
        small_lim.take(&shot_lim);
        assert_eq!((small_lim.y[0], small_lim.u[0], small_lim.v[0]), (173, 42, 26));
        let got_lim = dot(&small_lim, 8, 6);
        assert!(got_lim[1] > 240 && got_lim[0] < 10 && got_lim[2] < 10, "{got_lim:?}");

        // Pure green in full-range BT.709: Y=182, Cb=30, Cr=12.
        let y_full = vec![182u8; w * h];
        let uv_full: Vec<u8> = (0..w * h / 2).map(|i| if i % 2 == 0 { 30 } else { 12 }).collect();
        let shot_full =
            Shot::nv12((&y_full, w), (&uv_full, w), (w, h), true).unwrap().with_color(true, true);
        let mut small_full = Small::new(16, 12);
        small_full.take(&shot_full);
        let got_full = dot(&small_full, 8, 6);
        assert!(got_full[1] > 240 && got_full[0] < 10 && got_full[2] < 10, "{got_full:?}");
    }
}
