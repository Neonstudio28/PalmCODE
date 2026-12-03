//! Colour emoji as textures. egui's own fonts have no colour emoji, so on
//! macOS each one is drawn once with the system's Apple Color Emoji font
//! (through Core Text, into a bitmap), trimmed to its ink and kept for the
//! session. Elsewhere it falls back to egui's monochrome emoji font.

use std::collections::HashMap;
use std::sync::Mutex;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use once_cell::sync::Lazy;

/// Side of the rasterised emoji, in pixels: crisp at 40 pt on a Retina
/// screen, even scaled up on hover.
const RASTER: usize = 128;

static CACHE: Lazy<Mutex<HashMap<String, Option<egui::TextureHandle>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// The texture for `emoji`, drawn on first use. `None` when it could not be
/// drawn (then callers paint the character as text).
pub fn texture(ctx: &egui::Context, emoji: &str) -> Option<egui::TextureHandle> {
    let mut cache = CACHE.lock().ok()?;
    if let Some(slot) = cache.get(emoji) {
        return slot.clone();
    }
    let handle = rasterize(emoji, RASTER).map(|image| {
        let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
        ctx.load_texture(format!("palm-emoji-{emoji}"), image, options)
    });
    cache.insert(emoji.to_string(), handle.clone());
    handle
}

/// Paint `emoji` centred at `center`, `size` points across, turned by
/// `angle` radians and faded to `opacity`.
pub fn paint(painter: &egui::Painter, emoji: &str, center: Pos2, size: f32, angle: f32, opacity: f32) {
    if opacity <= 0.0 || size <= 0.0 {
        return;
    }
    let tint = Color32::WHITE.gamma_multiply(opacity.clamp(0.0, 1.0));
    match texture(painter.ctx(), emoji) {
        Some(texture) => {
            let rect = Rect::from_center_size(center, Vec2::splat(size));
            let mut mesh = egui::Mesh::with_texture(texture.id());
            mesh.add_rect_with_uv(rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
            if angle != 0.0 {
                mesh.rotate(egui::emath::Rot2::from_angle(angle), center);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        None => {
            painter.text(center, egui::Align2::CENTER_CENTER, emoji, egui::FontId::proportional(size * 0.8), tint);
        }
    }
}

#[cfg(target_os = "macos")]
fn rasterize(emoji: &str, px: usize) -> Option<egui::ColorImage> {
    mac::draw(emoji, px).map(|(w, h, data)| egui::ColorImage::from_rgba_premultiplied([w, h], &data))
}

#[cfg(not(target_os = "macos"))]
fn rasterize(_emoji: &str, _px: usize) -> Option<egui::ColorImage> {
    None
}

/// Trim a premultiplied RGBA canvas to its ink and centre that in a square
/// `px` across. Returns the new (width, height, pixels).
fn trim_to_square(canvas: &[u8], side: usize, px: usize) -> Option<(usize, usize, Vec<u8>)> {
    let (mut x0, mut y0, mut x1, mut y1) = (side, side, 0usize, 0usize);
    for y in 0..side {
        for x in 0..side {
            if canvas[(y * side + x) * 4 + 3] > 2 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let span = w.max(h);
    // Nearest-neighbour would alias; average the source box for each pixel.
    let scale = span as f32 / px as f32;
    let (ox, oy) = (x0 as f32 - (span - w) as f32 / 2.0, y0 as f32 - (span - h) as f32 / 2.0);
    let mut out = vec![0u8; px * px * 4];
    for ty in 0..px {
        for tx in 0..px {
            let sx0 = ox + tx as f32 * scale;
            let sy0 = oy + ty as f32 * scale;
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            let steps = scale.ceil().max(1.0) as usize;
            for j in 0..steps {
                for i in 0..steps {
                    let sx = (sx0 + (i as f32 + 0.5) * scale / steps as f32).floor() as isize;
                    let sy = (sy0 + (j as f32 + 0.5) * scale / steps as f32).floor() as isize;
                    n += 1;
                    if sx < 0 || sy < 0 || sx as usize >= side || sy as usize >= side {
                        continue;
                    }
                    let k = (sy as usize * side + sx as usize) * 4;
                    for c in 0..4 {
                        acc[c] += canvas[k + c] as u32;
                    }
                }
            }
            let k = (ty * px + tx) * 4;
            for c in 0..4 {
                out[k + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    Some((px, px, out))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    const UTF8: u32 = 0x0800_0100;
    /// kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big: R, G, B, A bytes.
    const RGBA: u32 = 1 | (4 << 12);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithBytes(alloc: *const c_void, bytes: *const u8, len: isize, encoding: u32, external: u8) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
        fn CGColorSpaceRelease(space: *mut c_void);
        fn CGBitmapContextCreate(data: *mut c_void, width: usize, height: usize, bits: usize, row: usize, space: *mut c_void, info: u32) -> *mut c_void;
        fn CGContextRelease(context: *mut c_void);
    }

    #[link(name = "CoreText", kind = "framework")]
    extern "C" {
        fn CTFontCreateWithName(name: *const c_void, size: f64, matrix: *const c_void) -> *const c_void;
        fn CTFontGetGlyphsForCharacters(font: *const c_void, characters: *const u16, glyphs: *mut u16, count: isize) -> bool;
        fn CTFontDrawGlyphs(font: *const c_void, glyphs: *const u16, positions: *const CGPoint, count: usize, context: *mut c_void);
    }

    /// Draw a single-code-point emoji with Apple Color Emoji and return it
    /// trimmed and centred in a `px` square, premultiplied RGBA.
    pub fn draw(emoji: &str, px: usize) -> Option<(usize, usize, Vec<u8>)> {
        let units: Vec<u16> = emoji.encode_utf16().collect();
        if units.is_empty() || units.len() > 8 {
            return None;
        }
        // Draw at twice the target so trimming and averaging stay sharp.
        let font_size = px as f64 * 1.6;
        let side = (font_size * 1.6).ceil() as usize;
        let mut canvas = vec![0u8; side * side * 4];
        unsafe {
            let name = b"AppleColorEmoji";
            let cf_name = CFStringCreateWithBytes(std::ptr::null(), name.as_ptr(), name.len() as isize, UTF8, 0);
            if cf_name.is_null() {
                return None;
            }
            let font = CTFontCreateWithName(cf_name, font_size, std::ptr::null());
            CFRelease(cf_name);
            if font.is_null() {
                return None;
            }
            let mut glyphs = vec![0u16; units.len()];
            let found = CTFontGetGlyphsForCharacters(font, units.as_ptr(), glyphs.as_mut_ptr(), units.len() as isize);
            // A surrogate pair maps to one glyph followed by a zero.
            let glyphs: Vec<u16> = glyphs.into_iter().filter(|g| *g != 0).collect();
            if !found || glyphs.len() != 1 {
                CFRelease(font);
                return None;
            }
            let space = CGColorSpaceCreateDeviceRGB();
            let context = CGBitmapContextCreate(canvas.as_mut_ptr() as *mut c_void, side, side, 8, side * 4, space, RGBA);
            CGColorSpaceRelease(space);
            if context.is_null() {
                CFRelease(font);
                return None;
            }
            // Baseline a little above the bottom; the glyph's ink is found below.
            let origin = CGPoint { x: font_size * 0.15, y: font_size * 0.3 };
            CTFontDrawGlyphs(font, glyphs.as_ptr(), &origin, 1, context);
            CGContextRelease(context);
            CFRelease(font);
        }
        super::trim_to_square(&canvas, side, px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_centres_the_ink_in_a_square() {
        let side = 8;
        let mut canvas = vec![0u8; side * side * 4];
        // A 2×4 opaque block at (1, 2).
        for y in 2..6 {
            for x in 1..3 {
                let k = (y * side + x) * 4;
                canvas[k..k + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let (w, h, out) = trim_to_square(&canvas, side, 4).unwrap();
        assert_eq!((w, h), (4, 4));
        // Tall ink: full height, centred horizontally with clear sides.
        assert_eq!(out[(0 * 4 + 0) * 4 + 3], 0);
        assert_eq!(out[(1 * 4 + 1) * 4 + 3], 255);
        assert_eq!(out[(1 * 4 + 2) * 4 + 3], 255);
        assert_eq!(out[(1 * 4 + 3) * 4 + 3], 0);
    }

    #[test]
    fn nothing_drawn_means_no_image() {
        assert!(trim_to_square(&vec![0u8; 4 * 4 * 4], 4, 4).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apple_emoji_draw_in_colour() {
        for emoji in ["🤩", "👍", "🥲", "👎", "😣"] {
            let (w, h, data) = mac::draw(emoji, 64).expect(emoji);
            assert_eq!((w, h), (64, 64));
            // Colour, not a monochrome mask: some pixel has unequal channels.
            assert!(data.chunks(4).any(|p| p[3] > 200 && (p[0] as i32 - p[2] as i32).abs() > 40), "{emoji} has no colour");
        }
    }
}
