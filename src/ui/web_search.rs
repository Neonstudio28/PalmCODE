//! Web research in a reply. The heading is the Text Loader from
//! opensourceui.in: an orb whose inset glows turn round it every 1.5 s
//! beside letters that pulse one after another ("Searching “query”", then
//! "Searched 6 sites"), followed by the sites' favicons, which fan out on
//! hover. Below it, a fold of source cards that open in your browser, with
//! skeletons while results are coming in and a "more" card once there are
//! more than three.
//!
//! Sources come from what the agents' web tools returned: Claude Code's
//! link list, Exa's "Title/URL" records (OpenCode), Gemini's numbered
//! sources, Markdown links and plain URLs, and the pages fetched.

use std::sync::OnceLock;

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

use crate::app::ToolStatus;
use crate::theme::{self, Theme};
use crate::ui::ai_panel::PanelTool;
use crate::ui::ai_status::paint_favicon;
use crate::ui::motion::{self, Spring, EASE_IN_OUT};

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub title: String,
    pub url: String,
}

/// The web calls of one reply, gathered for the card.
#[derive(Clone, Debug, PartialEq)]
pub struct WebActivity {
    pub query: Option<String>,
    pub sources: Vec<Source>,
    pub searching: bool,
    /// Some call was a search, not only page fetches.
    pub searched: bool,
    /// The site being read right now, when only a fetch is running.
    pub reading: Option<String>,
}

pub fn is_search(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "websearch" | "web_search" | "google_web_search")
}

pub fn is_fetch(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "webfetch" | "web_fetch" | "fetch_url")
}

pub fn is_web(name: &str) -> bool {
    is_search(name) || is_fetch(name)
}

/// What follows the tool name in a call's summary ("WebSearch rust egui").
fn argument(summary: &str) -> &str {
    summary.split_once(char::is_whitespace).map(|(_, rest)| rest.trim()).unwrap_or("")
}

pub fn collect(tools: &[PanelTool], working: bool) -> Option<WebActivity> {
    let web: Vec<&PanelTool> = tools.iter().filter(|t| is_web(&t.name)).collect();
    if web.is_empty() {
        return None;
    }
    let running = |t: &PanelTool| working && matches!(t.status, ToolStatus::Running | ToolStatus::WaitingApproval);
    let mut sources = Vec::new();
    let mut query: Option<String> = None;
    let mut live_query: Option<String> = None;
    let mut reading = None;
    for t in &web {
        let arg = argument(&t.summary);
        if is_search(&t.name) {
            if !arg.is_empty() {
                query = Some(arg.to_string());
                if running(t) {
                    live_query = Some(arg.to_string());
                }
            }
            for s in parse_sources(&t.output) {
                push(&mut sources, s);
            }
        } else if let Some(url) = first_url(arg) {
            if running(t) {
                reading = Some(site_name(&url));
            }
            push(&mut sources, Source { title: String::new(), url });
        }
    }
    let searching = web.iter().any(|t| running(t));
    let search_running = web.iter().any(|t| running(t) && is_search(&t.name));
    Some(WebActivity {
        query: live_query.or(query),
        sources,
        searching,
        searched: web.iter().any(|t| is_search(&t.name)),
        reading: if search_running { None } else { reading },
    })
}

fn push(out: &mut Vec<Source>, source: Source) {
    let url = source.url.trim().trim_end_matches(['.', ',', ';', ':', '!', '?']).to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) || out.len() >= 24 {
        return;
    }
    let key = |u: &str| u.trim_end_matches('/').to_ascii_lowercase();
    let title = clean(&source.title);
    match out.iter_mut().find(|s| key(&s.url) == key(&url)) {
        Some(existing) if existing.title.is_empty() => existing.title = title,
        Some(_) => {}
        None => out.push(Source { title, url }),
    }
}

fn clean(title: &str) -> String {
    let joined = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() > 140 {
        joined.chars().take(139).collect::<String>() + "…"
    } else {
        joined
    }
}

fn regexes() -> &'static (regex::Regex, regex::Regex, regex::Regex) {
    static RE: OnceLock<(regex::Regex, regex::Regex, regex::Regex)> = OnceLock::new();
    RE.get_or_init(|| {
        (
            regex::Regex::new(r"\[([^\]\n]{1,300})\]\((https?://[^\s)]+)\)").expect("markdown link pattern"),
            regex::Regex::new(r"(?m)^\s*\[\d+\]\s*(.+?)\s*\((https?://[^\s)]+)\)\s*$").expect("numbered source pattern"),
            regex::Regex::new(r#"https?://[^\s<>"'`\])]+"#).expect("url pattern"),
        )
    })
}

fn first_url(text: &str) -> Option<String> {
    regexes().2.find(text).map(|m| m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?']).to_string())
}

/// Every source a web tool's output names, in the order it names them.
pub fn parse_sources(text: &str) -> Vec<Source> {
    let mut out = Vec::new();
    let (markdown, numbered, bare) = regexes();
    // Claude Code: `Links: [{"title": "…", "url": "…"}, …]`.
    for line in text.lines() {
        if let Some(i) = line.find("[{") {
            if let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(line[i..].trim()) {
                for item in items {
                    if let Some(url) = item.get("url").and_then(serde_json::Value::as_str) {
                        let title = item.get("title").and_then(serde_json::Value::as_str).unwrap_or_default();
                        push(&mut out, Source { title: title.to_string(), url: url.to_string() });
                    }
                }
            }
        }
    }
    // Exa, as OpenCode reports it: "Title: …" then "URL: …".
    let mut title: Option<String> = None;
    for line in text.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        if lower.starts_with("title:") {
            title = Some(l[6..].trim().to_string());
        } else if lower.starts_with("url:") {
            if let Some(url) = first_url(&l[4..]) {
                push(&mut out, Source { title: title.take().unwrap_or_default(), url });
            }
        }
    }
    // Gemini: "[1] Title (https://…)".
    for cap in numbered.captures_iter(text) {
        push(&mut out, Source { title: cap[1].to_string(), url: cap[2].to_string() });
    }
    for cap in markdown.captures_iter(text) {
        push(&mut out, Source { title: cap[1].to_string(), url: cap[2].to_string() });
    }
    for m in bare.find_iter(text) {
        push(&mut out, Source { title: String::new(), url: m.as_str().to_string() });
    }
    out
}

/// "developer.mozilla.org" for a URL on it.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_ascii_lowercase()
}

/// The name people say: developer.mozilla.org reads as "mozilla".
pub fn site_name(url: &str) -> String {
    let host = host_of(url);
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 1 {
        parts[parts.len() - 2].to_string()
    } else {
        parts[0].to_string()
    }
}

/// A title for a page that came without one: its host and path.
fn page_title(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    path.strip_prefix("www.").unwrap_or(path).to_string()
}

fn label(web: &WebActivity) -> String {
    let n = web.sources.len();
    let sites = format!("{n} {}", if n == 1 { "site" } else { "sites" });
    if web.searching {
        if let Some(site) = &web.reading {
            format!("Reading {site}")
        } else if let Some(q) = &web.query {
            format!("Searching \u{201c}{q}\u{201d}")
        } else {
            "Searching the web".into()
        }
    } else if !web.searched {
        if n == 0 { "Read the page".into() } else { format!("Read {sites}") }
    } else if n == 0 {
        "Searched the web".into()
    } else {
        format!("Searched {sites}")
    }
}

// ---- view -------------------------------------------------------------------

const COLUMNS: usize = 4;
const STACK: usize = 4;
const SPREAD_DELAY: f32 = 0.15;
const LEAVE_DELAY: f32 = 0.15;
const CARD_H: f32 = 84.0;
const GAP: f32 = 8.0;

const SWAP: Spring = Spring::new(0.55, 0.1);
const POP: Spring = Spring::new(0.5, 0.4);
const SPREAD: Spring = Spring::new(0.35, 0.0);
const OPEN: Spring = Spring::new(0.5, 0.08);
const CARD: Spring = Spring::new(0.5, 0.1);
const STAGGER: f32 = 0.045;

struct Palette {
    surface: Color32,
    surface_hover: Color32,
    ink: Color32,
    quiet: Color32,
    bar: Color32,
    sweep: Color32,
    outline: Color32,
}

fn palette(theme: &Theme) -> Palette {
    let c = &theme.colors;
    if theme.dark {
        Palette {
            surface: theme.mix(c.panel, c.text, 0.045),
            surface_hover: theme.mix(c.panel, c.text, 0.075),
            ink: c.text,
            quiet: c.text_tertiary,
            bar: Color32::from_white_alpha(18),
            sweep: Color32::from_white_alpha(15),
            outline: Color32::from_white_alpha(20),
        }
    } else {
        Palette {
            surface: theme.mix(c.panel, c.text, 0.045),
            surface_hover: theme.mix(c.panel, Color32::WHITE, 1.0),
            ink: c.text,
            quiet: c.text_tertiary,
            bar: Color32::from_black_alpha(15),
            sweep: Color32::from_white_alpha(153),
            outline: Color32::from_black_alpha(18),
        }
    }
}

/// The lift a light card gets on hover: a hairline ring and a soft shadow.
fn lift_shadow(painter: &egui::Painter, theme: &Theme, rect: Rect, radius: u8, t: f32) {
    if theme.dark || t <= 0.0 {
        return;
    }
    let shadow = egui::epaint::Shadow { offset: [0, 1], blur: 4, spread: 0, color: Color32::from_black_alpha((20.0 * t) as u8) };
    painter.add(shadow.as_shape(rect, CornerRadius::same(radius)));
    painter.rect_stroke(rect, CornerRadius::same(radius), Stroke::new(1.0_f32, Color32::from_black_alpha((10.0 * t) as u8)), egui::StrokeKind::Outside);
}

pub fn show(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, web: &WebActivity, width: f32) {
    let ctx = ui.ctx().clone();
    let pal = palette(theme);
    let moving = theme.motion > 0.0;
    let now = ctx.input(|i| i.time);
    let width = width.min(560.0).max(200.0);
    let count = web.sources.len();

    let open_id = id.with("open");
    let open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(true);
    let expanded_id = id.with("expanded");
    let expanded = ctx.data(|d| d.get_temp::<bool>(expanded_id)).unwrap_or(false);

    // ---- measure the heading: orb, letters, favicons, chevron
    let text = label(web);
    let label_font = theme::medium(13.0);
    let stacked: Vec<&Source> = web.sources.iter().take(STACK).collect();
    let stack_hover_id = id.with("stack-hover");
    let spread = ctx.data(|d| d.get_temp::<bool>(stack_hover_id)).unwrap_or(false);
    let shift = motion::spring_to(&ctx, theme, id.with("spread"), if spread { 8.0 } else { 0.0 }, SPREAD);
    let n = stacked.len();
    let stack_w = if n == 0 { 0.0 } else { 24.0 + (n - 1) as f32 * 14.0 + shift * (n - 1) as f32 };
    let max_label = (width - ORB - ORB_GAP - 10.0 - 66.0 - 8.0 - 14.0 - 16.0).max(60.0);
    let label_g = letters_galley(ui, &text, label_font.clone(), pal.ink, max_label);
    let label_w = motion::spring_to(&ctx, theme, id.with("label-w"), label_g.size().x, SWAP);
    let row_w = ORB + ORB_GAP + label_w + if n > 0 { 10.0 + stack_w } else { 0.0 } + 8.0 + 14.0;

    // ---- the fold's height
    let cols = if width >= 480.0 { 4 } else { 2 };
    let overflow = !expanded && count >= COLUMNS;
    let shown = if overflow { COLUMNS - 1 } else { count };
    let skeletons = if web.searching && !overflow { COLUMNS.saturating_sub(count) } else { 0 };
    let more = if overflow { count - (COLUMNS - 1) } else { 0 };
    let less = expanded && count >= COLUMNS;
    let cells = shown + skeletons + usize::from(more > 0) + usize::from(less);
    let rows = cells.div_ceil(cols);
    let has_body = count > 0 || web.searching;
    let content_h = if rows == 0 { 0.0 } else { 10.0 + rows as f32 * CARD_H + (rows - 1) as f32 * GAP + 4.0 };
    let body_h = motion::spring_to(&ctx, theme, id.with("body-h"), if open && has_body { content_h } else { 0.0 }, OPEN);
    let body_alpha = ctx.animate_bool_with_time(id.with("body-a"), open && has_body, theme.anim(0.25));

    let (block, _) = ui.allocate_exact_size(Vec2::new(width, ROW_H + body_h), Sense::hover());
    let painter = ui.painter().clone();

    // ---- heading
    let row = Rect::from_min_size(block.min, Vec2::new(row_w, ROW_H));
    let resp = ui.interact(row.expand2(Vec2::new(6.0, 0.0)), id.with("pill"), Sense::click());
    let t = crate::ui::components::hover_t(ui, theme, &resp);
    let hover_bg = Rect::from_min_max(Pos2::new(row.left() - 6.0, row.top() + 2.0), Pos2::new(row.right() + 8.0, row.bottom() - 2.0));
    if t > 0.0 {
        painter.rect_filled(hover_bg, CornerRadius::same(10), theme.alpha(theme.colors.hover, (150.0 * t) as u8));
    }
    let cy = row.center().y;

    // The orb turns while the search runs, then finishes its turn and rests.
    let phase = orb_phase(&ctx, theme, id.with("orb"), web.searching);
    paint_orb(&painter, Pos2::new(row.left() + ORB / 2.0, cy), ORB / 2.0, phase, 1.0);

    // Letters: a pulse ripples across them while searching; once done
    // they come up to full strength. A new label slides in over the old.
    let lx = row.left() + ORB + ORB_GAP;
    let clip = Rect::from_min_max(Pos2::new(lx, row.top()), Pos2::new(lx + label_w + 1.0, row.bottom())).intersect(painter.clip_rect());
    let lp_painter = painter.with_clip_rect(clip);
    let (old_text, text_since) = motion::changed(&ctx, id.with("text"), &text);
    let lp = if moving { SWAP.step(text_since) } else { 1.0 };
    if moving && text_since < SWAP.duration * 1.5 {
        ctx.request_repaint();
    }
    if let Some(old) = old_text.filter(|_| lp < 1.0) {
        let g = letters_galley(ui, &old, label_font.clone(), pal.ink, max_label);
        lp_painter.galley_with_override_text_color(Pos2::new(lx, cy - g.size().y / 2.0 - 6.0 * lp), g, pal.ink.gamma_multiply(1.0 - lp));
    }
    let lpos = Pos2::new(lx, cy - label_g.size().y / 2.0 + 6.0 * (1.0 - lp));
    let start_id = id.with("loader-start");
    let started = match ctx.data(|d| d.get_temp::<f64>(start_id)) {
        Some(at) => at,
        None => {
            ctx.data_mut(|d| d.insert_temp(start_id, now));
            now
        }
    };
    let done = ctx.animate_bool_with_time(id.with("letters-done"), !web.searching || !moving, theme.anim(0.35));
    if done >= 1.0 {
        lp_painter.galley_with_override_text_color(lpos, label_g, pal.ink.gamma_multiply(lp));
    } else {
        let since = (now - started) as f32;
        let centers: Vec<f32> = label_g.rows.first().map(|r| r.glyphs.iter().map(|g| (g.pos.x + g.max_x()) / 2.0).collect()).unwrap_or_default();
        let ink = pal.ink;
        motion::paint_galley_gradient(&lp_painter, lpos, &label_g, |x| {
            // The glyph whose middle is nearest this vertex.
            let i = centers.partition_point(|c| *c < x).min(centers.len().saturating_sub(1));
            let i = if i > 0 && (x - centers[i - 1]).abs() < (centers[i] - x).abs() { i - 1 } else { i };
            let a = letter_alpha(i, since);
            ink.gamma_multiply((a + (1.0 - a) * done) * lp)
        });
        if moving {
            ctx.request_repaint();
        }
    }

    // Favicons of the sites found.
    let mut x = lx + label_w + 10.0;
    if n > 0 {
        let stack = Rect::from_min_size(Pos2::new(x, cy - 12.0), Vec2::new(stack_w, 24.0));
        let hovering = ui.rect_contains_pointer(stack);
        let active = motion::hover_intent(&ctx, id.with("stack-intent"), hovering, SPREAD_DELAY, LEAVE_DELAY);
        ctx.data_mut(|d| d.insert_temp(stack_hover_id, active));
        let plate = motion::lerp_color(theme.colors.panel, motion::lerp_color(theme.colors.panel, theme.colors.hover, 150.0 / 255.0), t);
        favicon_stack(&painter, &ctx, theme, id.with("stack"), &stacked, Pos2::new(x, cy), 20.0, shift, plate);
        x += stack_w + 8.0;
    }

    // Chevron: turns over as the fold opens.
    let turn = motion::spring_to(&ctx, theme, id.with("chevron"), if open { 1.0 } else { 0.0 }, OPEN);
    chevron(&painter, Pos2::new(x + 7.0, cy), 14.0, std::f32::consts::PI * turn, motion::lerp_color(pal.quiet, pal.ink, t));
    if crate::ui::components::pointer(resp, theme).on_hover_text(if open { "Hide sources" } else { "Show sources" }).clicked() {
        ctx.data_mut(|d| d.insert_temp(open_id, !open));
    }

    // ---- the fold of source cards
    if body_h < 0.5 {
        return;
    }
    let body = Rect::from_min_max(Pos2::new(block.left(), row.bottom()), block.max);
    let body_painter = painter.with_clip_rect(body.expand2(Vec2::new(4.0, 0.0)).intersect(painter.clip_rect()));
    let card_w = (width - (cols - 1) as f32 * GAP) / cols as f32;
    let slot = |k: usize| Pos2::new(body.left() + (k % cols) as f32 * (card_w + GAP), body.top() + 10.0 + (k / cols) as f32 * (CARD_H + GAP));
    let stagger = |i: usize| if moving { (i.saturating_sub(if expanded { COLUMNS - 1 } else { 0 })) as f32 * STAGGER } else { 0.0 };
    let mut k = 0;
    let mut toggle_expand: Option<bool> = None;

    for (i, source) in web.sources.iter().take(shown).enumerate() {
        let key = id.with(("source", &source.url));
        let at = glide(&ctx, theme, key, slot(k));
        k += 1;
        let p = motion::enter(&ctx, theme, key.with("enter"), CARD, stagger(i)) * body_alpha;
        if source_card(ui, &body_painter, theme, &pal, key, at, card_w, p, source, i + 1) {
            crate::native::open_url(&source.url);
        }
    }
    for i in 0..skeletons {
        let key = id.with(("skeleton", count + i));
        let at = slot(k);
        k += 1;
        let p = motion::enter(&ctx, theme, key, CARD, stagger(count + i)) * body_alpha;
        skeleton_card(&body_painter, &ctx, theme, &pal, key, Rect::from_min_size(at, Vec2::new(card_w, CARD_H)), p, i as f32 * 0.12);
    }
    if more > 0 {
        let key = id.with("more");
        let at = glide(&ctx, theme, key, slot(k));
        k += 1;
        let p = motion::enter(&ctx, theme, key.with("enter"), CARD, stagger(COLUMNS - 1)) * body_alpha;
        let hidden: Vec<&Source> = web.sources.iter().skip(COLUMNS - 1).collect();
        if more_card(ui, &body_painter, theme, &pal, key, Rect::from_min_size(at, Vec2::new(card_w, CARD_H)), p, &hidden) {
            toggle_expand = Some(true);
        }
    }
    if less {
        let key = id.with("less");
        let at = glide(&ctx, theme, key, slot(k));
        let p = motion::enter(&ctx, theme, key.with("enter"), CARD, stagger(count)) * body_alpha;
        if less_card(ui, &body_painter, theme, &pal, key, Rect::from_min_size(at, Vec2::new(card_w, CARD_H)), p) {
            toggle_expand = Some(false);
        }
    }
    if let Some(e) = toggle_expand {
        ctx.data_mut(|d| d.insert_temp(expanded_id, e));
    }
}

// ---- the text loader ------------------------------------------------------

const ROW_H: f32 = 36.0;
/// The orb is `size-5`, 10 px from the letters (`gap-2.5`).
const ORB: f32 = 20.0;
const ORB_GAP: f32 = 10.0;
/// `gap-px` between letters.
const LETTER_GAP: f32 = 1.0;
/// One turn of the orb.
const ORB_PERIOD: f32 = 1.5;
/// `animate-pulse` at 1.8 s, each letter 0.09 s after the one before.
const PULSE_PERIOD: f32 = 1.8;
const PULSE_STAGGER: f32 = 0.09;
/// Tailwind's pulse curve.
const PULSE_EASE: motion::Bezier = motion::Bezier(0.4, 0.0, 0.6, 1.0);
/// Letters rest at 40% and brighten as the pulse passes.
const LETTER_REST: f32 = 0.4;
const LETTER_PEAK: f32 = 0.85;

/// The default colour scheme: a deep red middle, and per keyframe the
/// inset shadows (white rim, then two glows), top layer first.
const ORB_MID: [f32; 3] = [124.0 / 255.0, 9.0 / 255.0, 17.0 / 255.0];
const ORB_KEYS: [[[u8; 3]; 2]; 3] = [[[0xff, 0x5f, 0x9f], [0x06, 0x93, 0xff]], [[0xd6, 0x0a, 0x47], [0xfb, 0xef, 0x19]], [[0xff, 0x5f, 0x9f], [0x28, 0xa9, 0xff]]];

/// The label laid out with a pixel between letters, cut with an ellipsis
/// when it does not fit `max_w`.
fn letters_galley(ui: &egui::Ui, text: &str, font: egui::FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let job = |s: &str| {
        let mut j = egui::text::LayoutJob::single_section(
            s.to_string(),
            egui::TextFormat { font_id: font.clone(), color, extra_letter_spacing: LETTER_GAP, ..Default::default() },
        );
        j.wrap.max_rows = 1;
        j
    };
    let full = ui.painter().layout_job(job(text));
    if full.size().x <= max_w {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |k: usize| format!("{}\u{2026}", chars[..k].iter().collect::<String>().trim_end());
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if ui.painter().layout_job(job(&cut(mid))).size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    ui.painter().layout_job(job(&cut(lo)))
}

/// How bright letter `i` is `since` seconds into the loader.
fn letter_alpha(i: usize, since: f32) -> f32 {
    let local = since - i as f32 * PULSE_STAGGER;
    if local < 0.0 {
        return LETTER_REST;
    }
    let p = (local / PULSE_PERIOD).fract();
    let k = if p < 0.5 { PULSE_EASE.ease(p / 0.5) } else { 1.0 - PULSE_EASE.ease((p - 0.5) / 0.5) };
    LETTER_REST + (LETTER_PEAK - LETTER_REST) * k
}

#[derive(Clone, Copy)]
struct Orb {
    phase: f32,
    time: f64,
}

/// Where the orb is in its turn (0 to 1 is one loop). It runs while
/// searching; afterwards it finishes the turn to the halfway pose (the
/// component's reduced-motion pose) and stays there.
fn orb_phase(ctx: &egui::Context, theme: &Theme, id: egui::Id, searching: bool) -> f32 {
    let now = ctx.input(|i| i.time);
    if theme.motion <= 0.0 {
        return 0.5;
    }
    let mut s = ctx.data(|d| d.get_temp::<Orb>(id)).unwrap_or(Orb { phase: if searching { 0.0 } else { 0.5 }, time: now });
    let dt = ((now - s.time) as f32).clamp(0.0, 0.1);
    s.time = now;
    if searching {
        s.phase += dt / ORB_PERIOD;
        ctx.request_repaint();
    } else {
        let rest = (s.phase - 0.5).ceil() + 0.5;
        if s.phase < rest {
            s.phase = (s.phase + dt / ORB_PERIOD).min(rest);
            ctx.request_repaint();
        }
    }
    s.phase = s.phase.rem_euclid(64.0);
    ctx.data_mut(|d| d.insert_temp(id, s));
    s.phase
}

/// The orb: a disc whose background fades in and out through deep red,
/// with inset shadows (a white rim and two coloured glows) that turn
/// round it, interpolated between the three keyframes.
fn paint_orb(painter: &egui::Painter, center: Pos2, r: f32, phase: f32, opacity: f32) {
    let p = phase.rem_euclid(1.0);
    let (a, b, u) = if p < 0.5 { (0, 1, p / 0.5) } else { (1, 2, (p - 0.5) / 0.5) };
    let bg_alpha = if p < 0.5 { u } else { 1.0 - u };
    let mix = |x: [u8; 3], y: [u8; 3]| -> [f32; 3] {
        let f = |i: usize| (x[i] as f32 + (y[i] as f32 - x[i] as f32) * u) / 255.0;
        [f(0), f(1), f(2)]
    };
    let glow1 = mix(ORB_KEYS[a][0], ORB_KEYS[b][0]);
    let glow2 = mix(ORB_KEYS[a][1], ORB_KEYS[b][1]);
    // Bottom layer first: the 4 px glow, the 3 px glow, the white rim.
    let layers = [(glow2, 4.0_f32, 4.0_f32), (glow1, 3.0, 5.0), ([1.0, 1.0, 1.0], 1.0, 1.0)];
    // The element turns from 90° through 450°; a downward offset turns with it.
    let theta = (90.0 + 360.0 * p).to_radians();
    let down = Vec2::new(-theta.sin(), theta.cos());
    let color_at = |q: Vec2, edge: f32| -> Color32 {
        let mut acc = [ORB_MID[0] * bg_alpha, ORB_MID[1] * bg_alpha, ORB_MID[2] * bg_alpha, bg_alpha];
        for (rgb, offset, blur) in layers {
            // An inset shadow shows where the element, shifted by the
            // offset and blurred, does not cover.
            let d = (q - down * offset).length() - r;
            let sigma = blur / 2.0;
            let k = 1.0 / (1.0 + (-1.702 * d / sigma).exp());
            for i in 0..3 {
                acc[i] = rgb[i] * k + acc[i] * (1.0 - k);
            }
            acc[3] = k + acc[3] * (1.0 - k);
        }
        let m = edge * opacity;
        let to = |v: f32| (v * m * 255.0).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgba_premultiplied(to(acc[0]), to(acc[1]), to(acc[2]), to(acc[3]))
    };
    let ppp = painter.ctx().pixels_per_point();
    let feather = 0.6 / ppp;
    // Rings: coarse inside, fine near the rim where the glows live.
    let mut radii: Vec<f32> = Vec::new();
    let mut rr = 0.0;
    while rr < r - 3.0 {
        radii.push(rr);
        rr += 1.0;
    }
    let mut rr = r - 3.0;
    while rr < r - feather {
        radii.push(rr.max(0.0));
        rr += 0.4;
    }
    radii.push(r - feather);
    radii.push(r + feather);
    let segs = 64usize;
    let mut mesh = egui::Mesh::default();
    for (ri, &rad) in radii.iter().enumerate() {
        let edge = if ri + 1 == radii.len() { 0.0 } else { 1.0 };
        for k in 0..segs {
            let ang = std::f32::consts::TAU * k as f32 / segs as f32;
            let q = Vec2::new(ang.cos(), ang.sin()) * rad;
            mesh.colored_vertex(center + q, color_at(q, edge));
        }
    }
    for ri in 0..radii.len() - 1 {
        let a0 = (ri * segs) as u32;
        let b0 = ((ri + 1) * segs) as u32;
        for k in 0..segs as u32 {
            let k1 = (k + 1) % segs as u32;
            mesh.add_triangle(a0 + k, b0 + k, b0 + k1);
            mesh.add_triangle(a0 + k, b0 + k1, a0 + k1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A card's slot that springs when the grid reflows around it.
fn glide(ctx: &egui::Context, theme: &Theme, key: egui::Id, to: Pos2) -> Pos2 {
    Pos2::new(motion::spring_to(ctx, theme, key.with("x"), to.x, CARD), motion::spring_to(ctx, theme, key.with("y"), to.y, CARD))
}

/// Overlapping favicons on plates of the surface colour; they fan out by
/// `shift` and pop in as they arrive. `left_center` is the stack's left edge.
#[allow(clippy::too_many_arguments)]
fn favicon_stack(painter: &egui::Painter, ctx: &egui::Context, theme: &Theme, id: egui::Id, sources: &[&Source], left_center: Pos2, size: f32, shift: f32, plate: Color32) {
    let overlap = (size * 0.3).round() + 4.0;
    let step = size + 4.0 - overlap;
    // The first sits on top, so paint from the last.
    for (i, s) in sources.iter().enumerate().rev() {
        let k = motion::enter(ctx, theme, id.with(("fav", &s.url)), POP, 0.0);
        if k <= 0.0 {
            continue;
        }
        let center = Pos2::new(left_center.x + (size + 4.0) / 2.0 + i as f32 * (step + shift), left_center.y);
        let r = (size / 2.0 + 2.0) * k;
        painter.circle_filled(center, r, plate);
        paint_favicon(painter, center, size / 2.0 * k, &s.url, k.min(1.0));
    }
}

fn chevron(painter: &egui::Painter, center: Pos2, size: f32, angle: f32, color: Color32) {
    let s = size / 24.0;
    let rot = egui::emath::Rot2::from_angle(angle);
    let map = |x: f32, y: f32| center + rot * (Vec2::new(x - 12.0, y - 12.0) * s);
    motion::round_line(painter, &[map(6.0, 9.0), map(12.0, 15.0), map(18.0, 9.0)], 2.6 * s, color);
}

fn card_hover(ui: &egui::Ui, theme: &Theme, key: egui::Id, rect: Rect) -> (egui::Response, f32) {
    let resp = ui.interact(rect, key.with("hit"), Sense::click());
    let t = crate::ui::components::hover_t(ui, theme, &resp);
    (resp, t)
}

/// A source: its title over its favicon, site and number. Returns whether
/// it was clicked.
#[allow(clippy::too_many_arguments)]
fn source_card(ui: &egui::Ui, painter: &egui::Painter, theme: &Theme, pal: &Palette, key: egui::Id, at: Pos2, w: f32, p: f32, source: &Source, index: usize) -> bool {
    let slot = Rect::from_min_size(at, Vec2::new(w, CARD_H));
    let (resp, t) = card_hover(ui, theme, key, slot);
    let lift = ui.ctx().animate_bool_with_time(key.with("lift"), resp.hovered(), theme.anim(0.2));
    let rect = slot.translate(Vec2::new(0.0, 8.0 * (1.0 - p) - 2.0 * motion::EASE.ease(lift)));
    let bg = rect.shrink(1.5 * (1.0 - p));
    lift_shadow(painter, theme, bg, 14, t * p);
    painter.rect_filled(bg, CornerRadius::same(14), motion::lerp_color(pal.surface, pal.surface_hover, t).gamma_multiply(p));

    let title = if source.title.is_empty() { page_title(&source.url) } else { source.title.clone() };
    let mut job = egui::text::LayoutJob::single_section(
        title.clone(),
        egui::TextFormat { font_id: theme::medium(12.5), color: motion::lerp_color(pal.ink.gamma_multiply(0.85), pal.ink, t).gamma_multiply(p), line_height: Some(17.0), ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: w - 20.0, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    let g = painter.layout_job(job);
    painter.galley(rect.min + Vec2::new(10.0, 10.0), g, pal.ink);

    let base = rect.bottom() - 10.0 - 8.0;
    paint_favicon(painter, Pos2::new(rect.left() + 18.0, base), 8.0, &source.url, p);
    let num = painter.layout_no_wrap(index.to_string(), theme::medium(11.0), pal.quiet.gamma_multiply(0.7 * p));
    let num_x = rect.right() - 10.0 - num.size().x;
    let site = crate::ui::components::elided(ui, &site_name(&source.url), theme::body(11.5), pal.quiet.gamma_multiply(p), (num_x - 6.0 - (rect.left() + 32.0)).max(10.0));
    painter.galley(Pos2::new(rect.left() + 32.0, base - site.size().y / 2.0), site, pal.quiet);
    painter.galley(Pos2::new(num_x, base - num.size().y / 2.0), num, pal.quiet);
    crate::ui::components::pointer(resp, theme).on_hover_text(format!("{title}\n{}", source.url)).clicked()
}

/// A placeholder for a result still on its way, with a light passing over.
#[allow(clippy::too_many_arguments)]
fn skeleton_card(painter: &egui::Painter, ctx: &egui::Context, theme: &Theme, pal: &Palette, key: egui::Id, rect: Rect, p: f32, delay: f32) {
    if p <= 0.0 {
        return;
    }
    painter.rect_filled(rect, CornerRadius::same(14), pal.surface.gamma_multiply(p));
    let inner = rect.shrink(10.0);
    let bar = |r: Rect| painter.rect_filled(r, CornerRadius::same((r.height() / 2.0) as u8), pal.bar.gamma_multiply(p));
    bar(Rect::from_min_size(Pos2::new(inner.left(), inner.top() + 2.0), Vec2::new(inner.width() * 0.88, 10.0)));
    bar(Rect::from_min_size(Pos2::new(inner.left(), inner.top() + 18.0), Vec2::new(inner.width() * 0.6, 10.0)));
    painter.circle_filled(Pos2::new(inner.left() + 7.0, inner.bottom() - 7.0), 7.0, pal.bar.gamma_multiply(p));
    bar(Rect::from_min_size(Pos2::new(inner.left() + 20.0, inner.bottom() - 11.0), Vec2::new(48.0, 8.0)));
    if theme.motion > 0.0 {
        let t = motion::mounted_for(ctx, key.with("sweep")) - delay;
        if t >= 0.0 {
            let phase = (t / 1.3).fract();
            let offset = (-1.0 + 2.0 * EASE_IN_OUT.ease(phase)) * rect.width();
            let sweep = pal.sweep.gamma_multiply(p);
            motion::rounded_gradient(painter, rect, 14.0, |fx| {
                let u = fx - offset / rect.width();
                let k = (1.0 - (u - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                sweep.gamma_multiply(k)
            });
        }
        ctx.request_repaint();
    }
}

/// "+5 more sources", with their favicons: opens the rest.
#[allow(clippy::too_many_arguments)]
fn more_card(ui: &egui::Ui, painter: &egui::Painter, theme: &Theme, pal: &Palette, key: egui::Id, slot: Rect, p: f32, hidden: &[&Source]) -> bool {
    let ctx = ui.ctx().clone();
    let (resp, t) = card_hover(ui, theme, key, slot);
    let lift = ctx.animate_bool_with_time(key.with("lift"), resp.hovered(), theme.anim(0.2));
    let rect = slot.translate(Vec2::new(0.0, 8.0 * (1.0 - p) - 2.0 * motion::EASE.ease(lift)));
    let fill = motion::lerp_color(pal.surface, pal.surface_hover, t).gamma_multiply(p);
    lift_shadow(painter, theme, rect, 14, t * p);
    painter.rect_filled(rect, CornerRadius::same(14), fill);

    let stack: Vec<&Source> = hidden.iter().take(STACK).copied().collect();
    let hover_id = key.with("spread");
    let stack_w = 24.0 + stack.len().saturating_sub(1) as f32 * 14.0;
    let hovering = ui.rect_contains_pointer(Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(stack_w, 24.0)));
    let spread = motion::hover_intent(&ctx, hover_id, hovering, SPREAD_DELAY, LEAVE_DELAY);
    let shift = motion::spring_to(&ctx, theme, key.with("shift"), if spread { 8.0 } else { 0.0 }, SPREAD);
    favicon_stack(painter, &ctx, theme, key.with("stack"), &stack, Pos2::new(rect.left() + 10.0, rect.top() + 22.0), 20.0, shift, fill);

    // The count rolls when it changes.
    let n = hidden.len();
    let ink = motion::lerp_color(pal.ink.gamma_multiply(0.85), pal.ink, t).gamma_multiply(p);
    let font = theme::medium(12.5);
    let words = painter.layout_no_wrap(format!(" more {}", if n == 1 { "source" } else { "sources" }), font.clone(), ink);
    let num = painter.layout_no_wrap(n.to_string(), font.clone(), ink);
    let base_y = rect.bottom() - 10.0 - num.size().y;
    let num_rect = Rect::from_min_size(Pos2::new(rect.left() + 10.0, base_y), num.size());
    let roll = painter.with_clip_rect(num_rect.expand2(Vec2::new(2.0, 0.0)).intersect(painter.clip_rect()));
    let (old, since) = motion::changed(&ctx, key.with("count"), &n);
    let k = if theme.motion > 0.0 { SWAP.step(since) } else { 1.0 };
    if k < 1.0 && old.is_some() {
        ctx.request_repaint();
        let g = painter.layout_no_wrap(old.unwrap_or(n).to_string(), font, ink);
        roll.galley_with_override_text_color(num_rect.min - Vec2::new(0.0, num.size().y * k), g, ink.gamma_multiply(1.0 - k));
    }
    let k = if old.is_some() { k } else { 1.0 };
    let num_w = num.size().x;
    roll.galley_with_override_text_color(num_rect.min + Vec2::new(0.0, num.size().y * (1.0 - k)), num, ink.gamma_multiply(k));
    painter.galley(Pos2::new(num_rect.left() + num_w, base_y), words, ink);
    crate::ui::components::pointer(resp, theme).on_hover_text(format!("Show {n} more {}", if n == 1 { "source" } else { "sources" })).clicked()
}

/// "Show less": folds the extra cards back away.
#[allow(clippy::too_many_arguments)]
fn less_card(ui: &egui::Ui, painter: &egui::Painter, theme: &Theme, pal: &Palette, key: egui::Id, slot: Rect, p: f32) -> bool {
    let (resp, t) = card_hover(ui, theme, key, slot);
    let rect = slot.translate(Vec2::new(0.0, 8.0 * (1.0 - p)));
    if t > 0.0 {
        painter.rect_filled(rect, CornerRadius::same(14), pal.surface.gamma_multiply(t * p));
    }
    painter.rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.0_f32, pal.outline.gamma_multiply((1.0 - t) * p)), egui::StrokeKind::Inside);
    let color = motion::lerp_color(pal.quiet, pal.ink, t).gamma_multiply(p);
    let g = painter.layout_no_wrap("Show less".into(), theme::medium(12.5), color);
    let total = 14.0 + 6.0 - 2.0 + g.size().x;
    let x = rect.center().x - total / 2.0;
    chevron(painter, Pos2::new(x + 7.0, rect.center().y - t), 14.0, std::f32::consts::PI, color);
    painter.galley(Pos2::new(x + 18.0, rect.center().y - g.size().y / 2.0), g, color);
    crate::ui::components::pointer(resp, theme).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, summary: &str, output: &str, status: ToolStatus) -> PanelTool {
        PanelTool { name: name.into(), summary: summary.into(), status, output: output.into(), expanded: false }
    }

    #[test]
    fn the_loader_runs_while_searching_and_rests_after() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, crate::theme::FontPrefs::from_settings(&crate::settings::AppearanceSettings::default()));
        let theme = Theme::resolve_with(&ctx, &crate::settings::AppearanceSettings::default(), 13.0);
        // Favicons stay as letters: no network in tests.
        let sources = vec![Source { title: "A".into(), url: "https://invalid.invalid/a".into() }];
        let mut web = WebActivity { query: Some("egui text loader".into()), sources, searching: true, searched: true, reading: None };
        let id = egui::Id::new("web");
        let mut phases = Vec::new();
        for frame in 0..40 {
            if frame == 20 {
                web.searching = false;
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                time: Some(frame as f64 / 10.0),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show(ui, &theme, id, &web, 600.0));
            });
            phases.push(ctx.data(|d| d.get_temp::<Orb>(id.with("orb"))).map(|o| o.phase));
        }
        if theme.motion > 0.0 {
            let (mid, end) = (phases[19].unwrap(), phases[39].unwrap());
            assert!(mid > 0.5, "the orb turns while searching");
            assert!((end - 0.5).rem_euclid(1.0) < 1.0e-4, "then rests at its halfway pose, not {end}");
        }
    }

    #[test]
    fn letters_ripple_from_rest() {
        assert_eq!(letter_alpha(3, 0.1), LETTER_REST);
        let peak = letter_alpha(0, PULSE_PERIOD / 2.0);
        assert!((peak - LETTER_PEAK).abs() < 1.0e-3);
        // Letter 1 peaks 0.09 s after letter 0.
        assert!((letter_alpha(1, PULSE_PERIOD / 2.0 + PULSE_STAGGER) - LETTER_PEAK).abs() < 1.0e-3);
    }

    #[test]
    fn claude_code_links_become_sources() {
        let out = "Web search results for query: \"egui shimmer\"\n\nLinks: [{\"title\":\"egui - Rust\",\"url\":\"https://docs.rs/egui\"},{\"title\":\"emilk/egui\",\"url\":\"https://github.com/emilk/egui\"}]\n\nSee https://docs.rs/egui for more.";
        let s = parse_sources(out);
        assert_eq!(s, vec![
            Source { title: "egui - Rust".into(), url: "https://docs.rs/egui".into() },
            Source { title: "emilk/egui".into(), url: "https://github.com/emilk/egui".into() },
        ]);
    }

    #[test]
    fn exa_gemini_and_markdown_sources_keep_their_titles() {
        let exa = "Title: Motion springs\nURL: https://motion.dev/docs/spring\nText: …";
        assert_eq!(parse_sources(exa), vec![Source { title: "Motion springs".into(), url: "https://motion.dev/docs/spring".into() }]);
        let gemini = "Answer [1].\n\nSources:\n[1] MDN Web Docs (https://developer.mozilla.org/en-US/docs/Web/CSS)\n";
        assert_eq!(parse_sources(gemini)[0].title, "MDN Web Docs");
        let md = "Read [the guide](https://example.org/guide).";
        assert_eq!(parse_sources(md), vec![Source { title: "the guide".into(), url: "https://example.org/guide".into() }]);
    }

    #[test]
    fn sites_read_the_way_people_say_them() {
        assert_eq!(site_name("https://developer.mozilla.org/en-US/"), "mozilla");
        assert_eq!(site_name("https://www.github.com/emilk"), "github");
        assert_eq!(host_of("https://user@docs.rs:443/egui?q=1"), "docs.rs");
        assert_eq!(page_title("https://www.docs.rs/egui/latest/"), "docs.rs/egui/latest");
    }

    #[test]
    fn a_reply_gathers_its_searches_and_fetches() {
        let tools = vec![
            tool("WebSearch", "WebSearch egui springs", "Links: [{\"title\":\"A\",\"url\":\"https://a.dev/x\"}]", ToolStatus::Success),
            tool("Read", "Read src/main.rs", "", ToolStatus::Success),
            tool("WebFetch", "WebFetch https://b.dev/page", "", ToolStatus::Running),
        ];
        let web = collect(&tools, true).expect("web activity");
        assert!(web.searching && web.searched);
        assert_eq!(web.query.as_deref(), Some("egui springs"));
        assert_eq!(web.reading.as_deref(), Some("b"));
        assert_eq!(web.sources.len(), 2);
        assert_eq!(label(&web), "Reading b");
        let done = collect(&tools, false).expect("web activity");
        assert_eq!(label(&done), "Searched 2 sites");
        assert!(collect(&tools[1..2], false).is_none());
    }
}
