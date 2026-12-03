//! Real favicons for the sites a reply visited.
//!
//! Each icon is fetched from the site itself: its home page names its icons
//! (`<link rel="icon">`, the Apple touch icon), and `/favicon.ico` is the
//! fallback. No favicon service is asked, so the sites the agent visited are
//! not handed to a third party. PNG, ICO, BMP and SVG icons are decoded;
//! decoded icons are kept for the session and cached on disk for a month,
//! under ~/Library/Caches/Palm/favicons. While an icon loads, or when a site
//! has none, callers draw the site's initial instead.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui;

const SIDE: u32 = 64;
const USER_AGENT: &str = "Palm/0.1 (+https://palm.app)";
const MAX_PAGE: usize = 768 * 1024;
const MAX_ICON: usize = 1024 * 1024;
const FRESH_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

enum Slot {
    Loading,
    Decoded(egui::ColorImage),
    Ready(egui::TextureHandle),
    Missing,
}

fn cache() -> &'static Mutex<HashMap<String, Slot>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A hostname worth asking: letters, digits, dots and dashes, with a dot.
fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && !host.starts_with('.')
        && !host.ends_with('.')
}

/// The favicon for `host`, if it has arrived. The first ask starts the fetch;
/// the UI repaints when it lands.
pub fn texture(ctx: &egui::Context, host: &str) -> Option<egui::TextureHandle> {
    let host = host.trim().to_ascii_lowercase();
    if !valid_host(&host) {
        return None;
    }
    let mut map = cache().lock().ok()?;
    match map.get_mut(&host) {
        Some(Slot::Ready(texture)) => Some(texture.clone()),
        Some(slot @ Slot::Decoded(_)) => {
            let Slot::Decoded(image) = std::mem::replace(slot, Slot::Missing) else { return None };
            let texture = ctx.load_texture(format!("favicon-{host}"), image, egui::TextureOptions::LINEAR);
            *slot = Slot::Ready(texture.clone());
            Some(texture)
        }
        Some(Slot::Loading | Slot::Missing) => None,
        None => {
            map.insert(host.clone(), Slot::Loading);
            drop(map);
            spawn(ctx.clone(), host);
            None
        }
    }
}

fn spawn(ctx: egui::Context, host: String) {
    let key = host.clone();
    let started = std::thread::Builder::new().name("palm-favicon".into()).spawn(move || {
        let image = load_cached(&host).or_else(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
            let image = runtime.block_on(fetch(&host))?;
            store_cached(&host, &image);
            Some(image)
        });
        if let Ok(mut map) = cache().lock() {
            map.insert(host, image.map_or(Slot::Missing, Slot::Decoded));
        }
        ctx.request_repaint();
    });
    if started.is_err() {
        if let Ok(mut map) = cache().lock() {
            map.insert(key, Slot::Missing);
        }
    }
}

// ---- disk cache ---------------------------------------------------------------

fn cache_path(host: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Caches/Palm/favicons").join(format!("{host}.png")))
}

fn load_cached(host: &str) -> Option<egui::ColorImage> {
    let path = cache_path(host)?;
    let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
    if age > FRESH_FOR {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    decode(&bytes, false)
}

fn store_cached(host: &str, image: &egui::ColorImage) {
    let Some(path) = cache_path(host) else { return };
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let [w, h] = image.size;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for p in &image.pixels {
        rgba.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    if let Some(buffer) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
        let tmp = path.with_extension("png.part");
        if buffer.save_with_format(&tmp, image::ImageFormat::Png).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

// ---- fetching -----------------------------------------------------------------

async fn fetch(host: &str) -> Option<egui::ColorImage> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).user_agent(USER_AGENT).build().ok()?;
    let home = reqwest::Url::parse(&format!("https://{host}/")).ok()?;
    let mut candidates: Vec<Candidate> = Vec::new();
    if let Ok(resp) = client.get(home.clone()).header(reqwest::header::ACCEPT, "text/html").send().await {
        let base = resp.url().clone();
        if resp.status().is_success() {
            if let Some(page) = read(resp, MAX_PAGE, Some(b"</head>")).await {
                candidates = icon_links(&String::from_utf8_lossy(&page), &base);
            }
        }
    }
    if let Ok(fallback) = home.join("/favicon.ico") {
        if !candidates.iter().any(|c| c.href == fallback.as_str()) {
            candidates.push(Candidate { href: fallback.to_string(), score: 0 });
        }
    }
    for candidate in candidates.into_iter().take(4) {
        if let Some(image) = fetch_icon(&client, &candidate.href).await {
            return Some(image);
        }
    }
    None
}

async fn fetch_icon(client: &reqwest::Client, href: &str) -> Option<egui::ColorImage> {
    if let Some(data) = href.strip_prefix("data:") {
        let (meta, payload) = data.split_once(',')?;
        let bytes = if meta.ends_with(";base64") {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.decode(payload.trim()).ok()?
        } else {
            percent_decode(payload)
        };
        return decode(&bytes, meta.contains("svg"));
    }
    let url = reqwest::Url::parse(href).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let resp = client.get(url.clone()).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let svg = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.contains("svg")) || url.path().ends_with(".svg");
    let bytes = read(resp, MAX_ICON, None).await?;
    decode(&bytes, svg)
}

/// Read a body up to `cap` bytes, stopping early once `until` shows up.
async fn read(mut resp: reqwest::Response, cap: usize, until: Option<&[u8]>) -> Option<Vec<u8>> {
    if resp.content_length().is_some_and(|n| n as usize > cap && until.is_none()) {
        return None;
    }
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        body.extend_from_slice(&chunk);
        if let Some(marker) = until {
            let from = body.len().saturating_sub(chunk.len() + marker.len());
            if body[from..].windows(marker.len()).any(|w| w.eq_ignore_ascii_case(marker)) {
                break;
            }
        }
        if body.len() >= cap {
            if until.is_some() {
                break;
            }
            return None;
        }
    }
    (!body.is_empty()).then_some(body)
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[derive(Debug, PartialEq)]
struct Candidate {
    href: String,
    score: i32,
}

/// The icons a page's `<link>` tags name, best first: a scalable or
/// mid-sized icon, then the Apple touch icon, then any other.
fn icon_links(html: &str, base: &reqwest::Url) -> Vec<Candidate> {
    static TAG: OnceLock<regex::Regex> = OnceLock::new();
    static ATTR: OnceLock<regex::Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| regex::Regex::new(r"(?is)<link\b[^>]*>").expect("link tag pattern"));
    let attr = ATTR.get_or_init(|| regex::Regex::new(r#"(?is)([a-z][a-z0-9_:-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).expect("attribute pattern"));
    let mut out: Vec<Candidate> = Vec::new();
    for m in tag.find_iter(html) {
        let mut rel = String::new();
        let mut href = String::new();
        let mut sizes = String::new();
        let mut kind = String::new();
        for cap in attr.captures_iter(m.as_str()) {
            let value = cap.get(2).or_else(|| cap.get(3)).or_else(|| cap.get(4)).map_or("", |v| v.as_str()).trim().to_string();
            match cap[1].to_ascii_lowercase().as_str() {
                "rel" => rel = value.to_ascii_lowercase(),
                "href" => href = value,
                "sizes" => sizes = value.to_ascii_lowercase(),
                "type" => kind = value.to_ascii_lowercase(),
                _ => {}
            }
        }
        let rels: Vec<&str> = rel.split_whitespace().collect();
        let touch = rels.iter().any(|r| r.starts_with("apple-touch-icon"));
        if href.is_empty() || !(rels.contains(&"icon") || touch) {
            continue;
        }
        let href = href.replace("&amp;", "&");
        let svg = kind.contains("svg") || href.split(['?', '#']).next().is_some_and(|p| p.to_ascii_lowercase().ends_with(".svg"));
        let largest = sizes.split_whitespace().filter_map(|s| s.split(['x', 'X']).next()?.parse::<i32>().ok()).max();
        let score = if svg || sizes.contains("any") {
            90
        } else if touch {
            70
        } else {
            match largest {
                Some(n) if (32..=256).contains(&n) => 80 + n.min(192) / 16,
                Some(n) if n > 256 => 75,
                Some(n) => 40 + n / 4,
                None => 60,
            }
        };
        let resolved = if href.starts_with("data:") { Some(href) } else { base.join(&href).ok().map(|u| u.to_string()) };
        if let Some(href) = resolved {
            if !out.iter().any(|c| c.href == href) {
                out.push(Candidate { href, score });
            }
        }
    }
    out.sort_by(|a, b| b.score.cmp(&a.score));
    out
}

// ---- decoding -----------------------------------------------------------------

/// PNG, ICO and BMP through `image`, SVG through resvg; scaled to fit 64 px.
fn decode(bytes: &[u8], svg: bool) -> Option<egui::ColorImage> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).trim_start_matches('\u{feff}').trim_start().to_ascii_lowercase();
    if svg || head.starts_with("<svg") || head.starts_with("<?xml") {
        return decode_svg(bytes);
    }
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let image = if w > SIDE || h > SIDE {
        let k = SIDE as f32 / w.max(h) as f32;
        image::imageops::resize(&image, ((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let (w, h) = image.dimensions();
    Some(egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], image.as_raw()))
}

fn decode_svg(bytes: &[u8]) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let k = SIDE as f32 / size.width().max(size.height()).max(1.0);
    let (w, h) = (((size.width() * k).round() as u32).max(1), ((size.height() * k).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixmap.data()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_icons_are_ranked_and_resolved() {
        let base = reqwest::Url::parse("https://example.org/docs/").expect("url");
        let html = r#"<head>
            <link rel="stylesheet" href="/a.css">
            <link rel="shortcut icon" href="/favicon.ico">
            <link rel="icon" type="image/png" sizes="16x16" href="icons/16.png">
            <link href='https://cdn.example.org/icon-96.png' rel='icon' sizes='96x96'>
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="mask-icon" href="/mask.svg">
            <link rel="icon" href="/logo.svg?v=2">
        </head>"#;
        let found: Vec<String> = icon_links(html, &base).into_iter().map(|c| c.href).collect();
        assert_eq!(found, vec![
            "https://example.org/logo.svg?v=2",
            "https://cdn.example.org/icon-96.png",
            "https://example.org/touch.png",
            "https://example.org/favicon.ico",
            "https://example.org/docs/icons/16.png",
        ]);
    }

    #[test]
    fn only_real_hostnames_are_asked() {
        assert!(valid_host("docs.rs"));
        assert!(valid_host("developer.mozilla.org"));
        assert!(!valid_host("localhost"));
        assert!(!valid_host("evil.com/../x"));
        assert!(!valid_host(""));
    }

    #[test]
    fn png_and_svg_icons_decode_to_at_most_64_px() {
        let mut png = Vec::new();
        let source = image::RgbaImage::from_pixel(128, 128, image::Rgba([255, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(source).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).expect("encode");
        let decoded = decode(&png, false).expect("png decodes");
        assert_eq!(decoded.size, [64, 64]);
        assert_eq!(decoded.pixels[0], egui::Color32::from_rgb(255, 0, 0));

        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#00ff00"/></svg>"##;
        let decoded = decode(svg, false).expect("svg decodes");
        assert_eq!(decoded.size, [64, 64]);
        assert_eq!(decoded.pixels[64 * 32 + 32], egui::Color32::from_rgb(0, 255, 0));
    }

    #[test]
    fn data_urls_decode_without_a_request() {
        assert_eq!(percent_decode("%3Csvg%3E"), b"<svg>".to_vec());
    }
}
