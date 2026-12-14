//! **Pictures from providers**: each is fetched once, read by a decoder in Rust (PNG, JPEG or
//! WebP) within limits of size, made small once (no larger than [`SMALL`] on a side, for a tile
//! or a card), and kept as a lossy WebP of [`QUALITY`] in the data folder's `pictures`. A page of
//! tiles then reads only small files.

use std::io::Cursor;
use std::path::Path;

use crate::draw::Image;

/// The most bytes of a picture that are fetched.
pub const MOST_BYTES: u64 = 8 << 20;

/// The largest side of a picture that is read; a larger one is refused before it is decoded.
pub const LARGEST: u32 = 4096;

/// The largest side of a picture's small copy: a tile is 180 pixels wide on a screen 720 high,
/// the details panel's card about 400.
pub const SMALL: u32 = 400;

/// The largest width of a cached widescreen hero banner.
pub const SMALL_HERO: u32 = 1280;

/// The largest side of a cached transparent title logo.
pub const SMALL_LOGO: u32 = 640;

/// The largest side of a cached uniform 2:3 grid poster.
pub const SMALL_GRID: u32 = 480;

/// The quality of the small copies, from 0 to 100.
pub const QUALITY: u8 = 80;

/// A picture's pixels, four bytes each, and its size.
pub type Pixels = (Vec<u8>, u32, u32);

/// **Reads a picture**, by what its bytes start with: PNG, JPEG or WebP.
///
/// # Errors
/// It is none of them, it is larger than [`LARGEST`], or it cannot be read.
pub fn decode(bytes: &[u8]) -> Result<Pixels, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        jpeg(bytes)
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        webp(bytes)
    } else {
        Err("not a PNG, JPEG or WebP picture".into())
    }
}

fn check(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 || width > LARGEST || height > LARGEST {
        return Err(format!("a picture of {width} by {height}"));
    }
    Ok(())
}

fn png(bytes: &[u8]) -> Result<Pixels, String> {
    let limits = png::Limits { bytes: (LARGEST * LARGEST * 8) as usize };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (width, height) = (reader.info().width, reader.info().height);
    check(width, height)?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    pixels.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => pixels,
        png::ColorType::Rgb => {
            pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
        }
        png::ColorType::GrayscaleAlpha => {
            pixels.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Grayscale => pixels.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("a PNG with a palette that was not expanded".into()),
    };
    Ok((rgba, info.width, info.height))
}

fn jpeg(bytes: &[u8]) -> Result<Pixels, String> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default()
        .set_max_width(LARGEST as usize)
        .set_max_height(LARGEST as usize)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(bytes, options);
    decoder.decode_headers().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("no size")?;
    check(width as u32, height as u32)?;
    let rgba = decoder.decode().map_err(|e| e.to_string())?;
    if rgba.len() != width * height * 4 {
        return Err("a JPEG of another size than it says".into());
    }
    Ok((rgba, width as u32, height as u32))
}

fn webp(bytes: &[u8]) -> Result<Pixels, String> {
    let mut decoder =
        image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    check(width, height)?;
    let mut pixels = vec![0; decoder.output_buffer_size().ok_or("too large")?];
    decoder.read_image(&mut pixels).map_err(|e| e.to_string())?;
    let rgba = if decoder.has_alpha() {
        pixels
    } else {
        pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
    };
    Ok((rgba, width, height))
}

/// **Makes a picture no larger than `most` on a side**, each pixel the average of those that it
/// covers. A smaller one stays as it is.
pub fn shrink((rgba, width, height): Pixels, most: u32) -> Pixels {
    let scale = (most as f32 / width.max(height) as f32).min(1.0);
    if scale >= 1.0 {
        return (rgba, width, height);
    }
    let even = |v: u32| if v >= 4 { v & !1 } else { v.max(1) };
    let (w, h) = (
        even(((width as f32 * scale).round() as u32).max(1)),
        even(((height as f32 * scale).round() as u32).max(1)),
    );
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let (y0, y1) = (y * height / h, ((y + 1) * height / h).max(y * height / h + 1));
        for x in 0..w {
            let (x0, x1) = (x * width / w, ((x + 1) * width / w).max(x * width / w + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1.min(height) {
                for sx in x0..x1.min(width) {
                    let at = ((sy * width + sx) * 4) as usize;
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(rgba[at + c]);
                    }
                }
            }
            let count = (y1.min(height) - y0) * (x1.min(width) - x0);
            let at = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                out[at + c] = (sum[c] / count.max(1)) as u8;
            }
        }
    }
    (out, w, h)
}

/// A picture as a lossy WebP of [`QUALITY`], without its alpha where it is opaque.
///
/// # Errors
/// It cannot be written.
pub fn encode_webp((rgba, width, height): &Pixels) -> Result<Vec<u8>, String> {
    let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let rgb: Vec<u8>;
    let (data, color) = if opaque {
        rgb = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        (&rgb[..], image_webp::ColorType::Rgb8)
    } else {
        (&rgba[..], image_webp::ColorType::Rgba8)
    };
    let mut out = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut out);
    let mut params = image_webp::EncoderParams::default();
    params.use_lossy = true;
    params.lossy_quality = QUALITY;
    encoder.set_params(params);
    encoder.encode(data, *width, *height, color).map_err(|e| e.to_string())?;
    Ok(out)
}

/// **Makes a picture's small copy** from its bytes, and keeps it in `folder` as `name`.webp.
///
/// # Errors
/// It cannot be read, or written.
pub fn keep_small(bytes: &[u8], folder: &Path, name: &str) -> Result<String, String> {
    keep_sized(bytes, folder, name, SMALL)
}

/// **Makes a picture's resized copy** capped at `max_side` pixels, and keeps it in `folder` as
/// `name`.webp (preserving alpha for transparent title logos).
///
/// # Errors
/// It cannot be read, or written.
pub fn keep_sized(
    bytes: &[u8],
    folder: &Path,
    name: &str,
    max_side: u32,
) -> Result<String, String> {
    let small = shrink(decode(bytes)?, max_side);
    let webp = encode_webp(&small)?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let file = format!("{name}.webp");
    std::fs::write(folder.join(&file), webp).map_err(|e| e.to_string())?;
    Ok(file)
}

/// A small copy that was kept, ready to be drawn.
pub fn load(file: &Path) -> Option<Image> {
    let bytes = std::fs::read(file).ok()?;
    let (rgba, width, height) = decode(&bytes).ok()?;
    Some(Image::new(rgba, (width, height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_png((rgba, width, height): &Pixels) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, *width, *height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a header");
        writer.write_image_data(rgba).expect("written");
        drop(writer);
        out
    }

    #[test]
    fn a_picture_is_made_small_and_kept_and_read_again() {
        let (width, height) = (800, 600);
        let rgba: Vec<u8> =
            (0..width * height).flat_map(|i| [(i % 256) as u8, 0, 200, 255]).collect();
        let png = encode_png(&(rgba, width, height));
        let folder = tempfile::tempdir().expect("a folder");
        let file = keep_small(&png, folder.path(), "one").expect("kept");
        let (_, w, h) =
            decode(&std::fs::read(folder.path().join(&file)).expect("read")).expect("a picture");
        assert_eq!((w, h), (SMALL, 300));
        assert!(load(&folder.path().join(file)).is_some());
    }

    #[test]
    fn what_is_no_picture_or_too_large_is_refused() {
        assert!(decode(b"<html>not found</html>").is_err());
        let huge = encode_png(&(vec![0; 4 * (LARGEST + 1) as usize], LARGEST + 1, 1));
        assert!(decode(&huge).is_err());
    }

    #[test]
    fn jpeg_and_webp_are_read() {
        // A gradient of 24 by 16, made for this test.
        let (rgba, w, h) = decode(include_bytes!("testdata/gradient.jpg")).expect("a JPEG");
        assert_eq!((w, h, rgba.len()), (24, 16, 24 * 16 * 4));
        let at = (8 * 24 + 12) * 4;
        assert!(
            rgba[at].abs_diff(120) < 12 && rgba[at + 1].abs_diff(120) < 12,
            "{:?}",
            &rgba[at..at + 4]
        );
        let rgb: Vec<u8> = (0..6 * 4).flat_map(|i| [i as u8 * 10, 50, 200]).collect();
        let mut webp = Vec::new();
        image_webp::WebPEncoder::new(&mut webp)
            .encode(&rgb, 6, 4, image_webp::ColorType::Rgb8)
            .expect("a WebP");
        let (rgba, w, h) = decode(&webp).expect("read");
        assert_eq!((w, h), (6, 4));
        assert_eq!(&rgba[4..8], [10, 50, 200, 255]);
    }

    #[test]
    fn shrinking_averages() {
        let (out, w, h) = shrink((vec![0, 0, 0, 255, 200, 100, 50, 255], 2, 1), 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(out, [100, 50, 25, 255]);
    }
}
