//! **The stream's stats overlay in the app**, drawn as the page draws its own (emuserver's
//! `web/mango-hud.js`): Compact, one row of frames, round trip and bitrate; Detailed, the server's
//! GPU and CPU, the codec, the network, the decode and a frame time graph.

use std::collections::VecDeque;

use crate::draw::{Canvas, Face, Rect, Rgba, Text};

/// Frame times the graph holds.
pub const SAMPLES: usize = 120;

/// What the overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Nothing.
    #[default]
    Off,
    /// One row.
    Compact,
    /// Every figure and the graph.
    Detailed,
}

impl Mode {
    /// The mode a setting's value names (`Off`, `Compact`, `Detailed`).
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "Compact" => Self::Compact,
            "Detailed" => Self::Detailed,
            _ => Self::Off,
        }
    }

    /// The setting's value.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Compact => "Compact",
            Self::Detailed => "Detailed",
        }
    }

    /// The next one, as the hotkey cycles them.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Compact,
            Self::Compact => Self::Detailed,
            Self::Detailed => Self::Off,
        }
    }
}

/// The figures the overlay shows; `None` is drawn as `--`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    /// Pictures shown a second.
    pub fps: Option<f64>,
    /// Megabits a second received.
    pub mbps: Option<f64>,
    /// The round trip to the game, in milliseconds.
    pub rtt_ms: Option<f64>,
    /// The last picture's decode, in milliseconds.
    pub decode_ms: Option<f64>,
    /// What decodes the stream on this side (`VAAPI`, `VideoToolbox`, `openh264`); empty before a
    /// picture.
    pub decoder: &'static str,
    /// The server's GPU, in percent.
    pub gpu: Option<f64>,
    /// The server's CPU, in percent.
    pub cpu: Option<f64>,
    /// The server's memory in use, in bytes.
    pub mem_used: Option<u64>,
    /// The encoder's name, as the server gives it.
    pub encoder: String,
    /// Whether the encoder runs on the GPU.
    pub hardware: bool,
    /// Whether frames reach the encoder without a copy.
    pub zero_copy: bool,
}

impl Readings {
    /// The codec's short name, from the encoder's.
    #[must_use]
    pub fn codec(&self) -> &'static str {
        let raw = self.encoder.to_ascii_lowercase();
        if raw.contains("265") || raw.contains("hevc") {
            "H265"
        } else if raw.contains("vp9") {
            "VP9"
        } else if raw.contains("av1") {
            "AV1"
        } else {
            "H264"
        }
    }

    /// Where the server encodes: `CPU`, or the GPU's encoder (`VAAPI`, `NVENC`, `GPU`), with
    /// ` 0C` when frames reach it without a copy.
    #[must_use]
    pub fn gpu_tag(&self) -> String {
        if !self.hardware {
            return "CPU".to_owned();
        }
        let encoder = self.encoder.to_ascii_uppercase();
        let short = if encoder.contains("VAAPI") {
            "VAAPI"
        } else if encoder.contains("NVENC") {
            "NVENC"
        } else {
            "GPU"
        };
        if self.zero_copy { format!("{short} 0C") } else { short.to_owned() }
    }
}

const WHITE: Rgba = Rgba(255, 255, 255, 255);
const DIM: Rgba = Rgba(0xe2, 0xe8, 0xf0, 255);
const GREEN: Rgba = Rgba(0x2e, 0xcc, 0x71, 255);
const BLUE: Rgba = Rgba(0x38, 0xbd, 0xf8, 255);
const RED: Rgba = Rgba(0xef, 0x53, 0x50, 255);
const AMBER: Rgba = Rgba(0xfa, 0xcc, 0x15, 255);
const TRACE: Rgba = Rgba(0x00, 0xff, 0x41, 255);
const SHADOW: Rgba = Rgba(0, 0, 0, 255);

/// The decode's time, after what decodes where that is known: `VAAPI 2.97 ms`.
fn decode(r: &Readings) -> String {
    let time = r.decode_ms.map_or_else(|| "-- ms".to_owned(), |d| format!("{d:.2} ms"));
    if r.decoder.is_empty() { time } else { format!("{} {time}", r.decoder) }
}

fn figure(value: Option<f64>, places: usize) -> String {
    value.map_or_else(|| "--".to_owned(), |v| format!("{v:.places$}"))
}

/// The overlay, at `(x, y)` from the top left, `scale` pixels to the page's pixel. Returns the
/// height it took.
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    mode: Mode,
    readings: &Readings,
    frametimes: &VecDeque<f32>,
    (x, y): (f32, f32),
    scale: f32,
) -> f32 {
    let mut hud = Hud { canvas, text, s: scale };
    match mode {
        Mode::Off => 0.0,
        Mode::Compact => hud.compact(readings, (x, y)),
        Mode::Detailed => hud.detailed(readings, frametimes, (x, y)),
    }
}

struct Hud<'c, 'a, 't> {
    canvas: &'c mut Canvas<'a>,
    text: &'t mut Text,
    s: f32,
}

impl Hud<'_, '_, '_> {
    fn width(&self, words: &str, size: f32) -> f32 {
        self.text.width(words, size * self.s, Face::MonoBold)
    }

    /// Words with the page's outline: black around, then the colour. `y` is the baseline.
    fn say(&mut self, (x, y): (f32, f32), words: &str, size: f32, colour: Rgba) -> f32 {
        let (s, px) = (self.s, size * self.s);
        for (dx, dy) in [(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (0.0, 2.0)] {
            self.text.draw(
                self.canvas,
                (x + dx * s, y + dy * s),
                words,
                px,
                Face::MonoBold,
                SHADOW,
            );
        }
        self.text.draw(self.canvas, (x, y), words, px, Face::MonoBold, colour)
    }

    /// A value and its small raised unit, ending at `right`.
    fn value_unit(&mut self, right: f32, y: f32, value: &str, unit: &str) {
        let s = self.s;
        let width = self.width(value, 20.0) + 2.0 * s + self.width(unit, 11.0);
        let x = right - width;
        let after = self.say((x, y), value, 20.0, WHITE);
        self.say((x + after + 2.0 * s, y - 7.0 * s), unit, 11.0, DIM);
    }

    fn compact(&mut self, r: &Readings, (x, y): (f32, f32)) -> f32 {
        let s = self.s;
        let items = [
            (figure(r.fps.map(f64::round), 0), "FPS", RED),
            (figure(r.rtt_ms, 1), "ms", AMBER),
            (figure(r.mbps, 1), "Mbps", GREEN),
        ];
        let mut width = 16.0 * s;
        for (at, (value, unit, _)) in items.iter().enumerate() {
            width += self.width(value, 13.0) + 1.0 * s + self.width(unit, 10.0);
            if at > 0 {
                width += 8.0 * s + 8.0 * s;
            }
            width += 4.0 * s;
        }
        let height = 24.0 * s;
        self.canvas.rounded(Rect::new(x, y, width - 4.0 * s, height), 2.0 * s, Rgba(0, 0, 0, 148));
        let base = y + 17.0 * s;
        let mut at_x = x + 8.0 * s;
        for (at, (value, unit, colour)) in items.into_iter().enumerate() {
            if at > 0 {
                at_x += 8.0 * s + 8.0 * s;
            }
            at_x += self.say((at_x, base), &value, 13.0, WHITE) + 1.0 * s;
            at_x += self.say((at_x, base), unit, 10.0, colour) + 4.0 * s;
        }
        height
    }

    fn detailed(&mut self, r: &Readings, frametimes: &VecDeque<f32>, (x, y): (f32, f32)) -> f32 {
        let s = self.s;
        let (width, inner) = (266.0 * s, 246.0 * s);
        let left = x + 10.0 * s;
        let middle = left + 56.0 * s + 8.0 * s + 87.0 * s;
        let right = left + inner;
        let row = 22.4 * s + 2.0 * s;
        let height = (8.0 + 4.0 * 22.4 + 3.0 * 2.0 + 2.0 * (4.0 + 15.0) + 6.0 + 38.0 + 7.0) * s;
        self.canvas.rounded(Rect::new(x, y, width, height), 2.0 * s, Rgba(0, 0, 0, 143));
        let frametime = frametimes
            .back()
            .map(|&ft| f64::from(ft))
            .or_else(|| r.fps.filter(|&f| f > 0.0).map(|f| 1000.0 / f));
        let mut base = y + 8.0 * s + 17.0 * s;

        let percent = |v: Option<f64>| v.map_or_else(|| "--%".to_owned(), |v| format!("{v:.0}%"));
        let lines: [(&str, Rgba, String, String); 2] = [
            ("GPU", GREEN, percent(r.gpu), r.gpu_tag()),
            (
                "CPU",
                BLUE,
                percent(r.cpu),
                r.mem_used.filter(|&m| m > 0).map_or_else(
                    || "--G".to_owned(),
                    |m| format!("{:.1}G", m as f64 / 1024f64.powi(3)),
                ),
            ),
        ];
        for (at, (label, colour, value, extra)) in lines.into_iter().enumerate() {
            self.say((left, base), label, 20.0, colour);
            let w = self.width(&value, 20.0);
            self.say((middle - w, base), &value, 20.0, WHITE);
            let (size, tint) = if at == 0 { (15.0, DIM) } else { (20.0, WHITE) };
            let w = self.width(&extra, size);
            self.say((right - w, base), &extra, size, tint);
            base += row;
        }
        self.say((left, base), r.codec(), 20.0, RED);
        self.value_unit(middle, base, &figure(r.fps.map(f64::round), 0), "FPS");
        self.value_unit(right, base, &figure(frametime, 1), "ms");
        base += row;
        self.say((left, base), "NET", 20.0, AMBER);
        self.value_unit(middle, base, &figure(r.mbps, 2), "Mbps");
        self.value_unit(right, base, &figure(r.rtt_ms, 1), "ms");

        let mut sub = base + 5.4 * s + 4.0 * s + 12.0 * s;
        for (label, value) in [
            ("Decode", decode(r)),
            ("Frametime", frametime.map_or_else(|| "-- ms".to_owned(), |f| format!("{f:.1} ms"))),
        ] {
            self.say((left, sub), label, 13.0, RED);
            let w = self.width(&value, 13.0);
            self.say((right - w, sub), &value, 13.0, WHITE);
            sub += 19.0 * s;
        }
        let graph = Rect::new(left, sub - 12.0 * s + 6.0 * s, inner, 38.0 * s);
        self.graph(graph, frametimes);
        height
    }

    /// The frame times as a line, 0 to 40 ms from the bottom, with a guide at 16.7 ms.
    fn graph(&mut self, area: Rect, frametimes: &VecDeque<f32>) {
        let s = self.s;
        let guide = area.y + area.h - (16.67 / 40.0) * area.h;
        self.canvas.fill(Rect::new(area.x, guide, area.w, 1.0 * s), Rgba(255, 255, 255, 36));
        if frametimes.len() < 2 {
            return;
        }
        let step = area.w / (SAMPLES - 1) as f32;
        let start = area.x + area.w - (frametimes.len() - 1) as f32 * step;
        let point = |at: usize, ft: f32| {
            let ft = ft.clamp(0.0, 40.0);
            (start + at as f32 * step, area.y + area.h - 2.0 * s - (ft / 40.0) * (area.h - 4.0 * s))
        };
        let thick = 1.8 * s;
        let mut last = point(0, frametimes[0]);
        for (at, &ft) in frametimes.iter().enumerate().skip(1) {
            let next = point(at, ft);
            let (dx, dy) = (next.0 - last.0, next.1 - last.1);
            let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let (px, py) = (last.0 + dx * t, last.1 + dy * t);
                self.canvas
                    .fill(Rect::new(px - thick / 2.0, py - thick / 2.0, thick, thick), TRACE);
            }
            last = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hotkey_cycles_the_modes() {
        assert_eq!(Mode::Off.next(), Mode::Compact);
        assert_eq!(Mode::Compact.next(), Mode::Detailed);
        assert_eq!(Mode::Detailed.next(), Mode::Off);
        assert_eq!(Mode::parse(Mode::Detailed.name()), Mode::Detailed);
        assert_eq!(Mode::parse("anything"), Mode::Off);
    }

    #[test]
    fn codec_and_encoder_read_as_the_page_reads_them() {
        let mut r = Readings {
            encoder: "vaapih265enc".into(),
            hardware: true,
            zero_copy: true,
            ..Readings::default()
        };
        assert_eq!(r.codec(), "H265");
        assert_eq!(r.gpu_tag(), "VAAPI 0C");
        r.hardware = false;
        assert_eq!(r.gpu_tag(), "CPU");
        r.encoder = "x264enc".into();
        assert_eq!(r.codec(), "H264");
    }

    #[test]
    fn the_decode_says_what_decodes() {
        let mut r = Readings { decode_ms: Some(2.971), ..Readings::default() };
        assert_eq!(decode(&r), "2.97 ms");
        r.decoder = "VAAPI";
        assert_eq!(decode(&r), "VAAPI 2.97 ms");
        r.decode_ms = None;
        assert_eq!(decode(&r), "VAAPI -- ms");
    }
}

#[cfg(test)]
mod picture {
    use super::*;

    #[test]
    #[ignore = "writes a picture to look at: STREAM_HUD_PICTURE=path"]
    fn draws_both_modes() {
        let Ok(path) = std::env::var("STREAM_HUD_PICTURE") else { return };
        let (w, h) = (640u32, 300u32);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for px in pixels.chunks_mut(4) {
            px.copy_from_slice(&[40, 90, 140, 255]);
        }
        let mut canvas = Canvas::new(&mut pixels, (w, h));
        let mut text = Text::new();
        let r = Readings {
            fps: Some(59.8),
            mbps: Some(4.31),
            rtt_ms: Some(0.6),
            decode_ms: Some(2.97),
            decoder: "VAAPI",
            gpu: Some(7.0),
            cpu: Some(2.0),
            mem_used: Some(6_400_000_000),
            encoder: "vah264enc".into(),
            hardware: true,
            zero_copy: true,
        };
        let ft: VecDeque<f32> = (0..120).map(|i| 16.7 + ((i * 7) % 5) as f32 - 2.0).collect();
        draw(&mut canvas, &mut text, Mode::Compact, &r, &ft, (10.0, 10.0), 1.0);
        draw(&mut canvas, &mut text, Mode::Detailed, &r, &ft, (300.0, 10.0), 1.0);
        std::fs::write(path, &pixels).unwrap();
    }
}
