//! Palm's visual language.
//!
//! A deliberately small set of tokens, tuned for long editing sessions:
//! deep neutral surfaces, a single warm accent, and typography that lets the
//! code do the talking. Every surface is derived from three seeds — background,
//! foreground and accent — so theme presets and custom colours stay coherent.
//!
//! Typefaces (all SIL Open Font Licence 1.1, embedded from `assets/fonts/`):
//! Redaction 35 for titles, Funnel Display for headings, labels and buttons,
//! and Open Sans for running text. SF Mono stays the code face.

use std::sync::Arc;

use eframe::egui;
use egui::{Color32, CornerRadius, FontData, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};

use crate::settings::{AppearanceSettings, Density};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Appearance {
    System,
    Light,
    #[default]
    Dark,
}

impl Appearance {
    pub fn is_dark(self, ctx: &egui::Context) -> bool {
        match self {
            Appearance::System => ctx.style().visuals.dark_mode,
            Appearance::Light => false,
            Appearance::Dark => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }
}

/// A colour family for Palm's chrome. Each preset tints the neutral surfaces
/// and picks an accent; it applies in both light and dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ThemePreset {
    #[default]
    Palm,
    Graphite,
    Navy,
    Brown,
    Blue,
    Forest,
    HighContrast,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 7] = [
        ThemePreset::Palm,
        ThemePreset::Graphite,
        ThemePreset::Navy,
        ThemePreset::Brown,
        ThemePreset::Blue,
        ThemePreset::Forest,
        ThemePreset::HighContrast,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemePreset::Palm => "Palm",
            ThemePreset::Graphite => "Graphite",
            ThemePreset::Navy => "Navy",
            ThemePreset::Brown => "Brown",
            ThemePreset::Blue => "Blue",
            ThemePreset::Forest => "Forest",
            ThemePreset::HighContrast => "High contrast",
        }
    }

    /// (background, accent) for dark mode.
    fn dark_seeds(self) -> (Color32, Color32) {
        match self {
            ThemePreset::Palm => (rgb(19, 19, 19), rgb(235, 96, 64)),
            ThemePreset::Graphite => (rgb(22, 22, 24), rgb(176, 180, 190)),
            ThemePreset::Navy => (rgb(11, 15, 27), rgb(116, 150, 255)),
            ThemePreset::Brown => (rgb(22, 17, 14), rgb(214, 150, 92)),
            ThemePreset::Blue => (rgb(13, 17, 23), rgb(56, 139, 253)),
            ThemePreset::Forest => (rgb(12, 18, 15), rgb(96, 190, 132)),
            ThemePreset::HighContrast => (rgb(0, 0, 0), rgb(255, 128, 82)),
        }
    }

    /// (background, accent) for light mode.
    fn light_seeds(self) -> (Color32, Color32) {
        match self {
            ThemePreset::Palm => (rgb(246, 245, 242), rgb(214, 66, 38)),
            ThemePreset::Graphite => (rgb(242, 242, 244), rgb(82, 86, 96)),
            ThemePreset::Navy => (rgb(241, 243, 249), rgb(48, 82, 196)),
            ThemePreset::Brown => (rgb(247, 242, 236), rgb(150, 92, 44)),
            ThemePreset::Blue => (rgb(243, 246, 250), rgb(9, 105, 218)),
            ThemePreset::Forest => (rgb(242, 246, 242), rgb(30, 122, 70)),
            ThemePreset::HighContrast => (rgb(255, 255, 255), rgb(190, 50, 20)),
        }
    }

    fn high_contrast(self) -> bool {
        self == ThemePreset::HighContrast
    }

    /// (background, accent) used to draw the preset's preview tile.
    pub fn preview(self, dark: bool) -> (Color32, Color32) {
        if dark { self.dark_seeds() } else { self.light_seeds() }
    }
}

/// Which typeface a role uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontChoice {
    Redaction,
    FunnelDisplay,
    OpenSans,
    System,
}

impl FontChoice {
    pub const ALL: [FontChoice; 4] =
        [FontChoice::Redaction, FontChoice::FunnelDisplay, FontChoice::OpenSans, FontChoice::System];

    pub fn label(self) -> &'static str {
        match self {
            FontChoice::Redaction => "Redaction 35",
            FontChoice::FunnelDisplay => "Funnel Display",
            FontChoice::OpenSans => "Open Sans",
            FontChoice::System => "SF Pro (system)",
        }
    }

    /// Font-data keys for (regular, medium) weights.
    fn faces(self) -> (&'static str, &'static str) {
        match self {
            FontChoice::Redaction => ("redaction-35", "redaction-35-bold"),
            FontChoice::FunnelDisplay => ("funnel-display", "funnel-display-medium"),
            FontChoice::OpenSans => ("open-sans", "open-sans-semibold"),
            FontChoice::System => ("sf-pro", "sf-pro"),
        }
    }

    /// Optical size correction so every face sits at the same visual size.
    fn scale(self) -> f32 {
        match self {
            FontChoice::Redaction => 1.10,
            FontChoice::FunnelDisplay => 1.0,
            FontChoice::OpenSans => 0.94,
            FontChoice::System => 1.0,
        }
    }
}

/// Whether Palm animates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MotionPref {
    #[default]
    System,
    Reduce,
    Full,
}

impl MotionPref {
    pub fn label(self) -> &'static str {
        match self {
            MotionPref::System => "System",
            MotionPref::Reduce => "On",
            MotionPref::Full => "Off",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Colors {
    pub bg: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub elevated: Color32,
    pub composer: Color32,
    pub input: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub hairline: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub text_disabled: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub warm: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub info: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub cursor: Color32,
    pub editor_bg: Color32,
    pub editor_gutter: Color32,
    pub editor_current_line: Color32,
    pub tab_active: Color32,
    pub tab_inactive: Color32,
    /// Palm's brand palette, taken from its artwork: sky, sunset cloud,
    /// the lilac of the light beam, forest sage and warm sand. Used for
    /// meaning (reasoning levels, free models, states), never as surfaces.
    pub sky: Color32,
    pub sunset: Color32,
    pub lilac: Color32,
    pub sage: Color32,
    pub sand: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn lift(c: Color32, d: i16) -> Color32 {
    let ch = |v: u8| (v as i16 + d).clamp(0, 255) as u8;
    Color32::from_rgb(ch(c.r()), ch(c.g()), ch(c.b()))
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

/// Premultiplied translucent version of an opaque colour.
fn translucent(c: Color32, a: u8) -> Color32 {
    let k = a as u32;
    Color32::from_rgba_premultiplied(
        (c.r() as u32 * k / 255) as u8,
        (c.g() as u32 * k / 255) as u8,
        (c.b() as u32 * k / 255) as u8,
        a,
    )
}

fn luminance(c: Color32) -> f32 {
    (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0
}

/// Parse `#rgb`, `#rrggbb` (with or without `#`). Empty or invalid → `None`.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let s = text.trim().trim_start_matches('#');
    let expand = |c: char| c.to_digit(16).map(|v| (v * 17) as u8);
    match s.len() {
        3 => {
            let mut it = s.chars();
            Some(rgb(expand(it.next()?)?, expand(it.next()?)?, expand(it.next()?)?))
        }
        6 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some(rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
        }
        _ => None,
    }
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

impl Colors {
    /// Build a full palette from three seeds.
    fn derive(dark: bool, bg: Color32, text: Color32, accent: Color32, high_contrast: bool) -> Self {
        let on_accent = if luminance(accent) > 0.62 { rgb(18, 18, 18) } else { rgb(255, 250, 248) };
        if dark {
            let border_a = if high_contrast { 78 } else { 38 };
            Self {
                bg,
                sidebar: bg,
                panel: lift(bg, 7),
                elevated: lift(bg, 17),
                composer: lift(bg, 12),
                input: lift(bg, 9),
                border: translucent(Color32::WHITE, border_a),
                border_strong: translucent(Color32::WHITE, border_a + 20),
                hairline: translucent(Color32::WHITE, if high_contrast { 52 } else { 24 }),
                text,
                text_secondary: blend(text, bg, if high_contrast { 0.18 } else { 0.333 }),
                text_tertiary: blend(text, bg, if high_contrast { 0.36 } else { 0.567 }),
                text_disabled: blend(text, bg, 0.716),
                accent,
                accent_soft: translucent(accent, 40),
                accent_text: on_accent,
                warm: accent,
                danger: rgb(255, 107, 82),
                warning: rgb(233, 191, 143),
                success: rgb(117, 177, 110),
                info: rgb(120, 140, 255),
                selection: translucent(accent, 60),
                hover: translucent(Color32::WHITE, if high_contrast { 34 } else { 16 }),
                active: lift(bg, 21),
                cursor: rgb(240, 240, 245),
                editor_bg: lift(bg, 1),
                editor_gutter: bg,
                editor_current_line: translucent(Color32::WHITE, 14),
                tab_active: lift(bg, 14),
                tab_inactive: bg,
                sky: rgb(125, 184, 240),
                sunset: rgb(245, 154, 107),
                lilac: rgb(180, 163, 245),
                sage: rgb(143, 209, 158),
                sand: rgb(235, 199, 122),
            }
        } else {
            let border_a = if high_contrast { 64 } else { 18 };
            Self {
                bg,
                sidebar: lift(bg, -6),
                panel: lift(bg, 4),
                elevated: lift(bg, 10),
                composer: lift(bg, 10),
                input: lift(bg, 2),
                border: Color32::from_rgba_unmultiplied(0, 0, 0, border_a),
                border_strong: Color32::from_rgba_unmultiplied(0, 0, 0, border_a + 20),
                hairline: Color32::from_rgba_unmultiplied(0, 0, 0, if high_contrast { 40 } else { 12 }),
                text,
                text_secondary: blend(text, bg, if high_contrast { 0.15 } else { 0.31 }),
                text_tertiary: blend(text, bg, if high_contrast { 0.3 } else { 0.48 }),
                text_disabled: blend(text, bg, 0.62),
                accent,
                accent_soft: Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 30),
                accent_text: on_accent,
                warm: accent,
                danger: rgb(200, 51, 51),
                warning: rgb(173, 118, 34),
                success: rgb(35, 133, 83),
                info: rgb(49, 102, 183),
                selection: Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 52),
                hover: Color32::from_rgba_unmultiplied(0, 0, 0, if high_contrast { 18 } else { 12 }),
                active: Color32::from_rgba_unmultiplied(0, 0, 0, 16),
                cursor: blend(accent, rgb(0, 0, 0), 0.25),
                editor_bg: lift(bg, 6),
                editor_gutter: lift(bg, 3),
                editor_current_line: Color32::from_rgba_unmultiplied(0, 0, 0, 6),
                tab_active: lift(bg, 10),
                tab_inactive: lift(bg, -1),
                sky: rgb(38, 112, 186),
                sunset: rgb(196, 86, 38),
                lilac: rgb(104, 80, 206),
                sage: rgb(38, 128, 70),
                sand: rgb(150, 106, 18),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub preset: ThemePreset,
    pub colors: Colors,
    pub radius_small: u8,
    pub radius_medium: u8,
    pub radius_card: u8,
    /// The inset content card that holds every page (Hoplite-style).
    pub radius_content: u8,
    pub font_ui: &'static str,
    pub font_mono: &'static str,
    pub mono_size: f32,
    pub motion: f32,
    pub compact: bool,
    pub solid_overlays: bool,
    pub pointer_cursors: bool,
}

impl Theme {
    /// Resolve with default appearance preferences for the given mode.
    pub fn resolve(ctx: &egui::Context, appearance: Appearance, mono_size: f32) -> Self {
        let prefs = AppearanceSettings { mode: appearance, ..AppearanceSettings::default() };
        Self::resolve_with(ctx, &prefs, mono_size)
    }

    pub fn resolve_with(ctx: &egui::Context, prefs: &AppearanceSettings, mono_size: f32) -> Self {
        let dark = match prefs.mode {
            Appearance::System => ctx.input(|i| i.raw.system_theme) != Some(egui::Theme::Light),
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        let preset = prefs.preset;
        let (seed_bg, seed_accent) = if dark { preset.dark_seeds() } else { preset.light_seeds() };
        let default_text = match (dark, preset.high_contrast()) {
            (true, true) => rgb(255, 255, 255),
            (true, false) => rgb(237, 237, 237),
            (false, true) => rgb(0, 0, 0),
            (false, false) => rgb(26, 26, 28),
        };
        let bg = parse_hex(&prefs.background_hex).unwrap_or(seed_bg);
        let text = parse_hex(&prefs.foreground_hex).unwrap_or(default_text);
        let accent = parse_hex(&prefs.accent_hex).unwrap_or(seed_accent);
        let colors = Colors::derive(dark, bg, text, accent, preset.high_contrast());
        let motion = match prefs.motion {
            MotionPref::System => !crate::native::reduced_motion(),
            MotionPref::Reduce => false,
            MotionPref::Full => true,
        };
        Self {
            dark,
            preset,
            colors,
            radius_small: 8,
            radius_medium: 10,
            radius_card: 16,
            radius_content: 12,
            font_ui: "palm-ui",
            font_mono: "palm-mono",
            mono_size,
            motion: if motion { 1.0 } else { 0.0 },
            compact: prefs.density == Density::Compact,
            solid_overlays: prefs.reduce_transparency,
            pointer_cursors: prefs.pointer_cursors,
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        let c = &self.colors;
        visuals.panel_fill = c.panel;
        visuals.window_fill = c.elevated;
        visuals.extreme_bg_color = c.input;
        visuals.faint_bg_color = c.hover;
        visuals.code_bg_color = c.editor_bg;
        visuals.override_text_color = Some(c.text);
        visuals.window_stroke = Stroke::new(1.0_f32, c.border);
        visuals.window_corner_radius = CornerRadius::same(self.radius_card);
        visuals.menu_corner_radius = CornerRadius::same(10);
        visuals.selection.bg_fill = c.selection;
        visuals.selection.stroke = Stroke::new(1.0_f32, c.accent);
        visuals.hyperlink_color = c.accent;
        visuals.warn_fg_color = c.warning;
        visuals.error_fg_color = c.danger;
        visuals.window_shadow = egui::epaint::Shadow {
            offset: [0, 18],
            blur: 56,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.dark { 140 } else { 40 }),
        };
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if self.dark { 120 } else { 32 }),
        };
        visuals.slider_trailing_fill = true;
        visuals.interact_cursor = if self.pointer_cursors { Some(egui::CursorIcon::PointingHand) } else { None };
        visuals.text_cursor.stroke = Stroke::new(1.5_f32, c.accent);

        let radius = CornerRadius::same(self.radius_small);
        for (widget, fill) in [
            (&mut visuals.widgets.noninteractive, c.panel),
            (&mut visuals.widgets.inactive, c.input),
            (&mut visuals.widgets.hovered, c.elevated),
            (&mut visuals.widgets.active, c.active),
            (&mut visuals.widgets.open, c.input),
        ] {
            widget.corner_radius = radius;
            widget.fg_stroke = Stroke::new(1.0_f32, c.text_secondary);
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.expansion = 0.0;
        }
        visuals.widgets.hovered.weak_bg_fill = c.hover;
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, c.text);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, c.text_secondary);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, c.text);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, c.text);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, c.text);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, c.border);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, c.border);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, c.border_strong);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, c.accent);

        let mut style = (*ctx.style()).clone();
        style.visuals = visuals;
        style.spacing.item_spacing = if self.compact { egui::vec2(6.0, 4.0) } else { egui::vec2(8.0, 7.0) };
        style.spacing.button_padding = if self.compact { egui::vec2(8.0, 3.0) } else { egui::vec2(10.0, 5.0) };
        style.spacing.interact_size = egui::vec2(24.0, if self.compact { 22.0 } else { 24.0 });
        style.spacing.slider_width = 150.0;
        style.spacing.combo_width = 180.0;
        style.spacing.menu_margin = egui::Margin::same(6);
        // Overlay scrollbars, the way macOS draws them: invisible at rest,
        // a thin thumb while the pointer is in the pane, a full bar while
        // dragging. Nothing steals width from the editor or panels.
        let scroll = &mut style.spacing.scroll;
        scroll.floating = true;
        scroll.bar_width = 8.0;
        scroll.floating_width = 5.0;
        scroll.bar_inner_margin = 3.0;
        scroll.bar_outer_margin = 2.0;
        scroll.foreground_color = true;
        scroll.dormant_background_opacity = 0.0;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.active_handle_opacity = 0.28;
        scroll.interact_background_opacity = 0.06;
        scroll.interact_handle_opacity = 0.55;
        style.animation_time = 0.16 * self.motion;
        style.text_styles = [
            (TextStyle::Heading, display(19.0)),
            (TextStyle::Body, body(13.0)),
            (TextStyle::Monospace, mono(self.mono_size)),
            (TextStyle::Button, display(12.5)),
            (TextStyle::Small, body(11.0)),
        ]
        .into();
        ctx.set_style(style);
    }

    /// Animation duration scaled by the motion preference (0 when reduced).
    pub fn anim(&self, seconds: f32) -> f32 {
        seconds * self.motion
    }

    // ---- color helpers -------------------------------------------------

    /// `color` at `a`/255 of its own opacity. For an opaque colour that is
    /// simply alpha `a`; a translucent token (like `hover`) keeps its
    /// strength as the ceiling instead of turning solid.
    pub fn alpha(&self, color: Color32, a: u8) -> Color32 {
        let a32 = a as u32;
        Color32::from_rgba_premultiplied(
            (color.r() as u32 * a32 / 255) as u8,
            (color.g() as u32 * a32 / 255) as u8,
            (color.b() as u32 * a32 / 255) as u8,
            (color.a() as u32 * a32 / 255) as u8,
        )
    }

    pub fn mix(&self, a: Color32, b: Color32, t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0);
        Color32::from_rgba_unmultiplied(
            (a.r() as f32 * (1.0 - t) + b.r() as f32 * t) as u8,
            (a.g() as f32 * (1.0 - t) + b.g() as f32 * t) as u8,
            (a.b() as f32 * (1.0 - t) + b.b() as f32 * t) as u8,
            (a.a() as f32 * (1.0 - t) + b.a() as f32 * t) as u8,
        )
    }

    /// A subtle top-lit surface: useful for cards without heavy shadows.
    pub fn card_fill(&self) -> Color32 {
        self.colors.composer
    }

    /// The chrome colour around the inset content card.
    pub fn chrome(&self) -> Color32 {
        self.colors.sidebar
    }

    pub fn painter_text(
        &self,
        painter: &egui::Painter,
        pos: egui::Pos2,
        text: impl ToString,
        font: FontId,
        color: Color32,
    ) -> egui::Rect {
        let galley = painter.layout_no_wrap(text.to_string(), font, color);
        let rect = egui::Rect::from_min_size(pos, galley.size());
        painter.galley(pos, galley, color);
        rect
    }
}

// ---- typography ---------------------------------------------------------

pub const FAMILY_TITLE: &str = "palm-title";
pub const FAMILY_DISPLAY: &str = "palm-display";
pub const FAMILY_MEDIUM: &str = "palm-medium";
pub const FAMILY_MONO: &str = "palm-mono";

/// Geist's weights, used by the welcome screen (after the Apple "hello" loader).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geist {
    ExtraLight,
    Light,
    Regular,
    Medium,
}

impl Geist {
    const ALL: [Geist; 4] = [Geist::ExtraLight, Geist::Light, Geist::Regular, Geist::Medium];

    fn family(self) -> &'static str {
        match self {
            Geist::ExtraLight => "geist-extralight",
            Geist::Light => "geist-light",
            Geist::Regular => "geist",
            Geist::Medium => "geist-medium",
        }
    }
}

/// Geist at one weight.
pub fn geist(size: f32, weight: Geist) -> FontId {
    FontId::new(size, FontFamily::Name(weight.family().into()))
}

/// Large titles: brand, page and dialog titles (Redaction 35 by default).
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_TITLE.into()))
}

/// Headings, navigation labels and buttons (Funnel Display by default).
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_DISPLAY.into()))
}

/// Emphasised running text (Open Sans SemiBold by default).
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_MEDIUM.into()))
}

/// Running text (Open Sans by default).
pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Code.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_MONO.into()))
}

/// The typeface preferences that require re-installing fonts when changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontPrefs {
    pub title: FontChoice,
    pub display: FontChoice,
    pub body: FontChoice,
    pub size: f32,
}

impl FontPrefs {
    pub fn from_settings(prefs: &AppearanceSettings) -> Self {
        Self {
            title: prefs.title_font,
            display: prefs.display_font,
            body: prefs.body_font,
            size: prefs.ui_font_size.clamp(10.0, 18.0),
        }
    }
}

impl Default for FontPrefs {
    fn default() -> Self {
        Self::from_settings(&AppearanceSettings::default())
    }
}

macro_rules! font_asset {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/", $file))
    };
}

/// Install Palm's typefaces with the user's choices. The embedded faces always
/// exist; SF Pro / SF Mono are read from the system and used as fallbacks for
/// symbols (⌘ ⇧ ⌥ arrows) the Latin subsets do not carry.
pub fn install_fonts(ctx: &egui::Context, prefs: FontPrefs) {
    let mut fonts = egui::FontDefinitions::default();
    let default_fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // Text scale relative to Palm's 13 pt base size.
    let text_scale = prefs.size / 13.0;

    let embedded: [(&str, &'static [u8]); 12] = [
        ("redaction-35", font_asset!("Redaction35-Regular.ttf")),
        ("redaction-35-bold", font_asset!("Redaction35-Bold.ttf")),
        ("funnel-display", font_asset!("FunnelDisplay-Regular.ttf")),
        ("funnel-display-medium", font_asset!("FunnelDisplay-Medium.ttf")),
        ("open-sans", font_asset!("OpenSans-Regular.ttf")),
        ("open-sans-semibold", font_asset!("OpenSans-SemiBold.ttf")),
        ("open-sans-medium", font_asset!("OpenSans-Medium.ttf")),
        ("funnel-display-semibold", font_asset!("FunnelDisplay-SemiBold.ttf")),
        ("geist-extralight", font_asset!("Geist-ExtraLight.ttf")),
        ("geist-light", font_asset!("Geist-Light.ttf")),
        ("geist", font_asset!("Geist-Regular.ttf")),
        ("geist-medium", font_asset!("Geist-Medium.ttf")),
    ];
    let face_scale = |name: &str| -> f32 {
        if name.starts_with("redaction") {
            FontChoice::Redaction.scale()
        } else if name.starts_with("open-sans") {
            FontChoice::OpenSans.scale()
        } else if name.starts_with("geist") {
            1.0
        } else {
            FontChoice::FunnelDisplay.scale()
        }
    };
    for (name, bytes) in embedded {
        let tweak = egui::FontTweak { scale: face_scale(name) * text_scale, ..Default::default() };
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes).tweak(tweak)));
    }

    let system_ui = [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Avenir Next.ttc",
        "/System/Library/Fonts/Supplemental/HelveticaNeue.ttc",
    ];
    let system_mono = [
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Supplemental/Menlo.ttc",
        "/System/Library/Fonts/Supplemental/Andale Mono.ttf",
    ];
    let has_sf = system_ui.iter().find_map(|p| std::fs::read(p).ok()).map(|bytes| {
        let tweak = egui::FontTweak { scale: text_scale, ..Default::default() };
        fonts.font_data.insert("sf-pro".to_owned(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
    });
    let has_mono = system_mono.iter().find_map(|p| std::fs::read(p).ok()).map(|bytes| {
        fonts.font_data.insert("sf-mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
    });

    // Keyboard and UI symbols (⏎ ⌫ ⎋ ⇥ …) that the text faces lack.
    let has_symbols = std::fs::read("/System/Library/Fonts/Apple Symbols.ttf").ok().map(|bytes| {
        let tweak = egui::FontTweak { scale: text_scale, ..Default::default() };
        fonts.font_data.insert("apple-symbols".to_owned(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
    });

    // Every family falls back to SF Pro, Apple Symbols, then egui's bundled faces.
    let mut fallbacks: Vec<String> = Vec::new();
    if has_sf.is_some() {
        fallbacks.push("sf-pro".to_owned());
    }
    if has_symbols.is_some() {
        fallbacks.push("apple-symbols".to_owned());
    }
    fallbacks.extend(default_fallbacks.iter().cloned());

    let face = |choice: FontChoice, strong: bool| -> String {
        let (regular, medium) = choice.faces();
        let name = if strong { medium } else { regular };
        if name == "sf-pro" && has_sf.is_none() {
            "open-sans".to_owned()
        } else {
            name.to_owned()
        }
    };
    let chain = |first: String| -> Vec<String> {
        let mut list = vec![first.clone()];
        list.extend(fallbacks.iter().filter(|f| **f != first).cloned());
        list
    };

    let display_face = match prefs.display {
        FontChoice::FunnelDisplay => "funnel-display-medium".to_owned(),
        FontChoice::OpenSans => "open-sans-semibold".to_owned(),
        other => face(other, false),
    };
    fonts.families.insert(FontFamily::Proportional, chain(face(prefs.body, false)));
    fonts.families.insert(FontFamily::Name(FAMILY_MEDIUM.into()), chain(match prefs.body {
        FontChoice::OpenSans => "open-sans-semibold".to_owned(),
        FontChoice::FunnelDisplay => "funnel-display-semibold".to_owned(),
        other => face(other, true),
    }));
    fonts.families.insert(FontFamily::Name(FAMILY_DISPLAY.into()), chain(display_face));
    fonts.families.insert(FontFamily::Name(FAMILY_TITLE.into()), chain(face(prefs.title, false)));
    for weight in Geist::ALL {
        fonts.families.insert(FontFamily::Name(weight.family().into()), chain(weight.family().to_owned()));
    }
    // Legacy family name kept for any caller that still asks for it.
    fonts.families.insert(FontFamily::Name("palm-ui".into()), chain(face(prefs.body, false)));

    let mut mono_chain: Vec<String> = Vec::new();
    if has_mono.is_some() {
        mono_chain.push("sf-mono".to_owned());
    }
    mono_chain.extend(fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default());
    mono_chain.extend(fallbacks.iter().cloned());
    fonts.families.insert(FontFamily::Name(FAMILY_MONO.into()), mono_chain.clone());
    fonts.families.insert(FontFamily::Monospace, mono_chain);

    ctx.set_fonts(fonts);
}

/// The wallpaper's beam for a variant: where it enters on the left edge (as a
/// fraction of the height) and its slope. The launch sequence follows it.
pub fn beam_geometry(variant: u32) -> (f32, f32) {
    match variant {
        1 => (0.12, 0.40),
        2 => (-0.04, 0.58),
        _ => (0.04, 0.50),
    }
}

/// How strong the beam is at `fx` across the wallpaper (0..1): brightest near
/// its middle, windowed in from the left edge and out toward the right.
pub fn beam_strength(fx: f32) -> f32 {
    let ramp = |v: f32, a: f32, b: f32| ((v - a) / (b - a)).clamp(0.0, 1.0);
    let along = ramp(fx, 0.05, 0.32) * (1.0 - ramp(fx, 0.70, 1.02));
    let peak = (-(fx - 0.42).powi(2) / 0.10).exp();
    along * (0.35 + 0.65 * peak)
}

/// Generate a Palm wallpaper: a deep, quiet field with a single diagonal
/// blade of cool light and a warm rim along its lower edge — the same visual
/// DNA as the composer. Variants only shift the beam's angle and origin.
pub fn wallpaper_image(width: usize, height: usize, dark: bool, variant: u32) -> egui::ColorImage {
    let w = width.max(2);
    let h = height.max(2);
    let mut pixels = Vec::with_capacity(w * h * 4);

    // Cheap, deterministic hash noise.
    let hash = |x: u32, y: u32| -> f32 {
        let mut n = x.wrapping_mul(374761393).wrapping_add(y.wrapping_mul(668265263));
        n = (n ^ (n >> 13)).wrapping_mul(1274126177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
    };
    let smooth = |x: u32, y: u32| -> f32 {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let x0 = (fx * 40.0) as u32;
        let y0 = (fy * 24.0) as u32;
        let tx = fx * 40.0 - x0 as f32;
        let ty = fy * 24.0 - y0 as f32;
        let s = |t: f32| t * t * (3.0 - 2.0 * t);
        let a = hash(x0, y0);
        let b = hash(x0 + 1, y0);
        let c = hash(x0, y0 + 1);
        let d = hash(x0 + 1, y0 + 1);
        let (sx, sy) = (s(tx), s(ty));
        (a * (1.0 - sx) + b * sx) * (1.0 - sy) + (c * (1.0 - sx) + d * sx) * sy
    };

    let (beam_x0, beam_slope) = beam_geometry(variant);
    let ramp = |v: f32, a: f32, b: f32| ((v - a) / (b - a)).clamp(0.0, 1.0);

    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            // Aspect-corrected coordinates.
            let px = (fx - 0.5) * (w as f32 / h as f32);
            let py = fy - 0.5;
            let grain = (hash(x as u32, y as u32) - 0.5) * if dark { 5.0 } else { 3.0 };

            let (mut r, mut g, mut b) = if dark {
                (6.0, 8.0, 14.0)
            } else {
                (243.0, 241.0, 236.0)
            };

            // The beam: a diagonal blade of cool light. Brightest near its
            // middle, windowed in from the left edge and out toward the right.
            let dist = fy - (beam_x0 + fx * beam_slope);
            let strength = beam_strength(fx);
            let core = (-(dist / 0.028).powi(2)).exp();
            let wash = (-(dist / 0.11).powi(2)).exp();
            let hot = strength * strength;
            if dark {
                r += hot * core * 168.0 + strength * wash * 20.0;
                g += hot * core * 182.0 + strength * wash * 25.0;
                b += hot * core * 205.0 + strength * wash * 38.0;

                // The warm rim hugging the blade's lower edge.
                let rim = (-(((dist - 0.048) / 0.022).powi(2))).exp();
                r += hot * rim * 126.0;
                g += hot * rim * 66.0;
                b += hot * rim * 24.0;
            } else {
                // On paper there is no headroom to add light, so the blade
                // is drawn in colour: a cool blue wash, a white core, and
                // the same warm rim along its lower edge.
                r -= strength * wash * 42.0;
                g -= strength * wash * 23.0;
                b += strength * wash * 7.0;
                r += hot * core * 58.0;
                g += hot * core * 40.0;
                b += hot * core * 14.0;
                let rim = (-(((dist - 0.048) / 0.022).powi(2))).exp();
                r += hot * rim * 40.0;
                g -= hot * rim * 20.0;
                b -= hot * rim * 58.0;
            }

            // Ambient cool air above the beam, so the top half is never flat.
            let amb = (-(((px + 0.20) / 0.74).powi(2) + ((py + 0.24) / 0.55).powi(2))).exp();
            if dark {
                r += amb * 16.0;
                g += amb * 22.0;
                b += amb * 36.0;
            } else {
                r += amb * 4.0;
                g += amb * 5.0;
                b += amb * 8.0;
            }

            // A barely-there cool lift behind the composer, grounding the card.
            let hx = if variant == 1 { 0.10 } else { -0.08 };
            let halo = (-(((px - hx) / 0.42).powi(2) + ((py - 0.06) / 0.30).powi(2))).exp();
            if dark {
                r += halo * 7.0;
                g += halo * 11.0;
                b += halo * 19.0;
            }

            // The field sinks toward the bottom, grounding the chrome.
            let depth = ramp(fy, 0.50, 1.0);
            let sink = depth * depth * if dark { 0.58 } else { 0.05 };
            r *= 1.0 - sink;
            g *= 1.0 - sink;
            b *= 1.0 - sink;

            let band = (r + g + b) / 3.0;
            let dither = if band < 20.0 { grain * 0.6 } else { grain };
            let fog = smooth(x as u32, y as u32) * 1.4;
            r += dither + fog;
            g += dither + fog;
            b += dither + fog;

            pixels.push(r.clamp(0.0, 255.0) as u8);
            pixels.push(g.clamp(0.0, 255.0) as u8);
            pixels.push(b.clamp(0.0, 255.0) as u8);
            pixels.push(255);
        }
    }

    egui::ColorImage::from_rgba_unmultiplied([w, h], &pixels)
}

/// Light, directional border used to separate stacked surfaces.
pub fn hairline(ui: &egui::Ui, rect: egui::Rect, color: Color32) {
    ui.painter().hline(
        rect.left()..=rect.right(),
        rect.bottom() + 0.5,
        Stroke::new(1.0_f32, color),
    );
}


/// Side of the repeating grain tile, in pixels.
/// Hoplite's home textures, measured from its window at 2x:
///
/// * **Film**: still, fine grain about one point across, light and dark specks
///   at a near-constant strength, so it still shows over dark areas.
/// * **Static**: re-rolled every frame; noise smeared sideways over a few
///   pixels with faint scanlines about 2.2 pt apart; strength follows the
///   brightness underneath, so it all but vanishes in the shadows.
/// * **Dither**: a still lattice of dark dots on a 3 pt grid, 1.5 pt across,
///   blended like an overlay: strongest in the upper mid-tones, invisible in
///   deep shadow and in highlights.
///
/// Tiles are built in physical pixels for the current scale so every texel
/// lands on exactly one screen pixel.
pub struct GrainTile {
    pub image: egui::ColorImage,
    /// Tile size in physical pixels.
    pub size: [usize; 2],
    /// Vertical period that animated offsets must respect (scanlines).
    pub y_period: usize,
}

fn xorshift(seed: u64) -> impl FnMut() -> f32 {
    let mut s = seed | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f32 / (1u64 << 53) as f32
    }
}

/// A signed texel: positive lightens (white), negative darkens (black).
/// `v` is already scaled to 0..1 alpha.
fn signed_texel(v: f32) -> Color32 {
    let a = (v.abs() * 255.0).round().clamp(0.0, 255.0) as u8;
    if v >= 0.0 {
        Color32::from_rgba_premultiplied(a, a, a, a)
    } else {
        Color32::from_rgba_premultiplied(0, 0, 0, a)
    }
}

pub fn grain_tile(choice: crate::settings::TextureChoice, ppp: f32) -> GrainTile {
    use crate::settings::TextureChoice;
    let ppp = ppp.clamp(1.0, 4.0);
    match choice {
        TextureChoice::Film => {
            // Gaussian-ish noise on a ~1 pt lattice, bilinearly smoothed to
            // physical pixels so specks are soft but small.
            let n = 256usize;
            let cell = ppp.max(1.0);
            let cells = (n as f32 / cell).ceil() as usize + 1;
            let mut rand = xorshift(0x9E37_79B9_7F4A_7C15);
            let grid: Vec<f32> = (0..cells * cells).map(|_| (rand() + rand() + rand() + rand()) / 2.0 - 1.0).collect();
            let at = |gx: usize, gy: usize| grid[(gy % cells) * cells + gx % cells];
            let mut px = Vec::with_capacity(n * n);
            for y in 0..n {
                for x in 0..n {
                    let fx = x as f32 / cell;
                    let fy = y as f32 / cell;
                    let (ix, iy) = (fx as usize, fy as usize);
                    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
                    let a = at(ix, iy) * (1.0 - tx) + at(ix + 1, iy) * tx;
                    let b = at(ix, iy + 1) * (1.0 - tx) + at(ix + 1, iy + 1) * tx;
                    let v = a * (1.0 - ty) + b * ty;
                    // ≈ 4–5 levels of standard deviation at full strength.
                    px.push(signed_texel(v * 0.1));
                }
            }
            GrainTile { image: egui::ColorImage { size: [n, n], pixels: px }, size: [n, n], y_period: 1 }
        }
        TextureChoice::Static => {
            let period = (2.2 * ppp).round().max(2.0) as usize;
            let w = 256usize;
            let h = period * (256 / period).max(8);
            let run = (2.5 * ppp).round().max(2.0) as usize; // sideways smear, ~5 px at 2x
            let mut rand = xorshift(0xD1B5_4A32_D192_ED03);
            let mut px = Vec::with_capacity(w * h);
            for y in 0..h {
                let knots: Vec<f32> = (0..=w / run + 1).map(|_| rand() * 2.0 - 1.0).collect();
                // Scanlines: the first row of each period sits a touch darker.
                let line = if y % period == 0 { -0.35 } else { 0.0 };
                for x in 0..w {
                    let k = x / run;
                    let t = (x % run) as f32 / run as f32;
                    let t = t * t * (3.0 - 2.0 * t);
                    let v = knots[k] * (1.0 - t) + knots[k + 1] * t + line;
                    px.push(signed_texel(v * 0.022));
                }
            }
            GrainTile { image: egui::ColorImage { size: [w, h], pixels: px }, size: [w, h], y_period: period }
        }
        TextureChoice::Dither => {
            // One dot per 3 pt cell; the tile holds a whole number of cells so
            // the lattice repeats without a seam.
            let pitch = 3.0 * ppp;
            let cells = (256.0 / pitch).round().max(4.0);
            let n = (cells * pitch).round() as usize;
            let pitch = n as f32 / cells;
            let r = 0.75 * ppp; // 1.5 pt dot
            let mut px = Vec::with_capacity(n * n);
            for y in 0..n {
                for x in 0..n {
                    // Distance from the pixel centre to the nearest dot centre.
                    let cx = (x as f32 + 0.5) % pitch - pitch / 2.0;
                    let cy = (y as f32 + 0.5) % pitch - pitch / 2.0;
                    let d = (cx * cx + cy * cy).sqrt();
                    let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                    px.push(signed_texel(-cover));
                }
            }
            GrainTile { image: egui::ColorImage { size: [n, n], pixels: px }, size: [n, n], y_period: 1 }
        }
    }
}

/// How strongly a texture shows over a background of luminance `l` (0..1),
/// as a 0..1 multiplier of the tile's alpha.
pub fn grain_strength(choice: crate::settings::TextureChoice, l: f32) -> f32 {
    use crate::settings::TextureChoice;
    let l = l.clamp(0.0, 1.0);
    match choice {
        // 2.4 levels in the dark, 4.2 in the light.
        TextureChoice::Film => 0.55 + 0.45 * l,
        // Proportional to what's underneath (0.7 dark → 2.0 light levels).
        TextureChoice::Static => (0.12 + 0.88 * l).powf(1.1),
        // Overlay-like: peaks near l = 0.83 at about −15 levels, gone at the ends.
        TextureChoice::Dither => {
            let (a, b) = (2.5f32, 0.5f32);
            let peak = (a / (a + b)).powf(a) * (b / (a + b)).powf(b);
            (l.powf(a) * (1.0 - l).powf(b) / peak) * 0.072
        }
    }
}

#[cfg(test)]
mod texture_tests {
    use super::*;
    use crate::settings::TextureChoice;

    #[test]
    fn dither_is_a_three_point_lattice() {
        let tile = grain_tile(TextureChoice::Dither, 2.0);
        let [n, _] = tile.size;
        // 6 px pitch at 2x: dot centres are dark, cell corners clear.
        let a = |x: usize, y: usize| tile.image.pixels[y * n + x].a();
        assert_eq!(n % 6, 0);
        assert!(a(2, 2) > 200 && a(8, 8) > 200, "dot centres");
        assert_eq!(a(5, 5), 0, "gaps between dots");
    }

    #[test]
    fn dither_blends_like_overlay() {
        let s = |l| grain_strength(TextureChoice::Dither, l);
        assert!(s(0.0) < 0.001 && s(1.0) < 0.001);
        assert!(s(0.83) > s(0.5) && s(0.83) > s(0.97));
        // About fifteen levels darker at its peak.
        let levels = s(0.83) * 0.83 * 255.0;
        assert!((12.0..18.0).contains(&levels), "{levels}");
    }

    #[test]
    fn static_follows_brightness_and_film_does_not() {
        let st = |l| grain_strength(TextureChoice::Static, l);
        let fi = |l| grain_strength(TextureChoice::Film, l);
        assert!(st(0.9) / st(0.1) > 3.0);
        assert!(fi(0.9) / fi(0.1) < 2.0);
        let tile = grain_tile(TextureChoice::Static, 2.0);
        assert_eq!(tile.size[1] % tile.y_period, 0, "scanlines repeat seamlessly");
    }

    #[test]
    fn old_off_setting_opens_on_dither() {
        let t: TextureChoice = serde_json::from_str("\"Off\"").unwrap();
        assert_eq!(t, TextureChoice::Dither);
    }
}

#[cfg(test)]
mod alpha_tests {
    #[test]
    fn alpha_scales_translucent_tokens_instead_of_making_them_solid() {
        let ctx = egui::Context::default();
        let theme = super::Theme::resolve(&ctx, super::Appearance::Light, 13.0);
        let faint = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 12);
        assert_eq!(theme.alpha(faint, 255).a(), faint.a());
        let opaque = egui::Color32::from_rgb(200, 100, 50);
        assert_eq!(theme.alpha(opaque, 128).a(), 128);
    }
}

#[cfg(test)]
mod glyph_tests {
    use super::*;

    /// Every symbol the interface prints must exist in the font chain, or it
    /// renders as an empty box.
    #[test]
    fn interface_symbols_have_glyphs() {
        let ctx = egui::Context::default();
        install_fonts(&ctx, FontPrefs::from_settings(&crate::settings::AppearanceSettings::default()));
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let symbols = "⌘⇧⌥⌃↩↵⏎…·→←↑↓−—–×≈•✓";
        for family in [body(13.0), display(13.0), medium(13.0), mono(13.0)] {
            for ch in symbols.chars() {
                let ok = ctx.fonts(|f| f.has_glyph(&family, ch));
                assert!(ok, "missing glyph {ch:?} in {family:?}");
            }
        }
    }
}
