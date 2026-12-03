//! A compact Markdown renderer for chat responses.
//!
//! Supports fenced code blocks (with copy), headings, lists, blockquotes,
//! inline code, and emphasis. It is deliberately small: chat responses should
//! look like prose, not a web page.
//!
//! While a reply streams in, a [`Reveal`] fades each word in as it lands;
//! the renderer knows where every piece of text sits in the source so it
//! can ask, and it reports where the last glyph ended so the caret can
//! follow it.

use std::sync::Arc;

use eframe::egui;
use egui::{CornerRadius, FontId, Pos2, Sense, Stroke, Vec2};

use crate::theme::Theme;
use crate::ui::streaming::Reveal;

/// Where the last glyph drawn ends: its right edge on the baseline, and its
/// font size.
pub type End = Option<(Pos2, f32)>;

struct Ctx<'a> {
    theme: &'a Theme,
    /// The whole source, so any slice of it knows its offset.
    source: &'a str,
    reveal: Option<&'a Reveal>,
    end: End,
}

impl Ctx<'_> {
    fn offset(&self, part: &str) -> usize {
        (part.as_ptr() as usize).saturating_sub(self.source.as_ptr() as usize)
    }

    fn alpha(&self, offset: usize) -> f32 {
        self.reveal.map_or(1.0, |r| r.alpha(offset))
    }

    /// Note the end of a galley laid out at `origin`.
    fn ended(&mut self, galley: &egui::Galley, origin: Pos2) {
        let Some(row) = galley.rows.iter().rev().find(|r| !r.glyphs.is_empty()) else { return };
        let Some(g) = row.glyphs.last() else { return };
        let size = galley.job.sections.get(g.section_index as usize).map_or(12.0, |s| s.format.font_id.size);
        self.end = Some((origin + Vec2::new(g.max_x(), g.pos.y), size));
    }
}

pub fn render(ui: &mut egui::Ui, theme: &Theme, text: &str, width: f32, copied: &mut Option<String>) {
    render_with(ui, theme, text, width, copied, None);
}

/// Render `text`, fading words in by `reveal`; returns where it ended.
pub fn render_with(ui: &mut egui::Ui, theme: &Theme, text: &str, width: f32, copied: &mut Option<String>, reveal: Option<&Reveal>) -> End {
    let width = width.max(80.0);
    let mut cx = Ctx { theme, source: text, reveal, end: None };
    let mut block: Vec<&str> = Vec::new();
    let mut code: Option<(&str, Vec<&str>)> = None;

    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if let Some((lang, body)) = code.take() {
                flush_block(ui, &mut cx, &block, width);
                block.clear();
                code_block(ui, &mut cx, lang, &body, width, copied);
            } else {
                flush_block(ui, &mut cx, &block, width);
                block.clear();
                let lang = trimmed.trim_start_matches('`').trim();
                code = Some((lang, Vec::new()));
            }
            continue;
        }
        if let Some((_, body)) = &mut code {
            body.push(line);
            continue;
        }
        if trimmed.is_empty() {
            flush_block(ui, &mut cx, &block, width);
            block.clear();
            continue;
        }
        block.push(line);
    }
    if let Some((lang, body)) = code {
        code_block(ui, &mut cx, lang, &body, width, copied);
    }
    flush_block(ui, &mut cx, &block, width);
    cx.end
}

/// Add a galley as a selectable label and note where it ended.
fn label(ui: &mut egui::Ui, cx: &mut Ctx, galley: Arc<egui::Galley>) {
    let resp = ui.add(egui::Label::new(galley.clone()).selectable(true));
    cx.ended(&galley, resp.rect.min);
}

fn flush_block(ui: &mut egui::Ui, cx: &mut Ctx, block: &[&str], width: f32) {
    let theme = cx.theme;
    let mut first = true;
    for &line in block {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count().min(3);
            let title = trimmed.trim_start_matches('#').trim();
            if !title.is_empty() {
                if !first {
                    ui.add_space(6.0);
                }
                let size = match level {
                    1 => 16.0,
                    2 => 14.0,
                    _ => 12.5,
                };
                let mut job = egui::text::LayoutJob::default();
                job.wrap.max_width = width;
                let format = egui::TextFormat { font_id: FontId::new(size, egui::FontFamily::Proportional), color: theme.colors.text, ..Default::default() };
                push(&mut job, cx, title, format);
                let galley = ui.painter().layout_job(job);
                label(ui, cx, galley);
                first = false;
                continue;
            }
        }
        if trimmed == "---" || trimmed == "***" {
            ui.add_space(4.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
            let alpha = cx.alpha(cx.offset(trimmed));
            ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, theme.colors.hairline.gamma_multiply(alpha)));
            ui.add_space(4.0);
            first = false;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            let job = inline_job(cx, rest, 11.5, width - 12.0, theme.colors.text_secondary);
            let galley = ui.painter().layout_job(job);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + 2.0), Sense::hover());
            let alpha = cx.alpha(cx.offset(rest));
            ui.painter().vline(rect.left() + 1.0, rect.y_range(), Stroke::new(2.0_f32, theme.colors.border_strong.gamma_multiply(alpha)));
            label(ui, cx, galley);
            first = false;
            continue;
        }
        let bullet = if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            Some(("•", rest))
        } else if let Some(rest) = strip_numbered(trimmed) {
            Some(("·", rest))
        } else {
            None
        };
        if let Some((marker, rest)) = bullet {
            let alpha = cx.alpha(cx.offset(rest));
            ui.horizontal_top(|ui| {
                ui.add_space(2.0);
                ui.label(egui::RichText::new(marker).size(11.5).color(theme.colors.text_tertiary.gamma_multiply(alpha)));
                ui.add_space(3.0);
                let avail = (width - 18.0).max(40.0);
                let job = inline_job(cx, rest, 12.0, avail, theme.colors.text);
                let galley = ui.painter().layout_job(job);
                label(ui, cx, galley);
            });
            first = false;
            continue;
        }
        let job = inline_job(cx, line, 12.0, width, theme.colors.text);
        let galley = ui.painter().layout_job(job);
        label(ui, cx, galley);
        first = false;
    }
}

fn code_block(ui: &mut egui::Ui, cx: &mut Ctx, lang: &str, lines: &[&str], width: f32, copied: &mut Option<String>) {
    let theme = cx.theme;
    let body = lines.join("\n");
    let body = body.trim_end();
    // Code reads by line, so each line fades in as a unit.
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let font = FontId::new(10.5, egui::FontFamily::Name("palm-mono".into()));
    let mut left = body.len();
    for (i, line) in lines.iter().enumerate() {
        if left == 0 {
            break;
        }
        let piece = &line[..line.len().min(left)];
        left = left.saturating_sub(line.len() + 1);
        let color = theme.colors.text_secondary.gamma_multiply(cx.alpha(cx.offset(line)));
        let text = if i > 0 { format!("\n{piece}") } else { piece.to_string() };
        job.append(&text, 0.0, egui::TextFormat { font_id: font.clone(), color, ..Default::default() });
    }
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(theme.colors.editor_bg)
        .corner_radius(CornerRadius::same(theme.radius_small))
        .stroke(Stroke::new(1.0_f32, theme.colors.hairline))
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            ui.set_width(width.min(ui.available_width()));
            let bar = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 24.0));
            ui.painter().rect_filled(bar, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, theme.colors.panel);
            ui.painter().text(
                egui::pos2(bar.left() + 10.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                if lang.is_empty() { "code" } else { lang },
                FontId::new(9.0, egui::FontFamily::Proportional),
                theme.colors.text_tertiary,
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bar));
            let copy_id = ui.id().with(("palm-code-copy", body.len(), lang, lines.first().copied().unwrap_or_default()));
            child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if crate::ui::streaming::copy_button(ui, theme, copy_id, 20.0) {
                    *copied = Some(body.to_string());
                }
            });
            ui.add_space(24.0);
            egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width((width - 22.0).max(40.0));
                egui::ScrollArea::both().id_salt(("palm-code", body.len(), lang)).max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                    let galley = ui.painter().layout_job(job);
                    label(ui, cx, galley);
                });
            });
        });
    ui.add_space(6.0);
}

fn strip_numbered(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    line[digits..].strip_prefix(". ")
}

/// Append `text` (a slice of the source) in `format`. While a reply streams
/// in, each word is its own section so it can carry its own fade.
fn push(job: &mut egui::text::LayoutJob, cx: &Ctx, text: &str, format: egui::TextFormat) {
    if text.is_empty() {
        return;
    }
    let Some(reveal) = cx.reveal else {
        job.append(text, 0.0, format);
        return;
    };
    let base = cx.offset(text);
    let mut start = 0;
    let mut was_space = false;
    let flush = |job: &mut egui::text::LayoutJob, from: usize, to: usize| {
        if from < to {
            let a = reveal.alpha(base + from);
            let mut f = format.clone();
            f.color = f.color.gamma_multiply(a);
            f.background = f.background.gamma_multiply(a);
            job.append(&text[from..to], 0.0, f);
        }
    };
    for (i, ch) in text.char_indices() {
        let space = ch.is_whitespace();
        if !space && was_space && i > start {
            flush(job, start, i);
            start = i;
        }
        was_space = space;
    }
    flush(job, start, text.len());
}

fn inline_job(cx: &Ctx, text: &str, size: f32, width: f32, color: egui::Color32) -> egui::text::LayoutJob {
    let theme = cx.theme;
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let base = egui::TextFormat { font_id: FontId::new(size, egui::FontFamily::Proportional), color, ..Default::default() };
    let bold = egui::TextFormat { font_id: FontId::new(size, egui::FontFamily::Proportional), color: theme.colors.text, ..Default::default() };
    let code = egui::TextFormat {
        font_id: FontId::new(size - 1.0, egui::FontFamily::Name("palm-mono".into())),
        color: theme.colors.text,
        background: theme.colors.hover,
        ..Default::default()
    };

    let mut i = 0;
    let mut plain = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('`') {
            push(&mut job, cx, &text[plain..i], base.clone());
            let end = text[i + 1..].find('`').map(|j| i + 1 + j);
            let inner = &text[i + 1..end.unwrap_or(text.len())];
            push(&mut job, cx, inner, code.clone());
            i = end.map_or(text.len(), |e| e + 1);
            plain = i;
            continue;
        }
        if rest.starts_with("**") {
            push(&mut job, cx, &text[plain..i], base.clone());
            let end = text[i + 2..].find("**").map(|j| i + 2 + j);
            let inner = &text[i + 2..end.unwrap_or(text.len())];
            push(&mut job, cx, inner, bold.clone());
            i = end.map_or(text.len(), |e| e + 2);
            plain = i;
            continue;
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    push(&mut job, cx, &text[plain..], base);
    if job.sections.is_empty() {
        job.append(text, 0.0, egui::TextFormat { font_id: FontId::new(size, egui::FontFamily::Proportional), color, ..Default::default() });
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections(text: &str) -> Vec<String> {
        let theme = crate::theme::Theme::resolve(&egui::Context::default(), crate::theme::Appearance::Dark, 12.0);
        let cx = Ctx { theme: &theme, source: text, reveal: None, end: None };
        let job = inline_job(&cx, text, 12.0, 400.0, egui::Color32::WHITE);
        job.sections.iter().map(|s| job.text[s.byte_range.clone()].to_string()).collect()
    }

    #[test]
    fn inline_markup_splits_into_styled_runs() {
        assert_eq!(sections("run `cargo test` now"), vec!["run ", "cargo test", " now"]);
        assert_eq!(sections("a **bold** move"), vec!["a ", "bold", " move"]);
        assert_eq!(sections("open `tick"), vec!["open ", "tick"]);
        assert_eq!(sections("café **naïve**"), vec!["café ", "naïve"]);
    }
}
