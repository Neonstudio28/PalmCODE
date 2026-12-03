//! Palm's signature light streak for Palm IDE's empty editor.
//!
//!     cargo run --release --example palm_ide_wallpaper -- <out-dir>
//!
//! Writes palm-wallpaper-light.png and palm-wallpaper-dark.png, drawn by the
//! same code as Palm's own home screen (`theme::wallpaper_image`).

fn main() {
    let out = std::env::args().nth(1).expect("usage: palm_ide_wallpaper <out-dir>");
    std::fs::create_dir_all(&out).expect("out dir");
    // Squarer than a screen: the empty editor sits between two side bars, so
    // it is usually taller for its width than Palm's home screen.
    let (w, h) = (1400, 1200);
    for (name, dark) in [("light", false), ("dark", true)] {
        let img = palm::theme::wallpaper_image(w, h, dark, 0);
        let mut rgba = image::RgbaImage::new(w as u32, h as u32);
        for (i, px) in img.pixels.iter().enumerate() {
            let [r, g, b, a] = px.to_srgba_unmultiplied();
            rgba.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba([r, g, b, a]));
        }
        let path = std::path::Path::new(&out).join(format!("palm-wallpaper-{name}.png"));
        rgba.save(&path).expect("write png");
        println!("{}", path.display());
    }
}
