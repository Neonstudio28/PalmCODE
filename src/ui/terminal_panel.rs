//! Terminal surface: real PTY sessions rendered glyph by glyph.
//!
//! Input is routed as terminal bytes (not a text field), so interactive CLIs,
//! vim, progress bars and colour all behave the way they do in Terminal.app.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui;
use egui::{Color32, CornerRadius, FontFamily, FontId, Rect, Sense, Stroke, Vec2};

use crate::settings::TerminalSettings;
use crate::terminal::{TerminalOptions, TerminalSession};
use crate::theme::Theme;
use crate::ui::components;
use crate::ui::icon::Icon;

pub enum TerminalEvent {
    None,
    Info(String),
    Error(String, String),
}

pub struct TerminalPanel {
    sessions: Vec<TerminalSession>,
    active: usize,
    pub visible: bool,
    size: (u16, u16),
    focus_requested: bool,
}

impl Default for TerminalPanel {
    fn default() -> Self {
        Self {
            sessions: Vec::new(),
            active: 0,
            visible: false,
            size: (0, 0),
            focus_requested: false,
        }
    }
}

impl TerminalPanel {
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        self.focus_requested = self.visible;
    }

    pub fn show_panel(&mut self) {
        self.visible = true;
        self.focus_requested = true;
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    pub fn new_session(&mut self, root: &Path, settings: &TerminalSettings) {
        let env = settings
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Vec<_>>();
        match TerminalSession::spawn(TerminalOptions {
            shell: if settings.shell.trim().is_empty() {
                crate::native::login_shell()
            } else {
                settings.shell.clone()
            },
            cwd: root.to_path_buf(),
            env,
            cols: 100,
            rows: 24,
        }) {
            Ok(session) => {
                self.sessions.push(session);
                self.active = self.sessions.len() - 1;
                self.focus_requested = true;
            }
            Err(err) => {
                eprintln!("palm: terminal failed to start: {err}");
            }
        }
    }

    pub fn ensure_started(&mut self, root: &Path, settings: &TerminalSettings) {
        if self.sessions.is_empty() {
            self.new_session(root, settings);
        }
    }

    /// Run a command in the active shell, starting one if needed.
    pub fn run_command(&mut self, root: &Path, settings: &TerminalSettings, command: &str) {
        self.ensure_started(root, settings);
        self.show_panel();
        if let Some(session) = self.sessions.get_mut(self.active) {
            session.write(command.as_bytes());
            session.write(b"\r");
            session.reset_scroll();
        }
    }

    /// The tail of the active screen, for @terminal context.
    pub fn tail(&self, lines: usize) -> String {
        self.sessions
            .get(self.active)
            .map(|s| s.transcript(lines))
            .unwrap_or_default()
    }

    pub fn kill_active(&mut self) {
        if let Some(session) = self.sessions.get_mut(self.active) {
            session.kill();
        }
    }

    pub fn close_all(&mut self) {
        for mut session in self.sessions.drain(..) {
            session.kill();
        }
        self.active = 0;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        root: &Path,
        settings: &TerminalSettings,
    ) -> TerminalEvent {
        let mut event = TerminalEvent::None;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, CornerRadius::ZERO, theme.colors.editor_bg);
        ui.painter().hline(full.x_range(), full.top() + 0.5, Stroke::new(1.0_f32, theme.colors.border));

        if self.sessions.is_empty() {
            self.ensure_started(root, settings);
        }

        // ---- tab strip -----------------------------------------------------
        let tab_h = 30.0;
        let tabs_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), tab_h));
        ui.painter().rect_filled(tabs_rect, CornerRadius::ZERO, theme.colors.panel);
        ui.painter().hline(tabs_rect.x_range(), tabs_rect.bottom() - 0.5, Stroke::new(1.0_f32, theme.colors.hairline));
        let mut tab_ui = ui.new_child(egui::UiBuilder::new().max_rect(tabs_rect));
        tab_ui.horizontal_centered(|ui| {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            Icon::Terminal.paint(ui.painter(), r, theme.colors.text_tertiary, 1.5);
            ui.add_space(6.0);
            let mut close: Option<usize> = None;
            let mut select: Option<usize> = None;
            for i in 0..self.sessions.len() {
                let label = self.sessions[i].title();
                let font = crate::theme::body(12.0);
                let galley = ui.painter().layout_no_wrap(label.clone(), font.clone(), theme.colors.text_secondary);
                let w = (galley.size().x + 46.0).max(84.0);
                let (slot, resp) = ui.allocate_exact_size(Vec2::new(w, tab_h), Sense::click());
                let rect = slot.shrink2(Vec2::new(0.0, 4.0));
                let active = i == self.active;
                let t = components::hover_t(ui, theme, &resp);
                let fill = if active { theme.colors.hover } else { theme.alpha(theme.colors.hover, (160.0 * t) as u8) };
                if fill.a() > 0 {
                    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
                }
                let fg = if active { theme.colors.text } else { theme.mix(theme.colors.text_tertiary, theme.colors.text_secondary, t) };
                ui.painter().text(egui::pos2(rect.left() + 10.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font, fg);
                let x_rect = Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(16.0));
                let x_resp = ui.interact(x_rect, ui.id().with(("term-close", i)), Sense::click());
                if x_resp.hovered() {
                    ui.painter().rect_filled(x_rect, CornerRadius::same(4), theme.colors.hover);
                }
                if active || resp.hovered() || x_resp.hovered() {
                    Icon::Close.paint(ui.painter(), x_rect.shrink(3.5), theme.colors.text_tertiary, 1.4);
                }
                if x_resp.clicked() {
                    close = Some(i);
                } else if resp.clicked() {
                    select = Some(i);
                }
            }
            let add = components::icon_button(ui, theme, Icon::Plus, 24.0, false);
            if add.clicked() {
                self.new_session(root, settings);
                event = TerminalEvent::Info("New terminal".into());
            }
            if let Some(i) = select {
                self.active = i;
                self.focus_requested = true;
            }
            if let Some(i) = close {
                if self.sessions.len() > 1 {
                    let mut s = self.sessions.remove(i);
                    s.kill();
                    if self.active >= self.sessions.len() {
                        self.active = self.sessions.len() - 1;
                    } else if i < self.active {
                        self.active -= 1;
                    }
                } else {
                    self.sessions[0].kill();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                if components::icon_button(ui, theme, Icon::Close, 22.0, false)
                    .on_hover_text("Hide terminal")
                    .clicked()
                {
                    self.visible = false;
                }
                if components::icon_button(ui, theme, Icon::Trash, 22.0, false)
                    .on_hover_text("Clear")
                    .clicked()
                {
                    if let Some(s) = self.sessions.get_mut(self.active) {
                        s.clear();
                    }
                }
            });
        });

        if self.sessions.is_empty() {
            let msg_pos = egui::pos2(full.center().x, full.center().y);
            ui.painter().text(msg_pos, egui::Align2::CENTER_CENTER, "No terminal", FontId::new(12.0, FontFamily::Proportional), theme.colors.text_tertiary);
            return event;
        }

        // ---- screen --------------------------------------------------------
        let fs = settings.font_size.max(9.0);
        let char_w = (fs * 0.602).max(5.0);
        let row_h = (fs * 1.42).max(12.0);
        let grid_rect = Rect::from_min_max(
            egui::pos2(full.left(), tabs_rect.bottom()),
            full.max,
        );
        let cols = ((grid_rect.width() - 28.0) / char_w).floor().max(10.0) as u16;
        let rows = ((grid_rect.height() - 16.0) / row_h).floor().max(4.0) as u16;
        if (cols, rows) != self.size {
            self.size = (cols, rows);
            for s in &mut self.sessions {
                s.resize(cols, rows);
            }
        }

        let id = egui::Id::new("palm-terminal-grid");
        let resp = ui.interact(grid_rect, id, Sense::click());
        if resp.clicked() || self.focus_requested {
            resp.request_focus();
            self.focus_requested = false;
        }
        let focused = resp.has_focus();

        if focused {
            let events = ui.input(|i| i.events.clone());
            for ev in events {
                match ev {
                    egui::Event::Text(text) => {
                        if !text.is_empty() {
                            if let Some(s) = self.sessions.get_mut(self.active) {
                                s.paste(&text);
                            }
                        }
                    }
                    egui::Event::Paste(text) => {
                        if let Some(s) = self.sessions.get_mut(self.active) {
                            s.paste(&text);
                        }
                    }
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if modifiers.command {
                            continue;
                        }
                        let mut bytes: Vec<u8> = Vec::new();
                        if modifiers.ctrl {
                            if let Some(ch) = key_char(key) {
                                let c = ch.to_ascii_lowercase();
                                if c.is_ascii_lowercase() {
                                    bytes.push((c as u8) & 0x1f);
                                }
                            }
                        } else if modifiers.alt {
                            // Meta sends ESC-prefixed keys, matching Terminal.app.
                            if let Some(seq) = special_key(key) {
                                bytes.push(0x1b);
                                bytes.extend_from_slice(seq);
                            }
                        } else if let Some(seq) = special_key(key) {
                            bytes.extend_from_slice(seq);
                        }
                        if !bytes.is_empty() {
                            if let Some(s) = self.sessions.get_mut(self.active) {
                                s.write(&bytes);
                                s.reset_scroll();
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Mouse scrollback.
        if resp.hovered() {
            let (dx, dy) = ui.input(|i| (i.smooth_scroll_delta.x, i.smooth_scroll_delta.y));
            if dx != 0.0 || dy != 0.0 {
                if let Some(s) = self.sessions.get_mut(self.active) {
                    let delta = if dy != 0.0 { (dy / row_h).round() as i32 * 3 } else { 0 };
                    if delta != 0 {
                        s.scroll(delta);
                    }
                }
            }
        }

        if let Some(s) = self.sessions.get_mut(self.active) {
            let changed = s.poll();
            let alive = s.is_alive();
            let screen = s.screen();

            let origin = egui::pos2(grid_rect.left() + 14.0, grid_rect.top() + 8.0);
            let painter = ui.painter().with_clip_rect(grid_rect);
            let bg = theme.colors.editor_bg;
            let fg = theme.colors.text;

            for row in 0..rows {
                let y = origin.y + row as f32 * row_h;
                let mut col = 0u16;
                while col < cols {
                    let Some(cell) = screen.cell(row, col) else { break };
                    let fgc = cell.fgcolor();
                    let bgc = cell.bgcolor();
                    let inverse = cell.inverse();
                    let bold = cell.bold();
                    let italic = cell.italic();
                    let underline = cell.underline();
                    let mut fg_col = map_color(fgc, fg, theme);
                    let mut bg_col = map_color(bgc, bg, theme);
                    if inverse {
                        std::mem::swap(&mut fg_col, &mut bg_col);
                    }
                    let start = col;
                    let mut text = String::new();
                    while col < cols {
                        let Some(c) = screen.cell(row, col) else { break };
                        if c.fgcolor() != fgc || c.bgcolor() != bgc || c.inverse() != inverse || c.bold() != bold || c.italic() != italic || c.underline() != underline {
                            break;
                        }
                        let ch = c.contents();
                        if !ch.is_empty() {
                            text.push_str(&ch);
                        }
                        col += 1;
                    }
                    let x = origin.x + start as f32 * char_w;
                    let w = (col - start) as f32 * char_w;
                    if bg_col != bg && bg_col.a() > 0 {
                        painter.rect_filled(
                            Rect::from_min_size(egui::pos2(x, y), Vec2::new(w, row_h)),
                            CornerRadius::ZERO,
                            bg_col,
                        );
                    }
                    if !text.is_empty() {
                        let mut font = FontId::new(fs, FontFamily::Name("palm-mono".into()));
                        if bold {
                            font.size += 0.2;
                        }
                        let galley = painter.layout_no_wrap(text, font, fg_col);
                        let pos = egui::pos2(x, y + (row_h - galley.size().y) / 2.0);
                        if underline {
                            painter.hline(
                                pos.x..=(pos.x + galley.size().x),
                                pos.y + galley.size().y - 1.0,
                                Stroke::new(1.0_f32, fg_col),
                            );
                        }
                        painter.galley(pos, galley, fg_col);
                    }
                }
            }

            // Cursor
            if !screen.hide_cursor() {
                let (crow, ccol) = screen.cursor_position();
                if crow < rows && ccol < cols {
                    let x = origin.x + ccol as f32 * char_w;
                    let y = origin.y + crow as f32 * row_h;
                    let cursor_rect = Rect::from_min_size(egui::pos2(x, y), Vec2::new(char_w.max(3.0), row_h));
                    if focused {
                        painter.rect_filled(cursor_rect, CornerRadius::ZERO, theme.alpha(theme.colors.cursor, 170));
                    } else {
                        painter.rect_stroke(cursor_rect, CornerRadius::ZERO, Stroke::new(1.0_f32, theme.colors.cursor), egui::StrokeKind::Inside);
                    }
                }
            }

            if alive && (changed || focused) {
                ui.ctx().request_repaint_after(Duration::from_millis(if changed { 16 } else { 80 }));
            }
            if !alive {
                let code = s.exit_code().unwrap_or(-1);
                let y = grid_rect.bottom() - 18.0;
                painter.text(
                    egui::pos2(grid_rect.left() + 10.0, y),
                    egui::Align2::LEFT_CENTER,
                    format!("Process exited with code {code} · press ⌘J then + for a new shell"),
                    FontId::new(10.0, FontFamily::Proportional),
                    theme.colors.text_disabled,
                );
            }
        }

        let _ = char_w;
        event
    }
}

fn key_char(key: egui::Key) -> Option<char> {
    use egui::Key::*;
    Some(match key {
        A => 'a', B => 'b', C => 'c', D => 'd', E => 'e', F => 'f', G => 'g', H => 'h',
        I => 'i', J => 'j', K => 'k', L => 'l', M => 'm', N => 'n', O => 'o', P => 'p',
        Q => 'q', R => 'r', S => 's', T => 't', U => 'u', V => 'v', W => 'w', X => 'x',
        Y => 'y', Z => 'z',
        _ => return None,
    })
}

fn special_key(key: egui::Key) -> Option<&'static [u8]> {
    use egui::Key::*;
    Some(match key {
        Enter => b"\r",
        Backspace => b"\x7f",
        Tab => b"\t",
        Escape => b"\x1b",
        Delete => b"\x1b[3~",
        ArrowUp => b"\x1b[A",
        ArrowDown => b"\x1b[B",
        ArrowRight => b"\x1b[C",
        ArrowLeft => b"\x1b[D",
        Home => b"\x1b[H",
        End => b"\x1b[F",
        PageUp => b"\x1b[5~",
        PageDown => b"\x1b[6~",
        Insert => b"\x1b[2~",
        F1 => b"\x1bOP",
        F2 => b"\x1bOQ",
        F3 => b"\x1bOR",
        F4 => b"\x1bOS",
        F5 => b"\x1b[15~",
        F6 => b"\x1b[17~",
        F7 => b"\x1b[18~",
        F8 => b"\x1b[19~",
        F9 => b"\x1b[20~",
        F10 => b"\x1b[21~",
        F11 => b"\x1b[23~",
        F12 => b"\x1b[24~",
        _ => return None,
    })
}

fn map_color(color: vt100::Color, default: Color32, theme: &Theme) -> Color32 {
    match color {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => xterm_color(i, theme),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

fn xterm_color(i: u8, theme: &Theme) -> Color32 {
    const BASE: [Color32; 16] = [
        Color32::from_rgb(0, 0, 0),
        Color32::from_rgb(205, 49, 49),
        Color32::from_rgb(13, 188, 121),
        Color32::from_rgb(229, 229, 16),
        Color32::from_rgb(36, 114, 200),
        Color32::from_rgb(188, 63, 188),
        Color32::from_rgb(17, 168, 205),
        Color32::from_rgb(229, 229, 229),
        Color32::from_rgb(102, 102, 102),
        Color32::from_rgb(241, 76, 76),
        Color32::from_rgb(35, 209, 139),
        Color32::from_rgb(245, 245, 67),
        Color32::from_rgb(59, 142, 234),
        Color32::from_rgb(214, 112, 214),
        Color32::from_rgb(41, 184, 219),
        Color32::from_rgb(255, 255, 255),
    ];
    let i = i as usize;
    if i < 16 {
        if theme.dark {
            BASE[i]
        } else {
            // Darken the bright end for light backgrounds.
            let c = BASE[i];
            Color32::from_rgb((c.r() as f32 * 0.72) as u8, (c.g() as f32 * 0.72) as u8, (c.b() as f32 * 0.72) as u8)
        }
    } else if i < 232 {
        let i = i - 16;
        let r = i / 36;
        let g = (i % 36) / 6;
        let b = i % 6;
        let level = |v: usize| if v == 0 { 0 } else { 55 + v as u8 * 40 };
        Color32::from_rgb(level(r), level(g), level(b))
    } else {
        let v = 8 + (i - 232) as u8 * 10;
        Color32::from_rgb(v, v, v)
    }
}

#[allow(dead_code)]
fn _ensure_path(_: PathBuf) {}
