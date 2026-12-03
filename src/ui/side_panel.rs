//! The panel beside a conversation, in the spirit of Cursor's agent window:
//! the conversation stays in the middle and the panel on the right holds
//! tabs you open from its launcher — Changes, Browser, Terminal, Files,
//! Canvas and Side Chat. The launcher lists the tabs already open, then
//! what the project offers ("On palm"). Files open read-only; the agent
//! does the editing, and "IDE ↗" hands the project to Palm IDE.

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

use crate::app::{PalmApp, ToastKind};
use crate::theme::{self, Theme};
use crate::ui::ai_panel::{self, AiPanelState};
use crate::ui::code::{self, Lang};
use crate::ui::components;
use crate::ui::diff::{DiffAction, DiffView};
use crate::ui::explorer::ExplorerEvent;
use crate::ui::git_panel::GitEvent;
use crate::ui::icon::Icon;

pub const MIN_WIDTH: f32 = 300.0;
const HEADER_H: f32 = 40.0;
/// Larger files are not previewed; open them in an editor instead.
const MAX_PREVIEW_BYTES: u64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum PanelTab {
    #[default]
    Changes,
    Browser,
    Terminal,
    Files,
    Canvas,
    SideChat,
}

impl PanelTab {
    /// In the launcher's order.
    pub const ALL: [PanelTab; 6] = [PanelTab::Changes, PanelTab::Browser, PanelTab::Terminal, PanelTab::Files, PanelTab::Canvas, PanelTab::SideChat];

    pub fn label(self) -> &'static str {
        match self {
            PanelTab::Changes => "Changes",
            PanelTab::Browser => "Browser",
            PanelTab::Terminal => "Terminal",
            PanelTab::Files => "Files",
            PanelTab::Canvas => "Canvas",
            PanelTab::SideChat => "Side Chat",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            PanelTab::Changes => Icon::FileDiff,
            PanelTab::Browser => Icon::Globe,
            PanelTab::Terminal => Icon::SquareTerminal,
            PanelTab::Files => Icon::File,
            PanelTab::Canvas => Icon::Brush,
            PanelTab::SideChat => Icon::MessageCircle,
        }
    }
}

/// A file shown read-only in the Files tab.
pub struct FilePreview {
    pub path: PathBuf,
    pub text: Result<String, String>,
    /// 1-based line to bring into view.
    pub line: Option<usize>,
    scrolled: bool,
}

impl FilePreview {
    pub fn load(path: PathBuf, line: Option<usize>) -> Self {
        let text = match std::fs::metadata(&path) {
            Err(e) => Err(format!("Couldn't read this file: {e}")),
            Ok(meta) if meta.is_dir() => Err("This is a folder.".to_string()),
            Ok(meta) if meta.len() > MAX_PREVIEW_BYTES => {
                Err(format!("This file is {:.1} MB, too large to preview. Open it in your editor.", meta.len() as f64 / 1_000_000.0))
            }
            Ok(_) => match std::fs::read(&path) {
                Err(e) => Err(format!("Couldn't read this file: {e}")),
                Ok(bytes) => String::from_utf8(bytes).map_err(|_| "This looks like a binary file, so there's nothing to preview.".to_string()),
            },
        };
        Self { path, text, line, scrolled: false }
    }
}

/// One line drawn on the canvas, in canvas coordinates.
#[derive(Clone)]
pub struct Sketch {
    points: Vec<Pos2>,
    color: usize,
    width: f32,
}

/// A whiteboard for the project: sketch a layout or a flow next to the chat.
#[derive(Default)]
pub struct Canvas {
    strokes: Vec<Sketch>,
    undone: Vec<Sketch>,
    drawing: Option<Sketch>,
    color: usize,
    thick: bool,
    /// How far the board is panned.
    offset: Vec2,
}

pub struct SidePanel {
    pub open: bool,
    /// The tabs open in the panel, left to right.
    pub tabs: Vec<PanelTab>,
    /// The tab showing (when `tabs` has it).
    pub tab: PanelTab,
    pub width: f32,
    pub preview: Option<FilePreview>,
    pub canvas: Canvas,
    /// A second conversation that never touches the thread in the middle.
    pub side_chat: AiPanelState,
    pub side_input: String,
}

impl Default for SidePanel {
    fn default() -> Self {
        Self {
            open: false,
            tabs: Vec::new(),
            tab: PanelTab::Changes,
            width: 440.0,
            preview: None,
            canvas: Canvas::default(),
            side_chat: AiPanelState::default(),
            side_input: String::new(),
        }
    }
}

impl SidePanel {
    pub fn reset(&mut self) {
        self.preview = None;
    }

    /// The tab on screen, or `None` while the launcher shows.
    pub fn showing(&self) -> Option<PanelTab> {
        self.tabs.contains(&self.tab).then_some(self.tab)
    }

    /// Close `tab`, moving to its neighbour (or the launcher).
    pub fn close_tab(&mut self, tab: PanelTab) {
        let Some(i) = self.tabs.iter().position(|t| *t == tab) else { return };
        self.tabs.remove(i);
        if self.tab == tab {
            if let Some(next) = self.tabs.get(i).or_else(|| self.tabs.get(i.wrapping_sub(1))).copied() {
                self.tab = next;
            }
        }
    }
}

/// What a launcher pick asks for.
enum Launch {
    Open(PanelTab),
}

impl PalmApp {
    /// Open the panel on `tab`, adding it to the open tabs. The panel needs
    /// a project.
    pub fn open_panel(&mut self, tab: PanelTab) {
        if self.workspace.is_none() {
            self.show_toast(ToastKind::Info, "Open a project first".into(), Some("Changes, files and the terminal belong to a project.".into()));
            return;
        }
        if self.nav == crate::app::Nav::Settings || self.nav == crate::app::Nav::Threads || self.nav == crate::app::Nav::Automations {
            self.nav = crate::app::Nav::Home;
        }
        self.panel.open = true;
        if !self.panel.tabs.contains(&tab) {
            self.panel.tabs.push(tab);
        }
        self.panel.tab = tab;
        if tab == PanelTab::Terminal {
            self.start_terminal();
        }
    }

    /// Show or hide the panel (⌥⌘B). With no tab open it shows the launcher.
    pub fn toggle_panel(&mut self) {
        if self.panel.open {
            self.panel.open = false;
        } else if let Some(tab) = self.panel.showing() {
            self.open_panel(tab);
        } else if self.workspace.is_some() {
            self.panel.open = true;
            if matches!(self.nav, crate::app::Nav::Settings | crate::app::Nav::Threads | crate::app::Nav::Automations) {
                self.nav = crate::app::Nav::Home;
            }
        } else {
            self.open_panel(PanelTab::Changes);
        }
    }

    /// ⌘J: the Terminal tab, or close the panel if it is already showing.
    pub fn toggle_terminal(&mut self) {
        if self.panel.open && self.panel.showing() == Some(PanelTab::Terminal) {
            self.panel.open = false;
        } else {
            self.open_panel(PanelTab::Terminal);
        }
    }

    fn start_terminal(&mut self) {
        if let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) {
            let settings = self.store.settings.terminal.clone();
            self.studio.terminal.ensure_started(&root, &settings);
        }
    }

    /// Show a file read-only in the Files tab, optionally at a line.
    pub fn preview_file(&mut self, path: PathBuf, line: Option<usize>) {
        if let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) {
            self.studio.explorer.reveal(&path, &root);
        }
        self.panel.preview = Some(FilePreview::load(path, line));
        self.open_panel(PanelTab::Files);
    }

    /// Hand the project (or a file in it) to an installed editor. `None`
    /// uses the editor picked last time, or the first one installed.
    pub fn open_in_editor(&mut self, editor: Option<&str>, path: Option<&Path>) {
        let Some(target) = path.map(Path::to_path_buf).or_else(|| self.workspace.as_ref().map(|w| w.root.clone())) else {
            self.show_toast(ToastKind::Info, "Open a project first".into(), None);
            return;
        };
        let installed = crate::native::installed_editors();
        let chosen = editor
            .map(str::to_string)
            .or_else(|| Some(self.store.settings.editor.open_in.clone()).filter(|e| installed.contains(&e.as_str())))
            .or_else(|| installed.first().map(|e| e.to_string()));
        match chosen {
            Some(app) => match crate::native::open_in_app(&app, &target) {
                Ok(()) => {
                    if self.store.settings.editor.open_in != app {
                        self.store.settings.editor.open_in = app;
                        self.store.dirty = true;
                    }
                }
                Err(e) => self.show_toast(ToastKind::Error, "Couldn't open the editor".into(), Some(e)),
            },
            None => crate::native::reveal_in_finder(&target),
        }
    }

    /// Work the panels do every frame, whether or not they are on screen.
    pub fn tick_panels(&mut self, ctx: &egui::Context) {
        self.poll_side_chat();
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else { return };
        if let Some(event) = self.studio.git.tick(ctx) {
            self.handle_git_event(event, &root);
        }
        if let Some(mut diff) = self.studio.diff.take() {
            match diff.tick(ctx) {
                Some((path, line)) => self.preview_file(root.join(path), line),
                None => self.studio.diff = Some(diff),
            }
        }
    }

    pub(crate) fn handle_git_event(&mut self, event: GitEvent, root: &Path) {
        match event {
            GitEvent::OpenFile { path, .. } => self.preview_file(root.join(path), None),
            GitEvent::ShowDiff { path, staged } => {
                let untracked = self
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.status.changes.iter().any(|c| c.path == path && c.kind == crate::core::git::ChangeKind::Untracked));
                self.studio.diff = Some(DiffView::load(&self.rt, root.to_path_buf(), path, staged, untracked));
            }
            GitEvent::Refresh => self.refresh_git_status(),
            GitEvent::Toast { ok, message, detail } => {
                self.show_toast(if ok { ToastKind::Success } else { ToastKind::Error }, message, detail);
                self.refresh_git_status();
            }
        }
    }

    // ---- side chat: the agent, run against a second conversation --------

    /// Run `f` with the side chat standing in for the main conversation, so
    /// the agent plumbing (sending, events, approvals) serves it unchanged.
    fn with_side_chat<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        std::mem::swap(&mut self.studio.ai, &mut self.panel.side_chat);
        let out = f(self);
        std::mem::swap(&mut self.studio.ai, &mut self.panel.side_chat);
        out
    }

    fn poll_side_chat(&mut self) {
        if self.panel.side_chat.run.is_some() {
            self.with_side_chat(|app| app.poll_agent());
        }
    }

    fn send_side_chat(&mut self, text: String) {
        self.with_side_chat(|app| app.submit_prompt(text));
    }

    /// Draw the panel into `rect` (the right part of the content card).
    pub fn show_side_panel(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let theme = self.theme.clone();
        let c = theme.colors.clone();
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else {
            self.panel.open = false;
            return;
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, c.panel);
        ui.painter().vline(rect.left(), rect.y_range(), Stroke::new(1.0_f32, c.hairline));

        // Drag the left edge to resize.
        let handle = Rect::from_min_size(egui::pos2(rect.left() - 3.0, rect.top()), Vec2::new(6.0, rect.height()));
        let drag = ui.interact(handle, egui::Id::new("palm-side-panel-resize"), Sense::drag());
        if drag.hovered() || drag.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if drag.dragged() {
            self.panel.width = (self.panel.width - drag.drag_delta().x).max(MIN_WIDTH);
        }

        // ---- header: the open tabs, "+" for the launcher, close
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER_H));
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0_f32, c.hairline));
        let changes = self.workspace.as_ref().map(|w| w.status.changes.len()).unwrap_or(0);
        let showing = self.panel.showing();
        let mut x = header.left() + 8.0;
        let mut pick: Option<PanelTab> = None;
        let mut close_tab: Option<PanelTab> = None;
        let room = header.right() - 40.0 - 34.0;
        for tab in self.panel.tabs.clone() {
            let label_g = ui.painter().layout_no_wrap(tab.label().to_string(), theme::medium(12.5), c.text);
            let count = (tab == PanelTab::Changes && changes > 0).then(|| changes.to_string());
            let count_w = count.as_ref().map(|n| components::badge_width(ui.painter(), &theme, n, 9.5) + 5.0).unwrap_or(0.0);
            let w = 32.0 + label_g.size().x + count_w + 26.0;
            if x + w > room {
                break;
            }
            let r = Rect::from_min_size(egui::pos2(x, header.top() + 7.0), Vec2::new(w, HEADER_H - 14.0));
            let resp = ui.interact(r, egui::Id::new(("palm-side-tab", tab)), Sense::click());
            let active = showing == Some(tab);
            let t = components::hover_t(ui, &theme, &resp);
            if active {
                ui.painter().rect_filled(r, CornerRadius::same(7), c.hover);
            } else if t > 0.0 {
                ui.painter().rect_filled(r, CornerRadius::same(7), theme.alpha(c.hover, (160.0 * t) as u8));
            }
            let fg = if active { c.text } else { theme.mix(c.text_tertiary, c.text_secondary, t) };
            tab.icon().paint(ui.painter(), Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), Vec2::splat(13.0)), fg, 1.5);
            let label_g = ui.painter().layout_no_wrap(tab.label().to_string(), theme::medium(12.5), fg);
            let label_w = label_g.size().x;
            ui.painter().galley(egui::pos2(r.left() + 30.0, r.center().y - label_g.size().y / 2.0), label_g, fg);
            if let Some(n) = count {
                components::paint_badge(ui.painter(), &theme, r.left() + 30.0 + label_w + 5.0, r.center().y, &n, c.sunset, 9.5);
            }
            // A small × closes the tab; it shows on the active tab and on hover.
            let xr = Rect::from_center_size(egui::pos2(r.right() - 12.0, r.center().y), Vec2::splat(16.0));
            let x_resp = ui.interact(xr, egui::Id::new(("palm-side-tab-close", tab)), Sense::click());
            let show_x = active || resp.hovered() || x_resp.hovered();
            if show_x {
                if x_resp.hovered() {
                    ui.painter().rect_filled(xr, CornerRadius::same(4), c.hover);
                }
                Icon::Close.paint(ui.painter(), xr.shrink(3.5), if x_resp.hovered() { c.text } else { c.text_tertiary }, 1.6);
            }
            if show_x && components::pointer(x_resp, &theme).on_hover_text("Close tab").clicked() {
                close_tab = Some(tab);
            } else if components::pointer(resp, &theme).clicked() {
                pick = Some(tab);
            }
            x += w + 2.0;
        }

        // "+": the launcher, as a menu.
        let plus = Rect::from_center_size(egui::pos2(x + 14.0, header.center().y), Vec2::splat(26.0));
        let plus_resp = ui.interact(plus, egui::Id::new("palm-side-plus"), Sense::click());
        let menu_id = egui::Id::new("palm-side-launcher");
        let menu_open = ui.memory(|m| m.is_popup_open(menu_id));
        components::paint_icon_button(ui, &theme, plus, &plus_resp, Icon::Plus, menu_open);
        let plus_resp = components::pointer(plus_resp, &theme).on_hover_text("Open a tab");
        if plus_resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(menu_id));
        }
        let mut launch: Option<Launch> = None;
        egui::popup::popup_below_widget(ui, menu_id, &plus_resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(250.0);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
            if let Some(l) = self.launcher_list(ui, &theme, 250.0) {
                launch = Some(l);
            }
        });

        let close = Rect::from_center_size(egui::pos2(header.right() - 22.0, header.center().y), Vec2::splat(26.0));
        let close_resp = ui.interact(close, egui::Id::new("palm-side-close"), Sense::click());
        components::paint_icon_button(ui, &theme, close, &close_resp, Icon::PanelRight, false);
        if components::pointer(close_resp, &theme).on_hover_text("Hide panel  ⌥⌘B").clicked() {
            self.panel.open = false;
        }

        if let Some(tab) = close_tab {
            self.panel.close_tab(tab);
        }
        if let Some(tab) = pick {
            if Some(tab) == showing {
                // Clicking the active tab again goes back to its top level.
                match tab {
                    PanelTab::Files => self.panel.preview = None,
                    PanelTab::Changes => self.studio.diff = None,
                    _ => {}
                }
            }
            self.open_panel(tab);
        }

        // ---- body
        let body = Rect::from_min_max(egui::pos2(rect.left() + 1.0, header.bottom()), rect.max);
        let showing = self.panel.showing();
        let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body).id_salt(("palm-side-body", showing)));
        body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
        match showing {
            None => {
                // No tab open: the launcher fills the panel.
                let col_w = (body.width() - 48.0).clamp(220.0, 300.0);
                let col = Rect::from_min_size(egui::pos2(body.center().x - col_w / 2.0, body.top() + 28.0), Vec2::new(col_w, body.height() - 28.0));
                let mut c_ui = body_ui.new_child(egui::UiBuilder::new().max_rect(col).layout(egui::Layout::top_down(egui::Align::Min)));
                c_ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                if let Some(l) = self.launcher_list(&mut c_ui, &theme, col_w) {
                    launch = Some(l);
                }
            }
            Some(PanelTab::Changes) => self.show_changes_tab(&mut body_ui, &theme, &root),
            Some(PanelTab::Files) => self.show_files_tab(&mut body_ui, &theme, &root),
            Some(PanelTab::Terminal) => {
                self.start_terminal();
                self.studio.terminal.visible = true;
                let settings = self.store.settings.terminal.clone();
                let _ = self.studio.terminal.show(&mut body_ui, &theme, &root, &settings);
                // The terminal's own close button closes its tab.
                if !self.studio.terminal.visible {
                    self.panel.close_tab(PanelTab::Terminal);
                }
            }
            Some(PanelTab::Browser) => self.show_browser_panel(&mut body_ui, &theme),
            Some(PanelTab::Canvas) => show_canvas(&mut self.panel.canvas, &mut body_ui, &theme),
            Some(PanelTab::SideChat) => self.show_side_chat(&mut body_ui, &theme),
        }

        match launch {
            Some(Launch::Open(tab)) => self.open_panel(tab),
            None => {}
        }
    }

    /// The launcher, as in Cursor: the tabs already open, then what the
    /// project offers, each with its icon. Changes shows the lines changed.
    fn launcher_list(&mut self, ui: &mut egui::Ui, theme: &Theme, width: f32) -> Option<Launch> {
        let c = &theme.colors;
        let mut out = None;
        let project = self.workspace.as_ref().map(|w| w.name.clone()).unwrap_or_else(|| "this project".into());
        let (added, removed, files) = self.workspace.as_ref().map(|w| (w.status.added, w.status.removed, w.status.changes.len())).unwrap_or((0, 0, 0));
        let heading = |ui: &mut egui::Ui, text: &str| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
            ui.painter().text(egui::pos2(r.left() + 10.0, r.center().y + 2.0), egui::Align2::LEFT_CENTER, text, theme::medium(11.5), c.text_tertiary);
        };
        if !self.panel.tabs.is_empty() {
            heading(ui, "Open Tabs");
            for tab in self.panel.tabs.clone() {
                if launcher_row(ui, theme, ("open", tab), tab.icon(), tab.label(), &[], width).clicked() {
                    out = Some(Launch::Open(tab));
                }
            }
            ui.add_space(6.0);
        }
        heading(ui, &format!("On {project}"));
        for tab in PanelTab::ALL {
            let mut trail: Vec<(String, Color32)> = Vec::new();
            if tab == PanelTab::Changes {
                if added > 0 {
                    trail.push((format!("+{added}"), c.success));
                }
                if removed > 0 {
                    trail.push((format!("\u{2212}{removed}"), c.danger));
                }
                if trail.is_empty() && files > 0 {
                    trail.push((format!("{files} file{}", if files == 1 { "" } else { "s" }), c.text_tertiary));
                }
            }
            if tab == PanelTab::SideChat && self.panel.side_chat.running {
                trail.push(("working".into(), c.text_tertiary));
            }
            if launcher_row(ui, theme, ("project", tab), tab.icon(), tab.label(), &trail, width).clicked() {
                out = Some(Launch::Open(tab));
            }
        }
        out
    }

    /// Side Chat: a quick conversation with the agent beside the main one.
    /// It shares the project but not the thread, so asking something here
    /// never derails the work in the middle.
    fn show_side_chat(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let c = &theme.colors;
        let full = ui.max_rect();
        let input_h = 96.0;
        let composer = Rect::from_min_max(egui::pos2(full.left() + 12.0, full.bottom() - input_h - 12.0), egui::pos2(full.right() - 12.0, full.bottom() - 12.0));
        let list = Rect::from_min_max(full.min, egui::pos2(full.right(), composer.top() - 6.0));
        let width = (list.width() - 28.0).max(160.0);

        let mut copied: Option<String> = None;
        let mut retry = false;
        let mut approve: Option<(u64, bool)> = None;
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list));
        list_ui.set_clip_rect(list.intersect(ui.clip_rect()));
        let chat = &mut self.panel.side_chat;
        let stick = chat.scroll_to_bottom || chat.running;
        let mut landing = false;
        if chat.messages.is_empty() {
            list_ui.add_space(list.height() * 0.28);
            list_ui.vertical_centered(|ui| {
                Icon::MessageCircle.paint(ui.painter(), Rect::from_center_size(egui::pos2(list.center().x, ui.cursor().top() + 12.0), Vec2::splat(22.0)), c.text_tertiary, 1.5);
                ui.add_space(32.0);
                ui.label(egui::RichText::new("Side Chat").font(theme::medium(14.0)).color(c.text));
                ui.add_space(2.0);
                ui.add(egui::Label::new(egui::RichText::new("Ask a quick question without derailing the thread in the middle.").font(theme::body(12.5)).color(c.text_tertiary)).wrap());
            });
        } else {
            egui::ScrollArea::vertical().id_salt("palm-side-chat-scroll").auto_shrink([false, false]).stick_to_bottom(stick).show(&mut list_ui, |ui| {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let running = chat.running;
                        let count = chat.messages.len();
                        let last_reply = chat.messages.iter().rposition(|m| !m.user);
                        for (i, m) in chat.messages.iter_mut().enumerate() {
                            if m.user {
                                crate::ui::thread::user_bubble(ui, theme, m, width);
                                ui.add_space(14.0);
                            } else {
                                let id = egui::Id::new(("palm-side-reply", i));
                                let working = running && i + 1 == count;
                                landing |= crate::ui::thread::assistant(ui, theme, m, id, width, working, Some(i) == last_reply, &mut copied, &mut retry);
                                ui.add_space(20.0);
                            }
                        }
                        if let Some(request) = chat.approval.clone() {
                            ai_panel::approval_card(ui, theme, &request, chat.run.is_some(), &mut approve);
                            ui.add_space(12.0);
                        }
                        if let Some((title, detail)) = chat.error.clone() {
                            ai_panel::error_card(ui, theme, &title, detail.as_deref());
                            ui.add_space(12.0);
                        }
                        ui.add_space(10.0);
                    });
                });
            });
        }
        chat.scroll_to_bottom = landing;
        if let Some(text) = copied {
            ui.ctx().copy_text(text);
        }
        if retry {
            if let Some(prompt) = chat.last_prompt.clone() {
                self.panel.side_input = prompt;
            }
        }
        if let Some((rid, ok)) = approve {
            if let Some(run) = &self.panel.side_chat.run {
                if ok {
                    run.approve(rid)
                } else {
                    run.deny(rid)
                }
            }
            self.panel.side_chat.approval = None;
        }

        // The composer: Enter sends, Shift+Enter starts a new line.
        let running = self.panel.side_chat.running;
        ui.painter().rect(composer, CornerRadius::same(14), c.composer, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
        let input_id = egui::Id::new("palm-side-chat-input");
        let focused = ui.ctx().memory(|m| m.has_focus(input_id));
        let enter = focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let text_rect = Rect::from_min_max(composer.min + Vec2::new(12.0, 10.0), egui::pos2(composer.right() - 12.0, composer.bottom() - 36.0));
        let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
        egui::ScrollArea::vertical().id_salt("palm-side-chat-input-scroll").max_height(text_rect.height()).show(&mut text_ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.panel.side_input)
                    .id(input_id)
                    .frame(false)
                    .desired_width(text_rect.width())
                    .desired_rows(2)
                    .font(theme::body(13.0))
                    .text_color(c.text)
                    .hint_text(egui::RichText::new("Ask anything about this project…").color(c.text_tertiary)),
            );
        });
        let send = Rect::from_center_size(egui::pos2(composer.right() - 22.0, composer.bottom() - 20.0), Vec2::splat(26.0));
        let send_resp = ui.interact(send, egui::Id::new("palm-side-chat-send"), Sense::click());
        let empty = self.panel.side_input.trim().is_empty();
        let t = components::hover_t(ui, theme, &send_resp);
        let fill = if running { c.text } else if empty { theme.alpha(c.text, 40) } else { c.accent };
        ui.painter().circle_filled(send.center(), 13.0 + t, fill);
        let glyph = if running { Icon::Stop } else { Icon::ArrowUp };
        glyph.paint(ui.painter(), Rect::from_center_size(send.center(), Vec2::splat(13.0)), if running { c.panel } else { c.accent_text }, 2.0);
        let clicked = components::pointer(send_resp, theme).on_hover_text(if running { "Stop" } else { "Send  ↩" }).clicked();
        ui.painter().text(
            egui::pos2(composer.left() + 14.0, composer.bottom() - 20.0),
            egui::Align2::LEFT_CENTER,
            "Separate from the thread",
            theme::body(11.0),
            c.text_tertiary,
        );
        if running && clicked {
            self.panel.side_chat.stop();
        } else if !running && (clicked || enter) && !empty {
            let text = std::mem::take(&mut self.panel.side_input);
            self.send_side_chat(text);
            ui.ctx().memory_mut(|m| m.request_focus(input_id));
        }
    }

    fn show_changes_tab(&mut self, ui: &mut egui::Ui, theme: &Theme, root: &Path) {
        if let Some(mut diff) = self.studio.diff.take() {
            match diff.show(ui, theme, root) {
                Some(DiffAction::Close) => {}
                Some(DiffAction::OpenFile { path, line }) => self.preview_file(root.join(path), line),
                None => self.studio.diff = Some(diff),
            }
            return;
        }
        let status = self.workspace.as_ref().map(|w| w.status.clone()).unwrap_or_default();
        let rt = self.rt.clone();
        if let Some(event) = self.studio.git.show(ui, theme, root, &status, &rt) {
            self.handle_git_event(event, root);
        }
    }

    fn show_files_tab(&mut self, ui: &mut egui::Ui, theme: &Theme, root: &Path) {
        if self.panel.preview.is_some() {
            self.show_preview(ui, theme, root);
            return;
        }
        if let Some(event) = self.studio.explorer.show(ui, theme, root, None::<&Path>) {
            match event {
                ExplorerEvent::Open(path) | ExplorerEvent::CreateFile(path) => self.preview_file(path, None),
                ExplorerEvent::Reveal(path) => crate::native::reveal_in_finder(&path),
                ExplorerEvent::CopyPath(path) => {
                    ui.ctx().copy_text(path.display().to_string());
                    self.show_toast(ToastKind::Info, "Copied path".into(), None);
                }
                ExplorerEvent::Refresh => self.studio.explorer.refresh(),
            }
        }
    }

    fn show_preview(&mut self, ui: &mut egui::Ui, theme: &Theme, root: &Path) {
        let c = &theme.colors;
        let full = ui.max_rect();
        let Some(preview) = self.panel.preview.as_mut() else { return };

        // Header: back, path, open in editor.
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), 38.0));
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0_f32, c.hairline));
        let back = Rect::from_center_size(egui::pos2(bar.left() + 20.0, bar.center().y), Vec2::splat(26.0));
        let back_resp = ui.interact(back, egui::Id::new("palm-preview-back"), Sense::click());
        components::paint_icon_button(ui, theme, back, &back_resp, Icon::ArrowLeft, false);
        let back_clicked = components::pointer(back_resp, theme).on_hover_text("Back to files").clicked();
        let open = Rect::from_center_size(egui::pos2(bar.right() - 20.0, bar.center().y), Vec2::splat(26.0));
        let open_resp = ui.interact(open, egui::Id::new("palm-preview-open"), Sense::click());
        components::paint_icon_button(ui, theme, open, &open_resp, Icon::External, false);
        let editor = crate::native::installed_editors().first().copied();
        let open_tip = match editor {
            Some(_) => "Open in your editor".to_string(),
            None => "Show in Finder".to_string(),
        };
        let open_clicked = components::pointer(open_resp, theme).on_hover_text(open_tip).clicked();
        let rel = preview.path.strip_prefix(root).unwrap_or(&preview.path).display().to_string();
        let g = components::elided(ui, &rel, theme::medium(12.5), c.text_secondary, (bar.width() - 90.0).max(40.0));
        ui.painter().galley(egui::pos2(back.right() + 6.0, bar.center().y - g.size().y / 2.0), g, c.text_secondary);
        ui.painter().text(
            egui::pos2(open.left() - 6.0, bar.center().y),
            egui::Align2::RIGHT_CENTER,
            "Read-only",
            theme::body(11.0),
            c.text_tertiary,
        );

        let body = Rect::from_min_max(egui::pos2(full.left(), bar.bottom()), full.max);
        let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body));
        body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
        match &preview.text {
            Err(message) => {
                body_ui.add_space(28.0);
                body_ui.vertical_centered(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(message).font(theme::body(12.5)).color(c.text_tertiary)).wrap());
                });
            }
            Ok(text) => {
                let lang = Lang::from_path(&preview.path);
                let size = (self.store.settings.editor.font_size - 0.5).clamp(10.0, 20.0);
                let font = egui::FontId::new(size, egui::FontFamily::Name("palm-mono".into()));
                let row_h = (size * self.store.settings.editor.line_height.clamp(1.2, 2.0)).round();
                let lines: Vec<&str> = text.split('\n').collect();
                let digits = lines.len().to_string().len().max(2) as f32;
                let gutter = 14.0 + digits * size * 0.62;
                let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
                let content_w = (gutter + 12.0 + longest * size * 0.62 + 24.0).max(body.width());
                let mut area = egui::ScrollArea::both().id_salt(("palm-preview", &preview.path)).auto_shrink([false, false]);
                if !preview.scrolled {
                    let target = preview.line.map(|l| ((l.saturating_sub(1)) as f32 * row_h - body.height() * 0.3).max(0.0)).unwrap_or(0.0);
                    area = area.vertical_scroll_offset(target).horizontal_scroll_offset(0.0);
                    preview.scrolled = true;
                }
                let highlight = preview.line;
                area.show_rows(&mut body_ui, row_h, lines.len(), |ui, range| {
                    for i in range {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(content_w, row_h), Sense::hover());
                        if highlight == Some(i + 1) {
                            ui.painter().rect_filled(r, CornerRadius::ZERO, theme.alpha(c.sand, 30));
                        }
                        ui.painter().text(
                            egui::pos2(r.left() + gutter - 4.0, r.center().y),
                            egui::Align2::RIGHT_CENTER,
                            (i + 1).to_string(),
                            font.clone(),
                            c.text_disabled,
                        );
                        let line = lines[i].trim_end_matches('\r').replace('\t', "    ");
                        let job = code::highlight_line(&line, lang, &font, c, theme.dark, row_h, f32::INFINITY);
                        let galley = ui.painter().layout_job(job);
                        ui.painter().galley(egui::pos2(r.left() + gutter + 12.0, r.center().y - galley.size().y / 2.0), galley, c.text);
                    }
                });
            }
        }

        if back_clicked {
            self.panel.preview = None;
        } else if open_clicked {
            let path = self.panel.preview.as_ref().map(|p| p.path.clone());
            match editor {
                Some(_) => self.open_in_editor(None, path.as_deref()),
                None => {
                    if let Some(path) = path {
                        crate::native::reveal_in_finder(&path);
                    }
                }
            }
        }
    }
}

/// One row of the launcher: icon, label and, for Changes, the line counts.
fn launcher_row(ui: &mut egui::Ui, theme: &Theme, salt: impl std::hash::Hash, icon: Icon, label: &str, trail: &[(String, Color32)], width: f32) -> egui::Response {
    let c = &theme.colors;
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    let resp = ui.interact(r, ui.id().with(("palm-launcher-row", salt)), Sense::click());
    let t = components::hover_t(ui, theme, &resp);
    if t > 0.0 {
        ui.painter().rect_filled(r, CornerRadius::same(7), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    icon.paint(ui.painter(), Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), Vec2::splat(15.0)), theme.mix(c.text_tertiary, c.text_secondary, t), 1.5);
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(13.0), c.text);
    let mut x = r.left() + 36.0 + g.size().x + 8.0;
    ui.painter().galley(egui::pos2(r.left() + 36.0, r.center().y - g.size().y / 2.0), g, c.text);
    for (text, color) in trail {
        let g = ui.painter().layout_no_wrap(text.clone(), theme::medium(12.5), *color);
        let w = g.size().x;
        ui.painter().galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, *color);
        x += w + 6.0;
    }
    components::pointer(resp, theme)
}

/// The canvas inks, from Palm's palette.
fn ink(theme: &Theme, i: usize) -> Color32 {
    let c = &theme.colors;
    [c.text, c.sunset, c.sky, c.sage, c.lilac, c.sand][i % 6]
}

/// Canvas: drag to draw, right-drag to pan.
fn show_canvas(canvas: &mut Canvas, ui: &mut egui::Ui, theme: &Theme) {
    let c = &theme.colors;
    let full = ui.max_rect();
    let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), 40.0));
    ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0_f32, c.hairline));

    // Inks.
    for i in 0..6 {
        let center = egui::pos2(bar.left() + 22.0 + i as f32 * 24.0, bar.center().y);
        let r = Rect::from_center_size(center, Vec2::splat(22.0));
        let resp = ui.interact(r, egui::Id::new(("palm-canvas-ink", i)), Sense::click());
        let t = components::hover_t(ui, theme, &resp);
        if canvas.color == i {
            ui.painter().circle_stroke(center, 9.5, Stroke::new(1.5_f32, c.text_secondary));
        }
        ui.painter().circle_filled(center, 6.0 + t, ink(theme, i));
        if components::pointer(resp, theme).clicked() {
            canvas.color = i;
        }
    }
    // Pen size.
    let pen = Rect::from_center_size(egui::pos2(bar.left() + 22.0 + 6.0 * 24.0 + 10.0, bar.center().y), Vec2::new(30.0, 24.0));
    let pen_resp = ui.interact(pen, egui::Id::new("palm-canvas-pen"), Sense::click());
    let t = components::hover_t(ui, theme, &pen_resp);
    if t > 0.0 {
        ui.painter().rect_filled(pen, CornerRadius::same(6), theme.alpha(c.hover, (255.0 * t) as u8));
    }
    let pw = if canvas.thick { 5.0 } else { 2.0 };
    ui.painter().line_segment([pen.left_center() + Vec2::new(8.0, 0.0), pen.right_center() - Vec2::new(8.0, 0.0)], Stroke::new(pw, c.text_secondary));
    if components::pointer(pen_resp, theme).on_hover_text(if canvas.thick { "Thin pen" } else { "Thick pen" }).clicked() {
        canvas.thick = !canvas.thick;
    }
    // Undo, redo, clear.
    let mut right = bar.right() - 20.0;
    let mut button = |ui: &mut egui::Ui, icon: Icon, tip: &str, enabled: bool, key: &str| -> bool {
        let r = Rect::from_center_size(egui::pos2(right, bar.center().y), Vec2::splat(26.0));
        right -= 28.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(key));
        if !enabled {
            child.disable();
        }
        let resp = child.interact(r, egui::Id::new(("palm-canvas", key)), Sense::click());
        components::paint_icon_button(&child, theme, r, &resp, icon, false);
        enabled && components::pointer(resp, theme).on_hover_text(tip).clicked()
    };
    if button(ui, Icon::Trash, "Clear the canvas", !canvas.strokes.is_empty(), "clear") {
        canvas.undone = std::mem::take(&mut canvas.strokes);
        canvas.undone.reverse();
    }
    if button(ui, Icon::Refresh, "Redo", !canvas.undone.is_empty(), "redo") {
        if let Some(s) = canvas.undone.pop() {
            canvas.strokes.push(s);
        }
    }
    if button(ui, Icon::RotateCcw, "Undo", !canvas.strokes.is_empty(), "undo") {
        if let Some(s) = canvas.strokes.pop() {
            canvas.undone.push(s);
        }
    }

    // The board: a dot grid that pans with the drawing.
    let board = Rect::from_min_max(egui::pos2(full.left(), bar.bottom()), full.max);
    let painter = ui.painter().with_clip_rect(board.intersect(ui.clip_rect()));
    let step = 22.0;
    let dot = theme.alpha(c.text, if theme.dark { 26 } else { 34 });
    let ox = canvas.offset.x.rem_euclid(step);
    let oy = canvas.offset.y.rem_euclid(step);
    let mut y = board.top() + oy;
    while y < board.bottom() {
        let mut x = board.left() + ox;
        while x < board.right() {
            painter.circle_filled(egui::pos2(x, y), 1.0, dot);
            x += step;
        }
        y += step;
    }
    let resp = ui.interact(board, egui::Id::new("palm-canvas-board"), Sense::click_and_drag());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if resp.dragged_by(egui::PointerButton::Secondary) { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Crosshair });
    }
    let origin = board.min.to_vec2() + canvas.offset;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.drag_started_by(egui::PointerButton::Primary) || (resp.clicked() && canvas.drawing.is_none()) {
            canvas.drawing = Some(Sketch { points: vec![pos - origin], color: canvas.color, width: pw });
        } else if resp.dragged_by(egui::PointerButton::Primary) {
            if let Some(d) = canvas.drawing.as_mut() {
                let p = pos - origin;
                if d.points.last().is_none_or(|last| last.distance(p) > 1.2) {
                    d.points.push(p);
                }
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Secondary) || resp.dragged_by(egui::PointerButton::Middle) {
        canvas.offset += resp.drag_delta();
    }
    if resp.drag_stopped() || resp.clicked() {
        if let Some(d) = canvas.drawing.take() {
            canvas.strokes.push(d);
            canvas.undone.clear();
        }
    }

    for s in canvas.strokes.iter().chain(canvas.drawing.iter()) {
        let color = ink(theme, s.color);
        let pts: Vec<Pos2> = s.points.iter().map(|p| *p + origin).collect();
        if pts.len() == 1 {
            painter.circle_filled(pts[0], s.width / 2.0 + 0.5, color);
        } else {
            crate::ui::motion::round_line(&painter, &pts, s.width, color);
        }
    }
    if canvas.strokes.is_empty() && canvas.drawing.is_none() {
        painter.text(board.center() - Vec2::new(0.0, 10.0), egui::Align2::CENTER_CENTER, "Sketch a layout, a flow or an idea", theme::medium(13.0), c.text_tertiary);
        painter.text(board.center() + Vec2::new(0.0, 10.0), egui::Align2::CENTER_CENTER, "Drag to draw · right-drag to move the board", theme::body(11.5), c.text_disabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_tab_moves_to_its_neighbour_then_the_launcher() {
        let mut p = SidePanel { tabs: vec![PanelTab::Changes, PanelTab::Terminal, PanelTab::Canvas], tab: PanelTab::Terminal, ..Default::default() };
        assert_eq!(p.showing(), Some(PanelTab::Terminal));
        p.close_tab(PanelTab::Terminal);
        assert_eq!(p.showing(), Some(PanelTab::Canvas), "the tab to the right takes its place");
        p.close_tab(PanelTab::Canvas);
        assert_eq!(p.showing(), Some(PanelTab::Changes), "then the one to the left");
        p.close_tab(PanelTab::Changes);
        assert_eq!(p.showing(), None, "with nothing open the launcher shows");
    }

    #[test]
    fn the_launcher_lists_what_cursor_lists() {
        let labels: Vec<&str> = PanelTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Changes", "Browser", "Terminal", "Files", "Canvas", "Side Chat"]);
    }
}
