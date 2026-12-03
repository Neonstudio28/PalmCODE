//! Small, reusable pieces of the Palm interface.
//!
//! Every control is painted by hand so the app shares one optical language:
//! hairline borders, quiet translucent fills, 8–12 pt radii, Funnel Display
//! for labels and Open Sans for running text. Hover, press and selection
//! states ease in and out (and snap when Reduce motion is on).

use eframe::egui::{self, Color32, CornerRadius, Rect, Response, Sense, Stroke, Ui, Vec2};

use super::icon::Icon;
use crate::theme::{self, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Accent,
    Danger,
}

pub struct ButtonSpec<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub kind: ButtonKind,
    pub height: f32,
}

impl<'a> ButtonSpec<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, icon: None, kind: ButtonKind::Secondary, height: 28.0 }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }
    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }
}

/// Eased hover amount (0 → 1) for a response.
pub(crate) fn hover_t(ui: &Ui, theme: &Theme, response: &Response) -> f32 {
    let hovered = response.hovered() && ui.is_enabled();
    ui.ctx().animate_bool_with_time(response.id.with("hover"), hovered, theme.anim(0.07))
}

/// For rows that switch what's on screen (sidebar, settings sections):
/// true on the press, the way macOS sidebars select, rather than on release.
/// Enter / Space on a focused row still count.
pub(crate) fn activated(ui: &Ui, response: &Response) -> bool {
    let pressed = response.hovered() && ui.input(|i| i.pointer.primary_pressed()) && ui.is_enabled();
    pressed || (response.clicked() && !ui.input(|i| i.pointer.any_released()))
}

pub(crate) fn pointer(response: Response, theme: &Theme) -> Response {
    if theme.pointer_cursors {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn button(ui: &mut Ui, theme: &Theme, spec: ButtonSpec<'_>) -> Response {
    let font = theme::display(12.5);
    let icon_size = 14.0;
    let pad = if spec.label.is_empty() { (spec.height - icon_size) / 2.0 } else { 11.0 };
    let galley = ui.painter().layout_no_wrap(spec.label.to_string(), font.clone(), theme.colors.text);
    let text_w = if spec.label.is_empty() { 0.0 } else { galley.size().x };
    let gap = if spec.icon.is_some() && !spec.label.is_empty() { 6.0 } else { 0.0 };
    let width = (text_w + pad * 2.0 + if spec.icon.is_some() { icon_size + gap } else { 0.0 }).ceil();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, spec.height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let enabled = ui.is_enabled();
    let t = hover_t(ui, theme, &response);
    let pressed = response.is_pointer_button_down_on();
    let c = &theme.colors;
    let (base, hover, border, fg) = match spec.kind {
        ButtonKind::Primary => (c.text, theme.mix(c.text, c.bg, 0.12), Color32::TRANSPARENT, c.bg),
        ButtonKind::Secondary => (c.hover, theme.mix(c.hover, c.text, 0.08), c.border, c.text),
        ButtonKind::Ghost => (Color32::TRANSPARENT, c.hover, Color32::TRANSPARENT, if t > 0.5 { c.text } else { c.text_secondary }),
        ButtonKind::Accent => (c.accent, theme.mix(c.accent, Color32::WHITE, 0.1), Color32::TRANSPARENT, c.accent_text),
        ButtonKind::Danger => (c.danger, theme.mix(c.danger, Color32::WHITE, 0.08), Color32::TRANSPARENT, Color32::WHITE),
    };
    let mut fill = theme.mix(base, hover, t);
    if pressed {
        fill = theme.mix(fill, if theme.dark { Color32::BLACK } else { Color32::WHITE }, 0.12);
    }
    let fg = if enabled { fg } else { theme.alpha(fg, 110) };
    let fill = if enabled { fill } else { theme.alpha(fill, 120) };
    let radius = CornerRadius::same(theme.radius_small);
    let draw = if pressed { rect.shrink(0.5) } else { rect };
    ui.painter().rect(draw, radius, fill, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
    let mut x = draw.left() + pad;
    if let Some(ic) = spec.icon {
        let ir = Rect::from_center_size(egui::pos2(x + icon_size / 2.0, draw.center().y), Vec2::splat(icon_size));
        ic.paint(ui.painter(), ir, fg, 1.6);
        x += icon_size + gap;
    }
    if !spec.label.is_empty() {
        let galley = ui.painter().layout_no_wrap(spec.label.to_string(), font, fg);
        ui.painter().galley(egui::pos2(x, draw.center().y - galley.size().y / 2.0), galley, fg);
    }
    pointer(response, theme)
}

/// A square icon-only button with a consistent hit area.
pub fn icon_button(ui: &mut Ui, theme: &Theme, ic: Icon, size: f32, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    paint_icon_button(ui, theme, rect, &response, ic, selected);
    pointer(response, theme)
}

/// Paint an icon button into an already-allocated rect (used by the titlebar).
pub fn paint_icon_button(ui: &Ui, theme: &Theme, rect: Rect, response: &Response, ic: Icon, selected: bool) {
    let c = &theme.colors;
    let t = hover_t(ui, theme, response);
    let sel = ui.ctx().animate_bool_with_time(response.id.with("sel"), selected, theme.anim(0.14));
    let amount = t.max(sel);
    if amount > 0.0 {
        let mut fill = theme.alpha(c.hover, (255.0 * amount) as u8);
        if response.is_pointer_button_down_on() {
            fill = c.active;
        }
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small.min((rect.height() / 3.0) as u8)), fill);
    }
    let color = if !ui.is_enabled() {
        c.text_disabled
    } else {
        theme.mix(c.text_secondary, c.text, amount)
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat((rect.height() * 0.56).clamp(12.0, 18.0)));
    ic.paint(ui.painter(), icon_rect, color, 1.6);
}

pub fn keycap(ui: &mut Ui, theme: &Theme, text: &str) {
    let font = theme::body(10.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, theme.colors.text_secondary);
    let size = Vec2::new((galley.size().x + 10.0).max(20.0), 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(5),
        theme.colors.hover,
        Stroke::new(1.0_f32, theme.colors.hairline),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme.colors.text_secondary);
}

pub struct ChipSpec<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub accent: bool,
}

pub fn chip(ui: &mut Ui, theme: &Theme, spec: ChipSpec<'_>) -> Response {
    let font = theme::display(12.0);
    let pad_x = 8.0;
    let icon_w = if spec.icon.is_some() { 14.0 } else { 0.0 };
    let galley = ui.painter().layout_no_wrap(spec.label.to_string(), font.clone(), theme.colors.text_secondary);
    let w = galley.size().x + pad_x * 2.0 + icon_w + if spec.icon.is_some() { 6.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(w.ceil(), 26.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = hover_t(ui, theme, &response);
    let c = &theme.colors;
    let fill = if spec.accent { c.accent_soft } else { theme.alpha(c.hover, (255.0 * t) as u8) };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), fill);
    }
    let fg = if spec.accent { c.accent } else { theme.mix(c.text_secondary, c.text, t) };
    let mut x = rect.left() + pad_x;
    if let Some(ic) = spec.icon {
        ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)), fg, 1.5);
        x += 20.0;
    }
    let galley = ui.painter().layout_no_wrap(spec.label.to_string(), font, fg);
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    pointer(response, theme)
}

/// A quiet toolbar selector: optional icon, label, chevron. Fills on hover
/// and while its menu is `open`; the label ellipsizes at `max_label`.
pub fn menu_chip(ui: &mut Ui, theme: &Theme, icon: Option<Icon>, label: &str, open: bool, max_label: f32) -> Response {
    let c = &theme.colors;
    let font = theme::display(12.0);
    let galley = elided(ui, label, font, c.text_secondary, max_label);
    let lead = if icon.is_some() { 28.0 } else { 9.0 };
    let w = lead + galley.size().x + 24.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(w.ceil(), 24.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = hover_t(ui, theme, &response).max(if open { 1.0 } else { 0.0 });
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let fg = theme.mix(c.text_secondary, c.text, t);
    if let Some(ic) = icon {
        ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(14.0)), fg, 1.5);
    }
    let galley = elided(ui, label, theme::display(12.0), fg, max_label);
    ui.painter().galley(egui::pos2(rect.left() + lead, rect.center().y - galley.size().y / 2.0), galley, fg);
    Icon::ChevronDown.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.right() - 11.0, rect.center().y), Vec2::splat(11.0)), c.text_tertiary, 1.6);
    pointer(response, theme)
}

/// Lay out a single line of text that ends in an ellipsis when too long.
pub fn elided(ui: &Ui, text: &str, font: egui::FontId, color: Color32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat { font_id: font, color, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// A sidebar row: quiet until hovered or selected (Hoplite rhythm: 32 pt rows).
pub fn nav_row(ui: &mut Ui, theme: &Theme, ic: Icon, label: &str, selected: bool, trailing: Option<&str>) -> Response {
    let height = if theme.compact { 28.0 } else { 32.0 };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    let sel = ui.ctx().animate_bool_with_time(response.id.with("sel"), selected, theme.anim(0.08));
    let fill_alpha = (sel * 255.0).max(t * 150.0);
    if fill_alpha > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, fill_alpha as u8));
    }
    let fg = theme.mix(c.text_secondary, c.text, t.max(sel));
    let x = rect.left() + 10.0;
    ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), Vec2::splat(16.0)), fg, 1.6);
    let text_x = x + 26.0;
    let mut available = rect.right() - text_x - 10.0;
    if let Some(trail) = trailing {
        let tgalley = ui.painter().layout_no_wrap(trail.to_string(), theme::body(11.5), c.text_tertiary);
        available -= tgalley.size().x + 8.0;
        ui.painter().galley(
            egui::pos2(rect.right() - 10.0 - tgalley.size().x, rect.center().y - tgalley.size().y / 2.0),
            tgalley,
            c.text_tertiary,
        );
    }
    let galley = elided(ui, label, theme::display(13.0), fg, available);
    ui.painter().galley(egui::pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, fg);
    pointer(response, theme)
}

pub fn section_label(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_space(6.0);
    let color = theme.colors.text_tertiary;
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::display(11.5), color);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
    ui.painter().galley(egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0), galley, color);
    ui.add_space(2.0);
}

/// A large borderless field used in the agent composer, with a real cursor.
pub fn composer_input(ui: &mut Ui, theme: &Theme, text: &mut String, placeholder: &str, height: f32) -> Response {
    let font = theme::body(14.5);
    let desired = Vec2::new(ui.available_width(), height);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min, desired)));
    let response = child.add(
        egui::TextEdit::multiline(text)
            .frame(false)
            .desired_width(f32::INFINITY)
            .desired_rows(2)
            .font(font.clone())
            .text_color(theme.colors.text)
            .hint_text(egui::RichText::new(placeholder).color(theme.colors.text_tertiary).font(font))
            .margin(egui::Margin::ZERO),
    );
    let consumed = child.min_rect().height().max(desired.y);
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(desired.x, consumed));
    ui.advance_cursor_after_rect(rect);
    response
}

pub fn divider(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, theme.colors.hairline));
}

pub fn modal_scrim(ui: &mut Ui, theme: &Theme) -> Response {
    let rect = ui.ctx().screen_rect();
    let response = ui.allocate_rect(rect, Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 150 } else { 60 }));
    response
}

/// A flat card with a hairline border.
pub fn card(ui: &mut Ui, theme: &Theme, rect: Rect, fill: Color32) {
    ui.painter().rect(rect, CornerRadius::same(theme.radius_medium + 2), fill, Stroke::new(1.0_f32, theme.colors.border), egui::StrokeKind::Inside);
}

/// Soft, layered drop shadow that reads as a single blurred edge.
pub fn soft_shadow(painter: &egui::Painter, theme: &Theme, rect: Rect, radius: f32, strength: f32) {
    let base_alpha = if theme.dark { 80.0 } else { 34.0 } * strength;
    let layers = 8;
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32;
        let grow = 1.0 + t * 14.0;
        let alpha = (base_alpha * (1.0 - t).powf(1.8)) as u8;
        if alpha == 0 {
            continue;
        }
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, 4.0 + t * 8.0)).expand(grow),
            CornerRadius::same((radius + grow).min(255.0) as u8),
            Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
        );
    }
}

/// A hero surface that floats on the wallpaper: a layered soft shadow, a
/// hairline border, and a faint top light.
pub fn floating_card(ui: &Ui, theme: &Theme, rect: Rect, fill: Color32) {
    let painter = ui.painter();
    let radius = theme.radius_card as f32;
    soft_shadow(painter, theme, rect, radius, 1.0);
    painter.rect(rect, CornerRadius::same(radius as u8), fill, Stroke::new(1.0_f32, theme.colors.border), egui::StrokeKind::Inside);
    let highlight = theme.alpha(Color32::WHITE, if theme.dark { 22 } else { 170 });
    painter.hline((rect.left() + radius * 0.7)..=(rect.right() - radius * 0.7), rect.top() + 1.0, Stroke::new(1.0_f32, highlight));
}

/// A smooth arc spinner.
pub fn draw_spinner(ui: &mut Ui, theme: &Theme, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_spinner(ui.painter(), theme, rect, ui.input(|i| i.time) as f32);
    ui.ctx().request_repaint();
}

pub fn paint_spinner(painter: &egui::Painter, theme: &Theme, rect: Rect, time: f32) {
    let radius = rect.width().min(rect.height()) * 0.36;
    let center = rect.center();
    painter.circle_stroke(center, radius, Stroke::new(1.6_f32, theme.alpha(theme.colors.text, 28)));
    let start = time * 5.2;
    let sweep = 1.6 + (time * 2.1).sin() * 0.6;
    let n = 20;
    let points: Vec<egui::Pos2> = (0..=n)
        .map(|i| {
            let a = start + sweep * i as f32 / n as f32;
            center + Vec2::new(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.6_f32, theme.colors.text_secondary)));
}

pub fn tooltip(ui: &Ui, text: &str) {
    let _ = (ui, text);
}

/// A small status dot.
pub fn status_dot(ui: &mut Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.24, color);
}

pub fn clear_scroll_style(ui: &mut Ui) {
    ui.scroll_to_cursor(Some(egui::Align::Center));
}

/// A compact selector that looks native in a toolbar.
pub fn dropdown(ui: &mut Ui, theme: &Theme, text: &str, icon: Option<Icon>, width: Option<f32>) -> Response {
    let font = theme::display(12.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), theme.colors.text_secondary);
    let width = width.unwrap_or_else(|| (galley.size().x + 44.0 + if icon.is_some() { 20.0 } else { 0.0 }).max(96.0));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    ui.painter().rect(
        rect,
        CornerRadius::same(theme.radius_small),
        theme.mix(c.input, c.hover, t),
        Stroke::new(1.0_f32, theme.mix(c.border, c.border_strong, t)),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 10.0;
    if let Some(ic) = icon {
        ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)), c.text_secondary, 1.5);
        x += 20.0;
    }
    let fg = theme.mix(c.text_secondary, c.text, t);
    let galley = elided(ui, text, font, fg, rect.right() - x - 26.0);
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    Icon::ChevronDown.paint(
        ui.painter(),
        Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.center().y), Vec2::splat(13.0)),
        c.text_tertiary,
        1.6,
    );
    pointer(response, theme)
}

/// An animated macOS-style switch.
pub fn toggle(ui: &mut Ui, theme: &Theme, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(34.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = ui.ctx().animate_bool_with_time(response.id, *on, theme.anim(0.18));
    let h = hover_t(ui, theme, &response);
    let c = &theme.colors;
    let off = if theme.dark { theme.alpha(Color32::WHITE, 40 + (h * 14.0) as u8) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 40 + (h * 12.0) as u8) };
    let fill = theme.mix(off, c.accent, t);
    ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
    let knob_x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), t);
    let knob = egui::pos2(knob_x, rect.center().y);
    ui.painter().circle_filled(knob + Vec2::new(0.0, 0.8), 8.2, Color32::from_rgba_unmultiplied(0, 0, 0, 40));
    ui.painter().circle_filled(knob, 8.0, Color32::WHITE);
    pointer(response, theme)
}

/// A segmented control with a sliding selection pill. Returns true on change.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, theme: &Theme, value: &mut T, options: &[(T, &str)]) -> bool {
    let font = theme::display(12.0);
    let c = &theme.colors;
    let pad = 12.0;
    let height = 28.0;
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| ui.painter().layout_no_wrap(label.to_string(), font.clone(), c.text).size().x + pad * 2.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(total.ceil(), height), Sense::hover());
    let mut changed = false;
    if !ui.is_rect_visible(rect) {
        return false;
    }
    ui.painter().rect(rect, CornerRadius::same(theme.radius_small), c.input, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut target = (x, widths.first().copied().unwrap_or(0.0));
    let mut segs = Vec::with_capacity(options.len());
    for (i, ((v, _), w)) in options.iter().zip(&widths).enumerate() {
        let seg = Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), Vec2::new(*w, height - 4.0));
        let r = ui.interact(seg, response.id.with(i), Sense::click());
        let r = pointer(r, theme);
        if r.clicked() && *value != *v {
            *value = *v;
            changed = true;
        }
        if *value == *v {
            target = (x, *w);
        }
        segs.push((seg, r.hovered()));
        x += w;
    }
    let ix = ui.ctx().animate_value_with_time(response.id.with("x"), target.0, theme.anim(0.2));
    let iw = ui.ctx().animate_value_with_time(response.id.with("w"), target.1, theme.anim(0.2));
    let pill = Rect::from_min_size(egui::pos2(ix, rect.top() + 2.0), Vec2::new(iw, height - 4.0));
    let pill_fill = if theme.dark { theme.mix(c.elevated, Color32::WHITE, 0.06) } else { Color32::WHITE };
    ui.painter().rect_filled(pill.translate(Vec2::new(0.0, 1.0)), CornerRadius::same(theme.radius_small - 2), Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 60 } else { 18 }));
    ui.painter().rect(pill, CornerRadius::same(theme.radius_small - 2), pill_fill, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    for ((seg, hovered), (v, label)) in segs.iter().zip(options) {
        let selected = *value == *v;
        let fg = if selected { c.text } else if *hovered { theme.mix(c.text_secondary, c.text, 0.5) } else { c.text_secondary };
        let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), fg);
        ui.painter().galley(seg.center() - galley.size() / 2.0, galley, fg);
    }
    changed
}

/// A styled single-line text field. Returns the TextEdit response.
pub fn text_field(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, width: f32, mono: bool, password: bool) -> Response {
    let height = 30.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let bg = ui.painter().add(egui::Shape::Noop);
    let font = if mono { theme::mono(12.0) } else { theme::body(12.5) };
    let edit = egui::TextEdit::singleline(value)
        .frame(false)
        .font(font.clone())
        .text_color(theme.colors.text)
        .hint_text(egui::RichText::new(hint).font(font).color(theme.colors.text_tertiary))
        .desired_width(width - 20.0)
        .vertical_align(egui::Align::Center)
        .password(password)
        .margin(egui::Margin::ZERO);
    let inner = Rect::from_min_max(egui::pos2(rect.left() + 10.0, rect.top() + 6.0), egui::pos2(rect.right() - 10.0, rect.bottom() - 6.0));
    let response = ui.put(inner, edit);
    let c = &theme.colors;
    let focus = ui.ctx().animate_bool_with_time(response.id.with("focus"), response.has_focus(), theme.anim(0.14));
    let stroke = Stroke::new(1.0_f32, theme.mix(c.border, theme.alpha(c.accent, 200), focus));
    ui.painter().set(
        bg,
        egui::epaint::RectShape::new(rect, CornerRadius::same(theme.radius_small), c.input, stroke, egui::StrokeKind::Inside),
    );
    if focus > 0.0 {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(theme.radius_small + 2),
            Stroke::new(2.0_f32, theme.alpha(c.accent, (60.0 * focus) as u8)),
            egui::StrokeKind::Inside,
        );
    }
    response
}

/// A multi-line field with the same treatment as [`text_field`].
pub fn text_area(ui: &mut Ui, theme: &Theme, value: &mut String, hint: &str, rows: usize, mono: bool) -> Response {
    let c = &theme.colors;
    let font = if mono { theme::mono(12.0) } else { theme::body(12.5) };
    let bg = ui.painter().add(egui::Shape::Noop);
    let out = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .frame(false)
                    .font(font.clone())
                    .text_color(c.text)
                    .hint_text(egui::RichText::new(hint).font(font).color(c.text_tertiary))
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::ZERO),
            )
        });
    let response = out.inner;
    let rect = out.response.rect;
    let focus = ui.ctx().animate_bool_with_time(response.id.with("focus"), response.has_focus(), theme.anim(0.14));
    let stroke = Stroke::new(1.0_f32, theme.mix(c.border, theme.alpha(c.accent, 200), focus));
    ui.painter().set(
        bg,
        egui::epaint::RectShape::new(rect, CornerRadius::same(theme.radius_medium), c.input, stroke, egui::StrokeKind::Inside),
    );
    response
}

/// A thin rounded progress bar painted into `rect`.
pub fn progress_bar(painter: &egui::Painter, theme: &Theme, rect: Rect, fraction: f32, color: Color32) {
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, radius, theme.alpha(theme.colors.text, 22));
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let w = (rect.width() * f).max(rect.height());
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, rect.height())), radius, color);
    }
}

/// A grouped settings card: rounded, hairline-bordered, rows separated by
/// inset hairlines. Use [`Group::row`] inside the closure.
pub struct Group<'t> {
    theme: &'t Theme,
    count: usize,
}

impl<'t> Group<'t> {
    /// A label (with optional detail) on the left and a control on the right.
    pub fn row(&mut self, ui: &mut Ui, label: &str, detail: Option<&str>, control: impl FnOnce(&mut Ui)) {
        let theme = self.theme;
        self.separator(ui);
        let width = ui.available_width();
        let min_h = if detail.is_some() { 54.0 } else { 44.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 0.0), Sense::hover());
        let top = rect.top();
        let label_w = (width * 0.52).max(160.0).min(width - 40.0);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(egui::pos2(rect.left() + 16.0, top), Vec2::new(width - 32.0, 400.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.set_min_height(min_h);
        row.allocate_ui_with_layout(Vec2::new(label_w, min_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(min_h);
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min).with_main_align(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(egui::RichText::new(label).font(theme::display(13.0)).color(theme.colors.text)).wrap());
                if let Some(d) = detail {
                    ui.add(egui::Label::new(egui::RichText::new(d).font(theme::body(11.5)).color(theme.colors.text_tertiary)).wrap());
                }
            });
        });
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.set_min_height(min_h);
            control(ui);
        });
        let used = row.min_rect().height().max(min_h);
        ui.advance_cursor_after_rect(Rect::from_min_size(egui::pos2(rect.left(), top), Vec2::new(width, used)));
        self.count += 1;
    }

    /// Free-form content padded like a row.
    pub fn custom(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        self.separator(ui);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
        self.count += 1;
    }

    fn separator(&self, ui: &mut Ui) {
        if self.count > 0 {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
            ui.painter().hline((rect.left() + 16.0)..=(rect.right() - 16.0), rect.center().y, Stroke::new(1.0_f32, self.theme.colors.hairline));
        }
    }
}

pub fn group(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui, &mut Group<'_>)) {
    let c = &theme.colors;
    let fill = if theme.dark { theme.alpha(Color32::WHITE, 8) } else { Color32::WHITE };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, c.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(0, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut g = Group { theme, count: 0 };
            add(ui, &mut g);
        });
    ui.add_space(18.0);
}

/// A section title above a group.
pub fn group_title(ui: &mut Ui, theme: &Theme, title: &str, subtitle: Option<&str>) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title).font(theme::display(14.0)).color(theme.colors.text));
    if let Some(sub) = subtitle {
        ui.add_space(1.0);
        ui.add(egui::Label::new(egui::RichText::new(sub).font(theme::body(12.0)).color(theme.colors.text_tertiary)).wrap());
    }
    ui.add_space(8.0);
}

/// A selectable tile showing a miniature window in the given colours.
pub fn theme_tile(ui: &mut Ui, theme: &Theme, label: &str, bg: Color32, accent: Color32, dark: bool, selected: bool) -> Response {
    let size = Vec2::new(132.0, 112.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    let sel = ui.ctx().animate_bool_with_time(response.id.with("sel"), selected, theme.anim(0.08));
    let preview = Rect::from_min_size(rect.min, Vec2::new(size.x, 80.0));
    let painter = ui.painter();
    painter.rect_filled(preview, CornerRadius::same(10), bg);
    // Miniature: sidebar rows, a content card, an accent send button.
    let ink = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 34) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 26) };
    let card_fill = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 16) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 220) };
    for i in 0..4 {
        let y = preview.top() + 16.0 + i as f32 * 11.0;
        painter.rect_filled(Rect::from_min_size(egui::pos2(preview.left() + 9.0, y), Vec2::new(if i == 0 { 26.0 } else { 20.0 }, 5.0)), CornerRadius::same(2), ink);
    }
    let card = Rect::from_min_max(egui::pos2(preview.left() + 44.0, preview.top() + 10.0), egui::pos2(preview.right() - 8.0, preview.bottom() - 8.0));
    painter.rect(card, CornerRadius::same(6), card_fill, Stroke::new(1.0_f32, ink), egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_size(card.left_top() + Vec2::new(8.0, 10.0), Vec2::new(40.0, 5.0)), CornerRadius::same(2), ink);
    painter.rect_filled(Rect::from_min_size(card.left_top() + Vec2::new(8.0, 20.0), Vec2::new(28.0, 5.0)), CornerRadius::same(2), ink);
    painter.rect_filled(Rect::from_min_size(card.right_bottom() - Vec2::new(18.0, 16.0), Vec2::new(11.0, 10.0)), CornerRadius::same(3), accent);
    let border = theme.mix(theme.mix(c.border, c.border_strong, t), c.accent, sel);
    painter.rect_stroke(preview, CornerRadius::same(10), Stroke::new(1.0 + sel, border), egui::StrokeKind::Inside);
    let fg = theme.mix(c.text_secondary, c.text, sel.max(t));
    let galley = elided(ui, label, theme::display(12.0), fg, size.x);
    ui.painter().galley(egui::pos2(rect.left() + 2.0, preview.bottom() + 10.0), galley, fg);
    pointer(response, theme)
}

/// A titlebar tab pill (Hoplite style). `closable` shows a close cross on
/// hover; the returned tuple is (tab response, close clicked).
pub fn tab_pill(ui: &mut Ui, theme: &Theme, rect: Rect, id: egui::Id, ic: Icon, label: &str, active: bool, closable: bool) -> (Response, bool) {
    let response = ui.interact(rect, id, Sense::click());
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    let act = ui.ctx().animate_bool_with_time(id.with("active"), active, theme.anim(0.16));
    let alpha = (act * 255.0).max(t * 110.0);
    if alpha > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, alpha as u8));
    }
    let fg = theme.mix(c.text_secondary, c.text, act.max(t));
    let icon_rect = Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(15.0));
    ic.paint(ui.painter(), icon_rect, fg, 1.6);
    let mut closed = false;
    let mut text_right = rect.right() - 10.0;
    if closable && (response.hovered() || active) {
        let close_rect = Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(20.0));
        let close = ui.interact(close_rect, id.with("close"), Sense::click());
        let close = pointer(close, theme);
        if close.hovered() {
            ui.painter().rect_filled(close_rect, CornerRadius::same(5), c.hover);
        }
        Icon::Close.paint(ui.painter(), close_rect.shrink(5.0), if close.hovered() { c.text } else { c.text_tertiary }, 1.6);
        closed = close.clicked();
        text_right = close_rect.left() - 2.0;
    }
    let text_x = icon_rect.right() + 9.0;
    let galley = elided(ui, label, theme::display(13.0), fg, text_right - text_x);
    ui.painter().galley(egui::pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, fg);
    (pointer(response, theme), closed)
}

/// A row inside a popup menu.
pub fn menu_item(ui: &mut Ui, theme: &Theme, ic: Option<Icon>, label: &str, detail: Option<&str>, selected: bool) -> Response {
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let mut x = rect.left() + 9.0;
    if let Some(ic) = ic {
        ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), Vec2::splat(14.0)), c.text_secondary, 1.5);
        x += 22.0;
    }
    let mut right = rect.right() - 10.0;
    if selected {
        Icon::Check.paint(ui.painter(), Rect::from_center_size(egui::pos2(right - 6.0, rect.center().y), Vec2::splat(14.0)), c.text, 1.7);
        right -= 22.0;
    }
    if let Some(d) = detail {
        let g = ui.painter().layout_no_wrap(d.to_string(), theme::body(11.0), c.text_tertiary);
        ui.painter().galley(egui::pos2(right - g.size().x, rect.center().y - g.size().y / 2.0), g.clone(), c.text_tertiary);
        right -= g.size().x + 10.0;
    }
    let galley = elided(ui, label, theme::body(12.5), c.text, right - x);
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, c.text);
    pointer(response, theme)
}

/// A two-line popup row: label, and a quiet one-line description under it.
pub fn menu_item_detail(ui: &mut Ui, theme: &Theme, label: &str, detail: &str, selected: bool) -> Response {
    let c = &theme.colors;
    let width = ui.available_width().max(200.0);
    let text_w = width - 20.0 - 22.0;
    let title = elided(ui, label, theme::medium(12.5), c.text, text_w);
    let mut job = egui::text::LayoutJob::single_section(
        detail.to_string(),
        egui::TextFormat { font_id: theme::body(11.5), color: c.text_tertiary, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: text_w, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    let sub = ui.painter().layout_job(job);
    let total = title.size().y + 2.0 + sub.size().y;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, (total + 16.0).max(40.0)), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let t = hover_t(ui, theme, &response);
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    if selected {
        Icon::Check.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.top() + 8.0 + title.size().y / 2.0), Vec2::splat(14.0)), c.text, 1.7);
    }
    let x = rect.left() + 10.0;
    let top = rect.center().y - total / 2.0;
    ui.painter().galley(egui::pos2(x, top), title.clone(), c.text);
    ui.painter().galley(egui::pos2(x, top + title.size().y + 2.0), sub, c.text_tertiary);
    pointer(response, theme)
}

pub fn key_shortcut(ui: &mut Ui, theme: &Theme, keys: &str) {
    ui.spacing_mut().item_spacing.x = 3.0;
    for part in keys.split_whitespace() {
        keycap(ui, theme, part);
    }
}

pub fn icon_size() -> Vec2 {
    Vec2::splat(16.0)
}

pub fn dot_separator(ui: &mut Ui, theme: &Theme) {
    ui.label(egui::RichText::new("·").color(theme.colors.text_tertiary).font(theme::body(12.0)));
}

/// A menu anchored to `anchor`, toggled by clicking it, closed by any click
/// (including on one of its items) or Escape. `pivot` picks which corner of the
/// menu meets the anchor: `LEFT_TOP` hangs it from the anchor's bottom-left,
/// `RIGHT_TOP` from its bottom-right.
pub fn popup_menu<R>(
    ui: &Ui,
    theme: &Theme,
    id: egui::Id,
    anchor: &Response,
    pivot: egui::Align2,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if anchor.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    if !ui.memory(|m| m.is_popup_open(id)) {
        return None;
    }
    let at = if pivot.x() == egui::Align::Max { anchor.rect.right_bottom() } else { anchor.rect.left_bottom() };
    let open_t = ui.ctx().animate_bool_with_time(id.with("open"), true, theme.anim(0.12));
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .pivot(pivot)
        .fixed_pos(at + Vec2::new(0.0, 4.0 + (1.0 - open_t) * -4.0))
        .show(ui.ctx(), |ui| {
            ui.set_opacity(open_t);
            egui::Frame::popup(ui.style())
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                    add(ui)
                })
                .inner
        });
    let clicked = ui.input(|i| i.pointer.any_click());
    if (clicked && !anchor.clicked()) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.memory_mut(|m| m.close_popup());
        ui.ctx().data_mut(|d| d.remove::<f32>(id.with("open")));
    }
    Some(area.inner)
}

/// A dropdown that picks one of `options`, drawn and animated like the rest
/// of Palm (no stock combo box). Returns true when the value changed.
pub fn select<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    id_salt: impl std::hash::Hash,
    value: &mut T,
    options: &[(T, &str)],
    width: f32,
) -> bool {
    let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| *l).unwrap_or("Choose…");
    let response = dropdown(ui, theme, current, None, Some(width));
    let id = egui::Id::new(("palm-select", id_salt));
    let mut changed = false;
    popup_menu(ui, theme, id, &response, egui::Align2::RIGHT_TOP, width.max(180.0), |ui| {
        for (v, label) in options {
            if menu_item(ui, theme, None, label, None, v == value).clicked() && v != value {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// Hoplite's slider: a thin track filled in the foreground colour, a white
/// knob, and the value in a small box to its right. Lay it out in a
/// right-to-left row. The response reports `changed()` when the value moves.
pub fn slider(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    decimals: usize,
    suffix: &str,
) -> Response {
    let c = &theme.colors;
    let (lo, hi) = (*range.start(), *range.end());
    // Value box (right).
    let text = format!("{:.*}{}", decimals, *value, suffix);
    let galley = ui.painter().layout_no_wrap(text, theme::body(12.0), c.text);
    let box_w = (galley.size().x + 18.0).max(56.0);
    let (box_rect, _) = ui.allocate_exact_size(Vec2::new(box_w, 26.0), Sense::hover());
    ui.painter().rect(box_rect, CornerRadius::same(6), c.input, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    ui.painter().galley(box_rect.center() - galley.size() / 2.0, galley, c.text);
    // Track (left of the box).
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(160.0, 26.0), Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 16.0, 4.0));
    if response.dragged() || response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            let t = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let mut v = lo + t * (hi - lo);
            if step > 0.0 {
                v = lo + ((v - lo) / step).round() * step;
            }
            let v = v.clamp(lo, hi);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                response.mark_changed();
            }
        }
    }
    let t = if hi > lo { ((*value - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
    let hover = hover_t(ui, theme, &response).max(if response.dragged() { 1.0 } else { 0.0 });
    ui.painter().rect_filled(track, CornerRadius::same(2), theme.alpha(c.text, 26));
    let knob_x = track.left() + t * track.width();
    ui.painter().rect_filled(Rect::from_min_max(track.min, egui::pos2(knob_x, track.max.y)), CornerRadius::same(2), theme.alpha(c.text, 220));
    let knob = egui::pos2(knob_x, track.center().y);
    ui.painter().circle_filled(knob + Vec2::new(0.0, 1.0), 8.5, Color32::from_black_alpha(60));
    ui.painter().circle_filled(knob, 7.5 + hover, Color32::WHITE);
    pointer(response, theme)
}

/// The empty state for a side panel: an icon tile, a title and one line of
/// help, all centred in the panel's width.
pub fn panel_empty(ui: &mut Ui, theme: &Theme, icon: Option<Icon>, title: &str, hint: &str) {
    let c = &theme.colors;
    ui.add_space(36.0);
    ui.vertical_centered(|ui| {
        if let Some(ic) = icon {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            ui.painter().rect(r, CornerRadius::same(10), theme.alpha(c.text, 10), Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
            ic.paint(ui.painter(), r.shrink(11.0), c.text_tertiary, 1.5);
            ui.add_space(12.0);
        }
        ui.label(egui::RichText::new(title).font(theme::display(13.0)).color(c.text_secondary));
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(hint).font(theme::body(12.0)).color(c.text_tertiary)).wrap());
    });
}

/// Palm's colour for a reasoning level, rising with effort: sage, sky, lilac,
/// sunset. Off stays neutral.
pub fn reasoning_color(theme: &Theme, level: crate::ai::types::Reasoning) -> Color32 {
    use crate::ai::types::Reasoning;
    let c = &theme.colors;
    match level {
        Reasoning::Off => c.text_tertiary,
        Reasoning::Low => c.sage,
        Reasoning::Medium => c.sky,
        Reasoning::High => c.lilac,
        Reasoning::ExtraHigh => theme.mix(c.lilac, c.sunset, 0.5),
        Reasoning::Maximum => c.sunset,
    }
}

/// A model's display name without the "(free)" suffix, and whether it had one.
pub fn split_free(name: &str) -> (&str, bool) {
    match name.strip_suffix(" (free)").or_else(|| name.strip_suffix(" (Free)")) {
        Some(base) => (base.trim_end(), true),
        None => (name, false),
    }
}

/// A small rounded badge with a tinted fill and coloured text, its left edge
/// at `left` and centred on `cy`. Returns the badge's width.
pub fn paint_badge(painter: &egui::Painter, theme: &Theme, left: f32, cy: f32, text: &str, color: Color32, size: f32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_string(), theme::medium(size), color);
    let h = (size + 7.0).round();
    let rect = Rect::from_min_size(egui::pos2(left, cy - h / 2.0), Vec2::new(galley.size().x + 12.0, h));
    let fill_a = if theme.dark { 38 } else { 30 };
    painter.rect(rect, CornerRadius::same(5), theme.alpha(color, fill_a), Stroke::new(1.0_f32, theme.alpha(color, 70)), egui::StrokeKind::Inside);
    painter.galley(egui::pos2(rect.left() + 6.0, cy - galley.size().y / 2.0), galley, color);
    rect.width()
}

/// How wide `paint_badge` would draw `text`.
pub fn badge_width(painter: &egui::Painter, _theme: &Theme, text: &str, size: f32) -> f32 {
    painter.layout_no_wrap(text.to_string(), theme::medium(size), Color32::WHITE).size().x + 12.0
}

/// Each agent mode wears its own colour, like Cursor's mode list: the default
/// Agent in sky, read-only modes in sage, lilac and sunset, Edit in sand.
pub fn mode_color(theme: &Theme, mode: crate::ai::permissions::AgentMode) -> Color32 {
    use crate::ai::permissions::AgentMode;
    let c = &theme.colors;
    match mode {
        AgentMode::Agent => c.sky,
        AgentMode::Ask => c.sage,
        AgentMode::Edit => c.sand,
        AgentMode::Review => c.sunset,
        AgentMode::Research => c.lilac,
    }
}

pub fn mode_icon(mode: crate::ai::permissions::AgentMode) -> Icon {
    use crate::ai::permissions::AgentMode;
    match mode {
        AgentMode::Agent => Icon::Sparkles,
        AgentMode::Ask => Icon::Message,
        AgentMode::Edit => Icon::Pencil,
        AgentMode::Review => Icon::Eye,
        AgentMode::Research => Icon::Globe,
    }
}

/// A popup row whose icon wears a colour, with an optional quiet detail.
pub fn menu_item_tinted(ui: &mut Ui, theme: &Theme, ic: Icon, tint: Color32, label: &str, detail: Option<&str>, selected: bool) -> Response {
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(14.0)), tint, 1.6);
    let x = rect.left() + 31.0;
    let mut right = rect.right() - 10.0;
    if selected {
        Icon::Check.paint(ui.painter(), Rect::from_center_size(egui::pos2(right - 6.0, rect.center().y), Vec2::splat(13.0)), c.text_secondary, 1.7);
        right -= 22.0;
    }
    if let Some(d) = detail {
        let g = ui.painter().layout_no_wrap(d.to_string(), theme::body(11.0), c.text_tertiary);
        ui.painter().galley(egui::pos2(right - g.size().x, rect.center().y - g.size().y / 2.0), g.clone(), c.text_tertiary);
        right -= g.size().x + 10.0;
    }
    let galley = elided(ui, label, theme::body(12.5), c.text, right - x);
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, c.text);
    pointer(response, theme)
}

/// A small grey heading inside a popup menu.
pub fn menu_heading(ui: &mut Ui, theme: &Theme, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(egui::pos2(rect.left() + 9.0, rect.bottom() - 6.0), egui::Align2::LEFT_BOTTOM, text, theme::medium(11.0), theme.colors.text_tertiary);
}
