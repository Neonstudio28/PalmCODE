//! What Palm keeps for an open project: the terminal, git, the file tree,
//! diff review, the agent and the search palette, and what palette picks do.
//!
//! Palm is agent-first: there is no editor. The agent changes files, you
//! review them in the side panel, and "IDE ↗" opens the project in Palm
//! IDE when you want a full editor.

use std::path::PathBuf;

use eframe::egui;
use egui::Vec2;

use crate::app::{PalmApp, ToastKind};
use crate::core::git::GitStatus;
use crate::theme::Theme;
use crate::ui::components;
use crate::ui::diff::DiffView;
use crate::ui::explorer::ExplorerState;
use crate::ui::git_panel::GitState;
use crate::ui::icon::Icon;
use crate::ui::palette::{CommandPalette, PaletteAction, PaletteMode};
use crate::ui::side_panel::PanelTab;
use crate::ui::terminal_panel::TerminalPanel;

#[derive(Default)]
pub struct StudioState {
    pub terminal: TerminalPanel,
    pub palette: CommandPalette,
    pub git: GitState,
    pub explorer: ExplorerState,
    pub ai: crate::ui::ai_panel::AiPanelState,
    pub diff: Option<DiffView>,
    pub browser_url: String,
    pub root: Option<PathBuf>,
}

impl StudioState {
    pub fn set_root(&mut self, root: &std::path::Path) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.root = Some(root.to_path_buf());
        self.terminal.close_all();
        self.git.reset();
        self.explorer.reset();
        self.diff = None;
    }
}

impl PalmApp {
    /// The Browser tab: open a page or a local dev server in your browser.
    pub(crate) fn show_browser_panel(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let full = ui.max_rect();
        let body = full.shrink2(Vec2::new(14.0, 14.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        c.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
        let width = c.available_width();
        let field = components::text_field(&mut c, theme, &mut self.studio.browser_url, "URL or localhost:3000", width, false, false);
        let enter = field.lost_focus() && c.input(|i| i.key_pressed(egui::Key::Enter));
        c.add_space(8.0);
        let mut open: Option<String> = None;
        let open_btn = c.add_enabled_ui(!self.studio.browser_url.trim().is_empty(), |ui| {
            components::button(ui, theme, components::ButtonSpec::new("Open page").icon(Icon::External).height(28.0))
        });
        if (open_btn.inner.clicked() || enter) && !self.studio.browser_url.trim().is_empty() {
            open = Some(self.studio.browser_url.trim().to_string());
        }
        c.add_space(18.0);
        c.label(egui::RichText::new("Dev servers").font(crate::theme::medium(11.5)).color(theme.colors.text_tertiary));
        c.add_space(4.0);
        for (port, what) in [(3000, "Next.js"), (5173, "Vite"), (8080, "HTTP"), (4321, "Astro"), (8000, "Django")] {
            if components::menu_item(&mut c, theme, Some(Icon::Globe), &format!("localhost:{port}"), Some(what), false).clicked() {
                open = Some(format!("http://localhost:{port}"));
            }
        }
        c.add_space(14.0);
        c.add(egui::Label::new(egui::RichText::new("Pages open in your default browser.").font(crate::theme::body(11.5)).color(theme.colors.text_tertiary)).wrap());
        if let Some(url) = open {
            let url = if url.contains("://") || url.starts_with("about:") { url } else { format!("http://{url}") };
            crate::native::open_url(&url);
        }
    }

    pub fn handle_palette_action(&mut self, action: PaletteAction) {
        let root = self.workspace.as_ref().map(|w| w.root.clone());
        match action {
            PaletteAction::OpenFile(path) => {
                if let Some(root) = root {
                    self.preview_file(root.join(path), None);
                }
            }
            PaletteAction::OpenSymbol { path, line } => {
                if let Some(root) = root {
                    self.preview_file(root.join(path), Some(line.max(1)));
                }
            }
            PaletteAction::OpenChat(id) => self.open_thread(id),
            PaletteAction::GoToFile => self.studio.palette.open(PaletteMode::Files),
            PaletteAction::GoToSymbol => self.studio.palette.open(PaletteMode::Symbols),
            PaletteAction::SearchChats => self.studio.palette.open(PaletteMode::Chats),
            PaletteAction::NewThread => self.new_thread(),
            PaletteAction::FocusComposer => self.focus_composer_now(),
            PaletteAction::SetMode(mode) => self.set_mode(mode),
            PaletteAction::Dictate => {
                if self.nav != crate::app::Nav::Home {
                    self.nav = crate::app::Nav::Home;
                }
                self.toggle_voice();
            }
            PaletteAction::OpenProject => self.pick_workspace(),
            PaletteAction::CloneRepository => {
                self.pending_dialog = Some(crate::app::Dialog::CloneRepository {
                    url: String::new(),
                    target: std::env::var("HOME").unwrap_or_else(|_| "~".into()),
                })
            }
            PaletteAction::CloseProject => self.close_workspace(),
            PaletteAction::OpenInEditor => self.open_in_editor(None, None),
            PaletteAction::OpenInIde => self.open_ide(),
            PaletteAction::ShowPanel(tab) => self.open_panel(tab),
            PaletteAction::TogglePanel => self.toggle_panel(),
            PaletteAction::ToggleTerminal => self.toggle_terminal(),
            PaletteAction::NewTerminal => {
                if let Some(root) = root {
                    let settings = self.store.settings.terminal.clone();
                    self.studio.terminal.new_session(&root, &settings);
                    self.open_panel(PanelTab::Terminal);
                }
            }
            PaletteAction::ToggleSidebar => self.sidebar_collapsed = !self.sidebar_collapsed,
            PaletteAction::CycleTheme => {
                self.store.settings.appearance.mode = match self.store.settings.appearance.mode {
                    crate::theme::Appearance::System => crate::theme::Appearance::Dark,
                    crate::theme::Appearance::Dark => crate::theme::Appearance::Light,
                    crate::theme::Appearance::Light => crate::theme::Appearance::System,
                };
                self.store.dirty = true;
            }
            PaletteAction::RebuildIndex => self.build_index(),
            PaletteAction::OpenSettings => self.open_settings(crate::ui::settings::SettingsTab::General),
            PaletteAction::Customize => self.open_settings(crate::ui::settings::SettingsTab::Extensions),
            PaletteAction::StageAll => {
                if let Some(root) = root {
                    let output = std::process::Command::new("git").current_dir(&root).args(["add", "-A"]).output();
                    match output {
                        Ok(out) if out.status.success() => self.show_toast(ToastKind::Success, "Staged all changes".into(), None),
                        Ok(out) => self.show_toast(ToastKind::Error, "Could not stage changes".into(), Some(String::from_utf8_lossy(&out.stderr).to_string())),
                        Err(err) => self.show_toast(ToastKind::Error, "Could not run git".into(), Some(err.to_string())),
                    }
                }
                self.refresh_git_status();
            }
            PaletteAction::Commit => {
                self.studio.diff = None;
                self.open_panel(PanelTab::Changes);
            }
            PaletteAction::ConnectProvider => self.pending_dialog = Some(crate::app::Dialog::connect()),
        }
    }

    /// Switch the agent mode for the next message.
    pub fn set_mode(&mut self, mode: crate::ai::permissions::AgentMode) {
        if self.store.settings.ai.mode != mode {
            self.store.settings.ai.mode = mode;
            self.store.dirty = true;
        }
    }

    /// ⌘L: bring the conversation forward and put the caret in the composer.
    pub fn focus_composer_now(&mut self) {
        if self.nav != crate::app::Nav::Home {
            self.nav = crate::app::Nav::Home;
        }
        self.focus_composer = true;
    }

    pub fn palette_files(&self) -> Vec<String> {
        self.workspace
            .as_ref()
            .map(|w| w.index.files.iter().map(|f| f.path.clone()).collect())
            .unwrap_or_default()
    }

    pub fn palette_symbols(&self) -> Vec<(String, String, usize)> {
        self.workspace
            .as_ref()
            .map(|w| w.index.symbols.iter().take(4_000).map(|s| (s.name.clone(), s.path.clone(), s.line)).collect())
            .unwrap_or_default()
    }

    /// (id, title, age) for every thread, most recent first.
    pub fn palette_chats(&self) -> Vec<(String, String, String)> {
        let mut threads: Vec<&crate::app::Thread> = self.threads.iter().collect();
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        threads
            .into_iter()
            .map(|t| {
                let title = if t.title.trim().is_empty() { "Untitled thread".to_string() } else { t.title.clone() };
                (t.id.clone(), title, crate::ui::home::human_age(t.updated_at))
            })
            .collect()
    }

    pub fn git_status(&self) -> GitStatus {
        self.workspace.as_ref().map(|w| w.status.clone()).unwrap_or_default()
    }
}
