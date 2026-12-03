//! Search: chats, files and actions in one keyboard-first list, in the
//! spirit of Cursor's agent window. ⌘K opens everything, ⌘P files, ⇧⌘P
//! actions and ⌘T symbols; the tabs under the field switch between them.

use eframe::egui;
use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

use crate::ai::permissions::AgentMode;
use crate::theme::{self, Theme};
use crate::ui::components;
use crate::ui::icon::Icon;
use crate::ui::side_panel::PanelTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteMode {
    All,
    Chats,
    Files,
    Commands,
    Symbols,
}

impl PaletteMode {
    const TABS: [PaletteMode; 4] = [PaletteMode::All, PaletteMode::Chats, PaletteMode::Files, PaletteMode::Commands];

    fn tab_label(self) -> &'static str {
        match self {
            PaletteMode::All => "All",
            PaletteMode::Chats => "Chats",
            PaletteMode::Files => "Files",
            PaletteMode::Commands => "Actions",
            PaletteMode::Symbols => "Symbols",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            PaletteMode::All => "Search chats, files, and actions…",
            PaletteMode::Chats => "Search chats…",
            PaletteMode::Files => "Search files by name…",
            PaletteMode::Commands => "Search actions…",
            PaletteMode::Symbols => "Search symbols…",
        }
    }
}

#[derive(Debug, Clone)]
pub enum PaletteAction {
    OpenFile(String),
    OpenSymbol { path: String, line: usize },
    OpenChat(String),
    GoToFile,
    GoToSymbol,
    SearchChats,
    NewThread,
    FocusComposer,
    SetMode(AgentMode),
    Dictate,
    OpenProject,
    CloneRepository,
    CloseProject,
    OpenInEditor,
    OpenInIde,
    ShowPanel(PanelTab),
    TogglePanel,
    ToggleTerminal,
    NewTerminal,
    ToggleSidebar,
    CycleTheme,
    RebuildIndex,
    OpenSettings,
    Customize,
    StageAll,
    Commit,
    ConnectProvider,
}

/// What the palette searches, gathered by the app each frame it is open.
pub struct PaletteData<'a> {
    pub files: &'a [String],
    pub symbols: &'a [(String, String, usize)],
    /// (thread id, title, age)
    pub chats: &'a [(String, String, String)],
    pub mode: AgentMode,
    pub has_project: bool,
}

struct Command {
    group: &'static str,
    label: &'static str,
    hint: &'static str,
    icon: Icon,
    /// Only offered while a project is open.
    project: bool,
    action: fn() -> PaletteAction,
}

const COMMANDS: &[Command] = &[
    Command { group: "Agent", label: "New Thread", hint: "⌘N", icon: Icon::SquarePen, project: false, action: || PaletteAction::NewThread },
    Command { group: "Agent", label: "Focus Composer", hint: "⌘L", icon: Icon::Message, project: false, action: || PaletteAction::FocusComposer },
    Command { group: "Agent", label: "Search Chats…", hint: "", icon: Icon::Threads, project: false, action: || PaletteAction::SearchChats },
    Command { group: "Agent", label: "Dictate", hint: "⇧⌘M", icon: Icon::Mic, project: false, action: || PaletteAction::Dictate },
    Command { group: "Mode", label: "Agent Mode", hint: "", icon: Icon::Sparkles, project: false, action: || PaletteAction::SetMode(AgentMode::Agent) },
    Command { group: "Mode", label: "Ask Mode", hint: "", icon: Icon::Message, project: false, action: || PaletteAction::SetMode(AgentMode::Ask) },
    Command { group: "Mode", label: "Edit Mode", hint: "", icon: Icon::Pencil, project: false, action: || PaletteAction::SetMode(AgentMode::Edit) },
    Command { group: "Mode", label: "Review Mode", hint: "", icon: Icon::Eye, project: false, action: || PaletteAction::SetMode(AgentMode::Review) },
    Command { group: "Mode", label: "Research Mode", hint: "", icon: Icon::Globe, project: false, action: || PaletteAction::SetMode(AgentMode::Research) },
    Command { group: "Project", label: "Go to File…", hint: "⌘P", icon: Icon::File, project: true, action: || PaletteAction::GoToFile },
    Command { group: "Project", label: "Go to Symbol…", hint: "⌘T", icon: Icon::ListTree, project: true, action: || PaletteAction::GoToSymbol },
    Command { group: "Project", label: "Show Changes", hint: "⇧⌘G", icon: Icon::GitBranch, project: true, action: || PaletteAction::ShowPanel(PanelTab::Changes) },
    Command { group: "Project", label: "Show Files", hint: "⇧⌘E", icon: Icon::Folder, project: true, action: || PaletteAction::ShowPanel(PanelTab::Files) },
    Command { group: "Project", label: "Open Side Chat", hint: "", icon: Icon::MessageCircle, project: true, action: || PaletteAction::ShowPanel(PanelTab::SideChat) },
    Command { group: "Project", label: "Open Canvas", hint: "", icon: Icon::Brush, project: true, action: || PaletteAction::ShowPanel(PanelTab::Canvas) },
    Command { group: "Project", label: "Open in Palm IDE", hint: "", icon: Icon::ArrowUpRight, project: true, action: || PaletteAction::OpenInIde },
    Command { group: "Project", label: "Toggle Terminal", hint: "⌘J", icon: Icon::Terminal, project: true, action: || PaletteAction::ToggleTerminal },
    Command { group: "Project", label: "New Terminal", hint: "", icon: Icon::SquareTerminal, project: true, action: || PaletteAction::NewTerminal },
    Command { group: "Project", label: "Open in Editor", hint: "", icon: Icon::External, project: true, action: || PaletteAction::OpenInEditor },
    Command { group: "Project", label: "Open Project…", hint: "⌘O", icon: Icon::FolderOpen, project: false, action: || PaletteAction::OpenProject },
    Command { group: "Project", label: "Clone Repository…", hint: "", icon: Icon::GitPull, project: false, action: || PaletteAction::CloneRepository },
    Command { group: "Project", label: "Close Project", hint: "", icon: Icon::Close, project: true, action: || PaletteAction::CloseProject },
    Command { group: "Project", label: "Rebuild Project Index", hint: "", icon: Icon::Refresh, project: true, action: || PaletteAction::RebuildIndex },
    Command { group: "Git", label: "Git: Stage All Changes", hint: "", icon: Icon::GitCommit, project: true, action: || PaletteAction::StageAll },
    Command { group: "Git", label: "Git: Commit…", hint: "", icon: Icon::GitCommit, project: true, action: || PaletteAction::Commit },
    Command { group: "View", label: "Toggle Side Panel", hint: "⌥⌘B", icon: Icon::PanelRight, project: true, action: || PaletteAction::TogglePanel },
    Command { group: "View", label: "Toggle Sidebar", hint: "⌘B", icon: Icon::Sidebar, project: false, action: || PaletteAction::ToggleSidebar },
    Command { group: "View", label: "Cycle Appearance", hint: "", icon: Icon::Moon, project: false, action: || PaletteAction::CycleTheme },
    Command { group: "Palm", label: "Customize: MCP Servers & Tools", hint: "", icon: Icon::Plug, project: false, action: || PaletteAction::Customize },
    Command { group: "Palm", label: "Connect a Model Account…", hint: "", icon: Icon::Key, project: false, action: || PaletteAction::ConnectProvider },
    Command { group: "Palm", label: "Settings…", hint: "⌘,", icon: Icon::Settings, project: false, action: || PaletteAction::OpenSettings },
];

pub struct CommandPalette {
    pub open: bool,
    pub mode: PaletteMode,
    pub query: String,
    selected: usize,
    focus: bool,
}

impl Default for CommandPalette {
    fn default() -> Self {
        Self { open: false, mode: PaletteMode::All, query: String::new(), selected: 0, focus: false }
    }
}

#[derive(Clone)]
enum PaletteItem {
    Chat { title: String, age: String },
    File(String),
    Command { label: &'static str, hint: &'static str, icon: Icon, group: &'static str, mode: Option<AgentMode> },
    Symbol { name: String, path: String, line: usize },
}

impl PaletteItem {
    fn group(&self) -> &'static str {
        match self {
            PaletteItem::Chat { .. } => "Chats",
            PaletteItem::File(_) => "Files",
            PaletteItem::Command { group, .. } => group,
            PaletteItem::Symbol { .. } => "Symbols",
        }
    }
}

const ROW_H: f32 = 32.0;
const HEADER_H: f32 = 26.0;

impl CommandPalette {
    pub fn open(&mut self, mode: PaletteMode) {
        self.open = true;
        self.mode = mode;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, data: &PaletteData<'_>) -> Option<PaletteAction> {
        if !self.open {
            return None;
        }
        let c = &theme.colors;
        let mut action: Option<PaletteAction> = None;

        let (up, down, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if escape {
            self.open = false;
            return None;
        }

        let results = self.results(data);
        let count = results.len();
        let moved = up || down;
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        if down {
            self.selected = (self.selected + 1).min(count.saturating_sub(1));
        }
        self.selected = self.selected.min(count.saturating_sub(1));
        if enter && count > 0 {
            action = Some(results[self.selected].1.clone());
        }

        let screen = ctx.screen_rect();
        let width = 620.0_f32.min(screen.width() - 64.0);
        let x = screen.center().x - width / 2.0;
        let y = screen.top() + (screen.height() * 0.14).max(64.0);

        let mut backdrop_clicked = false;
        egui::Area::new(egui::Id::new("palm-palette-backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let resp = ui.allocate_rect(screen, Sense::click());
                ui.painter().rect_filled(screen, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 120 } else { 40 }));
                backdrop_clicked = resp.clicked();
            });

        let mut switch_to: Option<PaletteMode> = None;
        egui::Area::new(egui::Id::new("palm-palette"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(x, y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(c.elevated)
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::new(1.0_f32, c.border_strong))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 24],
                        blur: 60,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 160 } else { 50 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = Vec2::ZERO;

                        // ---- search field ------------------------------------
                        let (row, _) = ui.allocate_exact_size(Vec2::new(width, 46.0), Sense::hover());
                        let mut input_ui = ui.new_child(egui::UiBuilder::new().max_rect(row.shrink2(Vec2::new(16.0, 10.0))));
                        input_ui.horizontal_centered(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                            Icon::Search.paint(ui.painter(), r, c.text_tertiary, 1.6);
                            ui.add_space(9.0);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.query)
                                    .id(egui::Id::new("palm-palette-input"))
                                    .frame(false)
                                    .hint_text(egui::RichText::new(self.mode.hint()).font(theme::body(14.0)).color(c.text_tertiary))
                                    .font(theme::body(14.0))
                                    .text_color(c.text)
                                    .desired_width(f32::INFINITY)
                                    .margin(egui::Margin::ZERO),
                            );
                            if self.focus {
                                resp.request_focus();
                                self.focus = false;
                            }
                            if resp.changed() {
                                self.selected = 0;
                            }
                        });

                        // ---- tabs --------------------------------------------
                        let (tabs, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::hover());
                        ui.painter().hline(tabs.x_range(), tabs.bottom() - 0.5, Stroke::new(1.0_f32, c.hairline));
                        let mut tx = tabs.left() + 12.0;
                        for mode in PaletteMode::TABS {
                            let g = ui.painter().layout_no_wrap(mode.tab_label().to_string(), theme::medium(12.0), c.text);
                            let r = Rect::from_min_size(egui::pos2(tx, tabs.top() + 3.0), Vec2::new(g.size().x + 18.0, 24.0));
                            let resp = ui.interact(r, egui::Id::new(("palm-palette-tab", mode.tab_label())), Sense::click());
                            let active = self.mode == mode;
                            let t = components::hover_t(ui, theme, &resp);
                            if active {
                                ui.painter().rect_filled(r, CornerRadius::same(7), c.active);
                            } else if t > 0.0 {
                                ui.painter().rect_filled(r, CornerRadius::same(7), theme.alpha(c.hover, (255.0 * t) as u8));
                            }
                            let fg = if active { c.text } else { theme.mix(c.text_tertiary, c.text_secondary, t) };
                            let g = ui.painter().layout_no_wrap(mode.tab_label().to_string(), theme::medium(12.0), fg);
                            ui.painter().galley(egui::pos2(r.left() + 9.0, r.center().y - g.size().y / 2.0), g, fg);
                            if components::pointer(resp, theme).clicked() {
                                switch_to = Some(mode);
                            }
                            tx = r.right() + 4.0;
                        }

                        // ---- results -----------------------------------------
                        let grouped = matches!(self.mode, PaletteMode::All | PaletteMode::Commands);
                        let mut content_h = 8.0;
                        let mut last_group = "";
                        for (item, _) in &results {
                            if grouped && item.group() != last_group {
                                content_h += HEADER_H;
                                last_group = item.group();
                            }
                            content_h += ROW_H + 2.0;
                        }
                        let list_h = if results.is_empty() { 64.0 } else { content_h.min(392.0) };
                        let (list_rect, _) = ui.allocate_exact_size(Vec2::new(width, list_h), Sense::hover());
                        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect.shrink2(Vec2::new(8.0, 4.0))));
                        list_ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        egui::ScrollArea::vertical().id_salt(("palm-palette-list", self.mode as u8)).max_height(list_h - 8.0).auto_shrink([false, true]).show(&mut list_ui, |ui| {
                            let mut last_group = "";
                            for (i, (item, act)) in results.iter().enumerate() {
                                if grouped && item.group() != last_group {
                                    last_group = item.group();
                                    let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER_H - 2.0), Sense::hover());
                                    ui.painter().text(egui::pos2(hr.left() + 10.0, hr.bottom() - 7.0), egui::Align2::LEFT_BOTTOM, last_group, theme::medium(11.0), c.text_tertiary);
                                }
                                let selected = i == self.selected;
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
                                if selected && moved {
                                    ui.scroll_to_rect(r, None);
                                }
                                if resp.hovered() && !moved && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                    self.selected = i;
                                }
                                if selected {
                                    ui.painter().rect_filled(r, CornerRadius::same(7), c.active);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(r, CornerRadius::same(7), c.hover);
                                }
                                paint_row(ui, theme, r, item, selected, data.mode);
                                if components::pointer(resp, theme).clicked() {
                                    action = Some(act.clone());
                                }
                            }
                            if results.is_empty() {
                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    let text = match (self.mode, data.has_project) {
                                        (PaletteMode::Files | PaletteMode::Symbols, false) => "Open a project to search its files",
                                        (PaletteMode::Chats, _) if data.chats.is_empty() => "No chats yet",
                                        _ => "No matches",
                                    };
                                    ui.label(egui::RichText::new(text).font(theme::body(12.5)).color(c.text_tertiary));
                                });
                            }
                        });

                        // ---- footer ------------------------------------------
                        let (footer, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
                        ui.painter().hline(footer.x_range(), footer.top(), Stroke::new(1.0_f32, c.hairline));
                        ui.painter().text(
                            egui::pos2(footer.left() + 16.0, footer.center().y),
                            egui::Align2::LEFT_CENTER,
                            "⌘K everything   ⌘P files   ⇧⌘P actions   ⌘T symbols",
                            FontId::new(11.0, egui::FontFamily::Proportional),
                            c.text_disabled,
                        );
                        ui.painter().text(
                            egui::pos2(footer.right() - 16.0, footer.center().y),
                            egui::Align2::RIGHT_CENTER,
                            "↑↓ move   ↩ open   esc close",
                            FontId::new(11.0, egui::FontFamily::Proportional),
                            c.text_disabled,
                        );
                    });
            });

        if let Some(mode) = switch_to {
            self.mode = mode;
            self.selected = 0;
            self.focus = true;
        }
        if action.is_some() || backdrop_clicked {
            self.open = false;
        }
        action
    }

    fn results(&self, data: &PaletteData<'_>) -> Vec<(PaletteItem, PaletteAction)> {
        let q = self.query.trim();
        let mut out = Vec::new();
        let chats = |out: &mut Vec<(PaletteItem, PaletteAction)>, limit: usize| {
            let mut scored: Vec<(i32, usize)> = data
                .chats
                .iter()
                .enumerate()
                .filter_map(|(i, (_, title, _))| fuzzy_score(title, q).map(|s| (s, i)))
                .collect();
            if !q.is_empty() {
                scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            }
            for (_, i) in scored.into_iter().take(limit) {
                let (id, title, age) = &data.chats[i];
                out.push((PaletteItem::Chat { title: title.clone(), age: age.clone() }, PaletteAction::OpenChat(id.clone())));
            }
        };
        let files = |out: &mut Vec<(PaletteItem, PaletteAction)>, limit: usize| {
            let mut scored: Vec<(i32, &String)> = data.files.iter().filter_map(|f| fuzzy_score(f, q).map(|s| (s, f))).collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
            for (_, f) in scored.into_iter().take(limit) {
                out.push((PaletteItem::File(f.clone()), PaletteAction::OpenFile(f.clone())));
            }
        };
        let commands = |out: &mut Vec<(PaletteItem, PaletteAction)>, limit: usize| {
            let mut scored: Vec<(i32, usize)> = COMMANDS
                .iter()
                .enumerate()
                .filter(|(_, c)| data.has_project || !c.project)
                .filter_map(|(i, c)| fuzzy_score(c.label, q).or_else(|| fuzzy_score(c.group, q)).map(|s| (s, i)))
                .collect();
            if !q.is_empty() {
                // Best match first, but keep each group together.
                scored.sort_by(|a, b| b.0.cmp(&a.0));
                let order: Vec<&str> = scored.iter().map(|(_, i)| COMMANDS[*i].group).fold(Vec::new(), |mut acc, g| {
                    if !acc.contains(&g) {
                        acc.push(g);
                    }
                    acc
                });
                scored.sort_by_key(|(_, i)| order.iter().position(|g| *g == COMMANDS[*i].group).unwrap_or(usize::MAX));
            }
            for (_, i) in scored.into_iter().take(limit) {
                let c = &COMMANDS[i];
                let action = (c.action)();
                let mode = match action {
                    PaletteAction::SetMode(m) => Some(m),
                    _ => None,
                };
                out.push((PaletteItem::Command { label: c.label, hint: c.hint, icon: c.icon, group: c.group, mode }, action));
            }
        };
        match self.mode {
            PaletteMode::All => {
                chats(&mut out, 5);
                if !q.is_empty() {
                    files(&mut out, 8);
                }
                commands(&mut out, if q.is_empty() { usize::MAX } else { 10 });
            }
            PaletteMode::Chats => chats(&mut out, 200),
            PaletteMode::Files => files(&mut out, 120),
            PaletteMode::Commands => commands(&mut out, usize::MAX),
            PaletteMode::Symbols => {
                let mut scored: Vec<(i32, &(String, String, usize))> = data
                    .symbols
                    .iter()
                    .filter_map(|s| fuzzy_score(&format!("{} {}", s.0, s.1), q).map(|score| (score, s)))
                    .collect();
                scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.0.cmp(&b.1.0)));
                for (_, (name, path, line)) in scored.into_iter().take(120) {
                    out.push((
                        PaletteItem::Symbol { name: name.clone(), path: path.clone(), line: *line },
                        PaletteAction::OpenSymbol { path: path.clone(), line: *line },
                    ));
                }
            }
        }
        out
    }
}

fn paint_row(ui: &egui::Ui, theme: &Theme, r: Rect, item: &PaletteItem, selected: bool, current_mode: AgentMode) {
    let c = &theme.colors;
    let fg = if selected { c.text } else { c.text_secondary };
    let icon_rect = Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), Vec2::splat(14.0));
    let text_x = r.left() + 36.0;
    let (icon, tint, label, detail, right): (Icon, Color32, String, Option<String>, Option<String>) = match item {
        PaletteItem::Chat { title, age } => (Icon::Message, fg, title.clone(), None, Some(age.clone())),
        PaletteItem::File(path) => {
            let (dir, name) = match path.rsplit_once('/') {
                Some((d, n)) => (Some(d.to_string()), n.to_string()),
                None => (None, path.clone()),
            };
            (Icon::File, fg, name, dir, None)
        }
        PaletteItem::Command { label, hint, icon, mode, .. } => {
            let tint = mode.map(|m| components::mode_color(theme, m)).unwrap_or(fg);
            let right = if mode == &Some(current_mode) { Some("Current".to_string()) } else { (!hint.is_empty()).then(|| hint.to_string()) };
            (*icon, tint, label.to_string(), None, right)
        }
        PaletteItem::Symbol { name, path, line } => (Icon::ListTree, c.lilac, name.clone(), Some(format!("{path}:{line}")), None),
    };
    icon.paint(ui.painter(), icon_rect, tint, 1.5);
    let mut right_edge = r.right() - 12.0;
    if let Some(text) = right {
        let g = ui.painter().layout_no_wrap(text, theme::body(11.5), c.text_tertiary);
        ui.painter().galley(egui::pos2(right_edge - g.size().x, r.center().y - g.size().y / 2.0), g.clone(), c.text_tertiary);
        right_edge -= g.size().x + 12.0;
    }
    let label_g = components::elided(ui, &label, theme::body(13.0), fg, (right_edge - text_x).max(20.0));
    let label_w = label_g.size().x;
    ui.painter().galley(egui::pos2(text_x, r.center().y - label_g.size().y / 2.0), label_g, fg);
    if let Some(detail) = detail {
        let dx = text_x + label_w + 8.0;
        if right_edge - dx > 30.0 {
            let g = components::elided(ui, &detail, theme::body(11.5), c.text_tertiary, right_edge - dx);
            ui.painter().galley(egui::pos2(dx, r.center().y - g.size().y / 2.0), g, c.text_tertiary);
        }
    }
}

/// Subsequence score with bonuses for word boundaries and contiguous runs.
fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let hay = haystack.to_lowercase();
    let needle = needle.to_lowercase();
    let hay_chars: Vec<char> = hay.chars().collect();
    let mut score = 0i32;
    let mut hi = 0usize;
    let mut last_hit: Option<usize> = None;
    for nc in needle.chars() {
        if nc == ' ' {
            continue;
        }
        let mut found = None;
        while hi < hay_chars.len() {
            if hay_chars[hi] == nc {
                found = Some(hi);
                break;
            }
            hi += 1;
        }
        let pos = found?;
        if let Some(last) = last_hit {
            if pos == last + 1 {
                score += 6;
            }
        }
        if pos == 0 || matches!(hay_chars.get(pos.wrapping_sub(1)), Some('/') | Some('_') | Some('-') | Some(' ') | Some('.')) {
            score += 10;
        }
        score -= pos as i32 / 3;
        last_hit = Some(pos);
        hi = pos + 1;
    }
    // Prefer matches that cover the file name rather than a long parent path.
    if let Some(base) = hay.rsplit('/').next() {
        if base.starts_with(&needle) {
            score += 24;
        }
        if base.split('.').next() == Some(needle.as_str()) {
            score += 12;
        }
    }
    // Among otherwise equal matches, shorter paths are the tighter fit.
    score -= hay_chars.len() as i32 / 10;
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_finds_paths() {
        assert!(fuzzy_score("src/ui/thread.rs", "thr").is_some());
        assert!(fuzzy_score("a.rs", "zz").is_none());
        assert!(
            fuzzy_score("src/app.rs", "app").unwrap_or(0)
                > fuzzy_score("src/application_state.rs", "app").unwrap_or(0)
        );
    }

    fn data<'a>(chats: &'a [(String, String, String)], has_project: bool) -> PaletteData<'a> {
        PaletteData { files: &[], symbols: &[], chats, mode: AgentMode::Agent, has_project }
    }

    #[test]
    fn everything_lists_chats_before_actions() {
        let chats = vec![("t1".to_string(), "Fix the login bug".to_string(), "2h".to_string())];
        let mut palette = CommandPalette::default();
        palette.open(PaletteMode::All);
        let results = palette.results(&data(&chats, false));
        assert!(matches!(results.first(), Some((PaletteItem::Chat { .. }, PaletteAction::OpenChat(id))) if id == "t1"));
        assert!(results.iter().any(|(_, a)| matches!(a, PaletteAction::NewThread)));
    }

    #[test]
    fn project_actions_need_a_project() {
        let mut palette = CommandPalette::default();
        palette.open(PaletteMode::Commands);
        let without = palette.results(&data(&[], false));
        assert!(!without.iter().any(|(_, a)| matches!(a, PaletteAction::ToggleTerminal)));
        let with = palette.results(&data(&[], true));
        assert!(with.iter().any(|(_, a)| matches!(a, PaletteAction::ToggleTerminal)));
    }

    #[test]
    fn a_query_keeps_matching_groups_together() {
        let mut palette = CommandPalette::default();
        palette.open(PaletteMode::Commands);
        palette.query = "mode".into();
        let results = palette.results(&data(&[], true));
        let groups: Vec<&str> = results.iter().map(|(item, _)| item.group()).collect();
        let mut seen: Vec<&str> = Vec::new();
        for (i, g) in groups.iter().enumerate() {
            if i > 0 && groups[i - 1] != *g {
                assert!(!seen.contains(g), "group {g} split apart: {groups:?}");
            }
            if !seen.contains(g) {
                seen.push(g);
            }
        }
        assert!(results.iter().any(|(_, a)| matches!(a, PaletteAction::SetMode(AgentMode::Ask))));
    }
}
