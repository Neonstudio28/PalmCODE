//! Render a monochrome SVG mark to a square PNG, for build-time artwork.
//!
//!     cargo run --release --example render_svg -- <in.svg> <out.png> <pixels>
//!
//! The mark is drawn black on transparent, scaled to fit, so the caller can
//! use its alpha as a mask (assets/macos/dmg/make_background.py does).

use resvg::{tiny_skia, usvg};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, output, px] = args.as_slice() else {
        eprintln!("usage: render_svg <in.svg> <out.png> <pixels>");
        std::process::exit(2);
    };
    let px: u32 = px.parse().expect("pixels");
    let source = std::fs::read_to_string(input).expect("read svg");
    let svg = source.replace("currentColor", "#000000").replace("=\"1em\"", "=\"24\"");
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("parse svg");
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("pixmap");
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height()).max(1.0);
    let dx = (px as f32 - size.width() * scale) / 2.0;
    let dy = (px as f32 - size.height() * scale) / 2.0;
    resvg::render(&tree, tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy), &mut pixmap.as_mut());
    let mut out = image::RgbaImage::new(px, px);
    for (i, p) in pixmap.pixels().iter().enumerate() {
        let c = p.demultiply();
        out.put_pixel(i as u32 % px, i as u32 / px, image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]));
    }
    out.save(output).expect("write png");
}
