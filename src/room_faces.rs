//! **The cameras' pictures in the room's bar**, put there without drawing the bar again.
//!
//! The bar leaves the tile of a camera open ([`crate::room_ui::RoomUi::set_live`]): what it draws
//! over it (the name, the buttons, the light around who speaks) is kept as it was drawn
//! ([`Faces::keep`]), and each new picture is scaled to the tile and laid under that
//! ([`Faces::patches`]), a few thousand dots in place of the window's millions.

use std::collections::HashMap;
use std::sync::Arc;

use forge_app::shell::Patch;

use crate::draw::Image;
use crate::room_ui::LiveTile;

/// An open tile as the bar drew it last.
struct Tile {
    member: u32,
    /// Its place in the window.
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// What lies over the picture.
    over: Vec<u8>,
    /// For each column and row, where the picture is read, in 256ths of a dot, for a picture of
    /// this size.
    columns: Vec<u32>,
    rows: Vec<u32>,
    of: (u32, u32),
    /// The whole tile, of which only a part may show.
    rect: crate::draw::Rect,
}

impl Tile {
    /// Makes the places in a picture of this size, which covers the whole tile from its middle.
    fn fit(&mut self, (w, h): (u32, u32)) {
        if self.of == (w, h) {
            return;
        }
        self.of = (w, h);
        let scale = (self.rect.w / w as f32).max(self.rect.h / h as f32);
        let places = |from: u32, len: u32, start: f32, across: f32, dots: u32| {
            (from..from + len)
                .map(|at| {
                    let from_middle = at as f32 + 0.5 - (start + across / 2.0);
                    let dot = dots as f32 / 2.0 + from_middle / scale - 0.5;
                    (dot * 256.0).clamp(0.0, (dots - 1) as f32 * 256.0) as u32
                })
                .collect()
        };
        self.columns = places(self.x, self.width, self.rect.x, self.rect.w, w);
        self.rows = places(self.y, self.height, self.rect.y, self.rect.h, h);
    }

    /// The picture under what the bar drew over it.
    fn lay(&self, face: &Image, out: &mut Vec<u8>) {
        let (pixels, w, h) = face.pixels();
        let (w, h) = (w as usize, h as usize);
        out.clear();
        out.reserve(self.over.len());
        let mut over = self.over.as_chunks::<4>().0.iter();
        for &row in &self.rows {
            let (y, down) = ((row >> 8) as usize, row & 0xff);
            let line = &pixels[y * w * 4..];
            let next = &pixels[(y + 1).min(h - 1) * w * 4..];
            for &column in &self.columns {
                let Some(top) = over.next() else { return };
                let alpha = u32::from(top[3]);
                if alpha == 255 {
                    out.extend_from_slice(top);
                    continue;
                }
                let (x, right) = ((column >> 8) as usize * 4, column & 0xff);
                let x2 = (x + 4).min((w - 1) * 4);
                for c in 0..3 {
                    let mix = |line: &[u8]| {
                        u32::from(line[x + c]) * (256 - right) + u32::from(line[x2 + c]) * right
                    };
                    let v = (mix(line) * (256 - down) + mix(next) * down) >> 16;
                    out.push(((v * (255 - alpha) + u32::from(top[c]) * alpha + 127) / 255) as u8);
                }
                out.push(255);
            }
        }
    }
}

/// Everyone's newest pictures, and the tiles they go in.
#[derive(Default)]
pub struct Faces {
    newest: HashMap<u32, Arc<Image>>,
    /// Whose picture is newer than what the window shows.
    new: Vec<u32>,
    tiles: Vec<Tile>,
    pixels: Vec<u8>,
}

impl Faces {
    /// Someone's newest picture, or that their camera is off.
    pub fn set(&mut self, member: u32, face: Option<Arc<Image>>) {
        match face {
            Some(face) => {
                self.newest.insert(member, face);
                if !self.new.contains(&member) {
                    self.new.push(member);
                }
            }
            None => drop(self.newest.remove(&member)),
        }
    }

    /// Whether there is a picture of someone's.
    #[must_use]
    pub fn has(&self, member: u32) -> bool {
        self.newest.contains_key(&member)
    }

    /// Only these people are still there.
    pub fn retain(&mut self, there: impl Fn(u32) -> bool) {
        self.newest.retain(|&id, _| there(id));
    }

    /// The bar was drawn into `pixels`, and has these tiles open.
    pub fn keep(&mut self, tiles: &[LiveTile], pixels: &[u8], (width, height): (u32, u32)) {
        self.tiles.clear();
        for tile in tiles {
            let r = tile.shown;
            let (x, y) = (r.x.round().max(0.0) as u32, r.y.round().max(0.0) as u32);
            let right = ((r.x + r.w).round().max(0.0) as u32).min(width);
            let bottom = ((r.y + r.h).round().max(0.0) as u32).min(height);
            if right <= x || bottom <= y {
                continue;
            }
            let row = (right - x) as usize * 4;
            let mut over = Vec::with_capacity(row * (bottom - y) as usize);
            for line in y..bottom {
                let at = (line as usize * width as usize + x as usize) * 4;
                over.extend_from_slice(&pixels[at..at + row]);
            }
            self.tiles.push(Tile {
                member: tile.member,
                x,
                y,
                width: right - x,
                height: bottom - y,
                over,
                columns: Vec::new(),
                rows: Vec::new(),
                of: (0, 0),
                rect: tile.rect,
            });
        }
    }

    /// Hands over the tiles whose pictures are new since the last call, or all of them.
    pub fn patches(&mut self, all: bool, put: &mut dyn FnMut(Patch<'_>)) {
        if self.new.is_empty() && !all {
            return;
        }
        for tile in &mut self.tiles {
            if !all && !self.new.contains(&tile.member) {
                continue;
            }
            let Some(face) = self.newest.get(&tile.member) else { continue };
            let size = face.dimensions();
            if size.0 == 0 || size.1 == 0 {
                continue;
            }
            tile.fit(size);
            tile.lay(face, &mut self.pixels);
            put(Patch {
                x: tile.x,
                y: tile.y,
                width: tile.width,
                height: tile.height,
                rgba: &self.pixels,
            });
        }
        self.new.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Rect;

    #[test]
    fn a_picture_covers_its_tile_under_what_the_bar_drew_there() {
        // Red on the left and blue on the right, wider than the tile.
        let (w, h) = (24u32, 12u32);
        let colour = |x: u32| if x < w / 2 { [200, 0, 0, 255] } else { [0, 0, 200, 255] };
        let image = Image::new((0..w * h).flat_map(|n| colour(n % w)).collect(), (w, h));
        let size = (100u32, 60u32);
        let mut bar = vec![9u8; (size.0 * size.1 * 4) as usize];
        let at = |x: u32, y: u32| ((y * size.0 + x) * 4) as usize;
        for y in 10..50 {
            for x in 20..60 {
                // Open, but for a half dark strip at its foot.
                let over = if y >= 45 { [0, 0, 0, 128] } else { [0; 4] };
                bar[at(x, y)..at(x, y) + 4].copy_from_slice(&over);
            }
        }
        let rect = Rect::new(20.0, 10.0, 40.0, 40.0);
        // Its right quarter is scrolled away.
        let shown = Rect::new(20.0, 10.0, 30.0, 40.0);
        let mut faces = Faces::default();
        faces.keep(&[LiveTile { member: 4, rect, shown }], &bar, size);
        faces.set(4, Some(Arc::new(image)));
        let mut put = 0;
        let mut window = bar.clone();
        faces.patches(false, &mut |patch| {
            assert_eq!((patch.x, patch.y, patch.width, patch.height), (20, 10, 30, 40));
            assert!(patch.copy_into(&mut window, size));
            put += 1;
        });
        assert_eq!(put, 1);
        assert_eq!(window[at(25, 20)..][..4], [200, 0, 0, 255]);
        assert_eq!(window[at(48, 20)..][..4], [0, 0, 200, 255]);
        assert_eq!(window[at(25, 47)..][..4], [100, 0, 0, 255]);
        assert_eq!(window[at(55, 20)..][..4], [0; 4], "what is scrolled away is left alone");
        assert_eq!(window[at(19, 20)..][..4], [9; 4]);
        // Nothing new, and nothing for a camera that is off.
        faces.patches(false, &mut |_| panic!());
        faces.set(4, None);
        faces.patches(true, &mut |_| panic!());
    }
}
