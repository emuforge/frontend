//! Draws an SVG file to a PNG file of a height, keeping its shape:
//!
//!     cargo run --release -- IN.svg OUT.png HEIGHT
//!
//! The front end's logos are drawn once, by `tools/logos.sh`, and the app has the PNG files: it
//! reads no SVG.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, height] = args.as_slice() else {
        eprintln!("usage: logos IN.svg OUT.png HEIGHT");
        return ExitCode::from(2);
    };
    match draw(input, output, height) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("logos: {input}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn draw(input: &str, output: &str, height: &str) -> Result<(), String> {
    let height: u32 = height.parse().map_err(|e| format!("the height: {e}"))?;
    let data = std::fs::read(input).map_err(|e| e.to_string())?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = height as f32 / size.height();
    let width = (size.width() * scale).round() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or("an empty size")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.save_png(output).map_err(|e| e.to_string())
}
