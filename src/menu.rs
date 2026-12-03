//! The native macOS menu bar.
//!
//! Modelled on Hoplite, Codex and Claude: Palm / File / Edit / View / Go /
//! Window / Help. Items that have a keyboard shortcut show it; when AppKit
//! claims the key equivalent the menu event is routed back into Palm here.

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers as M};
use muda::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use crate::app::{Nav, PalmApp, ToastKind};
use crate::ui::palette::PaletteMode;
use crate::ui::settings::SettingsTab;
use crate::ui::side_panel::PanelTab;

pub struct AppMenu {
    _menu: Menu,
    events: std::sync::mpsc::Receiver<MenuEvent>,
}

fn item(id: &str, label: &str, accel: Option<(M, Code)>) -> MenuItem {
    MenuItem::with_id(id, label, true, accel.map(|(m, c)| Accelerator::new(Some(m), c)))
}

const CMD: M = M::SUPER;

/// Builds the menu bar. Events are forwarded through a channel and wake egui,
/// so a menu pick is handled at once even while the app is idle.
pub fn install(ctx: &egui::Context) -> Option<AppMenu> {
    let menu = Menu::new();
    let sep = || PredefinedMenuItem::separator();

    let about = PredefinedMenuItem::about(
        Some("About Palm"),
        Some(AboutMetadata {
            name: Some("Palm".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            comments: Some("The elegant way to code.".into()),
            ..Default::default()
        }),
    );
    let app_menu = Submenu::with_items(
        "Palm",
        true,
        &[
            &about,
            &item("updates", "Check for Updates…", None),
            &sep(),
            &item("settings", "Settings…", Some((CMD, Code::Comma))),
            &item("providers", "AI Providers…", None),
            &item("shortcuts", "Keyboard Shortcuts", Some((CMD, Code::Slash))),
            &sep(),
            &PredefinedMenuItem::services(None),
            &sep(),
            &PredefinedMenuItem::hide(Some("Hide Palm")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &sep(),
            &item("quit", "Quit Palm", Some((CMD, Code::KeyQ))),
        ],
    )
    .ok()?;

    let file = Submenu::with_items(
        "File",
        true,
        &[
            &item("new_thread", "New Thread", Some((CMD, Code::KeyN))),
            &sep(),
            &item("open_project", "Open Project…", Some((CMD, Code::KeyO))),
            &item("clone", "Clone Repository…", None),
            &item("open_in_editor", "Open Project in Editor", None),
            &item("close_project", "Close Project", None),
            &sep(),
            &item("quick_open", "Go to File…", Some((CMD, Code::KeyP))),
            &item("go_symbol", "Go to Symbol…", Some((CMD, Code::KeyT))),
            &sep(),
            &item("close_tab", "Close", Some((CMD, Code::KeyW))),
        ],
    )
    .ok()?;

    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &item("undo", "Undo", Some((CMD, Code::KeyZ))),
            &item("redo", "Redo", Some((CMD | M::SHIFT, Code::KeyZ))),
            &sep(),
            &item("cut", "Cut", Some((CMD, Code::KeyX))),
            &item("copy", "Copy", Some((CMD, Code::KeyC))),
            &item("paste", "Paste", Some((CMD, Code::KeyV))),
            &item("select_all", "Select All", Some((CMD, Code::KeyA))),
            &sep(),
            &item("find", "Search…", Some((CMD, Code::KeyK))),
            &item("find_threads", "Search Threads", Some((CMD | M::SHIFT, Code::KeyK))),
        ],
    )
    .ok()?;

    let view = Submenu::with_items(
        "View",
        true,
        &[
            &item("palette", "Actions…", Some((CMD | M::SHIFT, Code::KeyP))),
            &sep(),
            &item("toggle_sidebar", "Toggle Sidebar", Some((CMD, Code::KeyB))),
            &item("toggle_changes", "Toggle Side Panel", Some((CMD | M::ALT, Code::KeyB))),
            &item("source_control", "Changes", Some((CMD | M::SHIFT, Code::KeyG))),
            &item("explorer", "Files", Some((CMD | M::SHIFT, Code::KeyE))),
            &item("toggle_terminal", "Terminal", Some((CMD, Code::KeyJ))),
            &sep(),
            &item("focus_composer", "Focus Composer", Some((CMD, Code::KeyL))),
            &sep(),
            &item("zoom_in", "Zoom In", Some((CMD, Code::Equal))),
            &item("zoom_out", "Zoom Out", Some((CMD, Code::Minus))),
            &item("zoom_reset", "Actual Size", Some((CMD, Code::Digit0))),
            &sep(),
            &PredefinedMenuItem::fullscreen(Some("Enter Full Screen")),
        ],
    )
    .ok()?;

    let go = Submenu::with_items(
        "Go",
        true,
        &[
            &item("back", "Back", Some((CMD, Code::BracketLeft))),
            &item("forward", "Forward", Some((CMD, Code::BracketRight))),
            &sep(),
            &item("home", "Home", Some((CMD | M::SHIFT, Code::KeyH))),
            &item("threads", "Threads", Some((CMD | M::SHIFT, Code::KeyT))),
            &item("automations", "Automations", None),
            &item("customize", "Customize", None),
            &sep(),
            &item("prev_thread", "Previous Thread", Some((CMD | M::ALT, Code::ArrowUp))),
            &item("next_thread", "Next Thread", Some((CMD | M::ALT, Code::ArrowDown))),
        ],
    )
    .ok()?;

    let window = Submenu::with_items(
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::maximize(Some("Zoom")),
            &sep(),
            &PredefinedMenuItem::bring_all_to_front(None),
        ],
    )
    .ok()?;

    let help = Submenu::with_items(
        "Help",
        true,
        &[
            &item("docs", "Palm Documentation", None),
            &item("shortcuts_help", "Keyboard Shortcuts", None),
            &item("whats_new", "What's New", None),
            &sep(),
            &item("feedback", "Send Feedback…", None),
            &item("logs", "Show Logs in Finder", None),
        ],
    )
    .ok()?;

    for sub in [&app_menu, &file, &edit, &view, &go, &window, &help] {
        menu.append(sub).ok()?;
    }
    #[cfg(target_os = "macos")]
    {
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();
    }
    let (tx, events) = std::sync::mpsc::channel();
    let waker = ctx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = tx.send(event);
        waker.request_repaint();
    }));
    Some(AppMenu { _menu: menu, events })
}

fn key(ctx: &egui::Context, k: egui::Key, shift: bool) {
    let modifiers = egui::Modifiers { mac_cmd: true, command: true, shift, ..Default::default() };
    ctx.input_mut(|i| {
        i.events.push(egui::Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers });
    });
}

fn paste_text() -> Option<String> {
    let out = std::process::Command::new("pbpaste").output().ok()?;
    String::from_utf8(out.stdout).ok().filter(|s| !s.is_empty())
}

impl PalmApp {
    /// Route menu-bar clicks (and AppKit key equivalents) into Palm.
    pub fn poll_menu(&mut self, ctx: &egui::Context) {
        let ids: Vec<String> = match &self.menu {
            Some(menu) => menu.events.try_iter().map(|e| e.id().0.clone()).collect(),
            None => Vec::new(),
        };
        for id in ids {
            self.run_menu(ctx, &id);
            ctx.request_repaint();
        }
    }

    fn step_thread(&mut self, delta: i32) {
        if self.threads.is_empty() {
            return;
        }
        let cur = self.active_thread.as_ref().and_then(|a| self.threads.iter().position(|t| &t.id == a));
        let n = self.threads.len() as i32;
        let next = match cur {
            Some(i) => (i as i32 + delta).rem_euclid(n),
            None => 0,
        } as usize;
        let id = self.threads[next].id.clone();
        self.open_thread(id);
    }

    fn run_menu(&mut self, ctx: &egui::Context, id: &str) {
        use egui::Key;
        match id {
            "updates" => self.show_toast(ToastKind::Success, "Palm is up to date".into(), Some(format!("Version {}", env!("CARGO_PKG_VERSION")))),
            "settings" => self.open_settings(SettingsTab::General),
            "providers" => self.open_settings(SettingsTab::Providers),
            "shortcuts" | "shortcuts_help" => self.open_settings(SettingsTab::Shortcuts),
            "quit" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "new_thread" => self.new_thread(),
            "open_project" => self.pick_workspace(),
            "open_in_editor" => self.open_in_editor(None, None),
            "clone" => {
                self.pending_dialog = Some(crate::app::Dialog::CloneRepository {
                    url: String::new(),
                    target: std::env::var("HOME").unwrap_or_else(|_| "~".into()),
                })
            }
            "close_project" => self.close_workspace(),
            "quick_open" => self.studio.palette.open(if self.workspace.is_some() { PaletteMode::Files } else { PaletteMode::All }),
            "go_symbol" => self.studio.palette.open(if self.workspace.is_some() { PaletteMode::Symbols } else { PaletteMode::All }),
            "palette" => self.studio.palette.open(PaletteMode::Commands),
            "close_tab" => key(ctx, Key::W, false),
            "undo" => key(ctx, Key::Z, false),
            "redo" => key(ctx, Key::Z, true),
            "cut" => ctx.input_mut(|i| i.events.push(egui::Event::Cut)),
            "copy" => ctx.input_mut(|i| i.events.push(egui::Event::Copy)),
            "paste" => {
                if let Some(text) = paste_text() {
                    ctx.input_mut(|i| i.events.push(egui::Event::Paste(text)));
                }
            }
            "select_all" => key(ctx, Key::A, false),
            "find" => self.studio.palette.open(PaletteMode::All),
            "threads" => self.nav = Nav::Threads,
            "find_threads" => {
                self.nav = Nav::Threads;
                self.active_thread = None;
                self.focus_thread_search = true;
            }
            "toggle_sidebar" => self.sidebar_collapsed = !self.sidebar_collapsed,
            "toggle_terminal" => self.toggle_terminal(),
            "toggle_changes" => self.toggle_panel(),
            "focus_composer" => self.focus_composer_now(),
            "zoom_in" | "zoom_out" | "zoom_reset" => {
                let s = &mut self.store.settings.appearance.ui_scale;
                *s = match id {
                    "zoom_in" => (*s + 0.1).min(1.6),
                    "zoom_out" => (*s - 0.1).max(0.7),
                    _ => 1.0,
                };
                self.store.dirty = true;
            }
            "back" => self.go_back(),
            "forward" => self.go_forward(),
            "home" => self.new_thread(),
            "automations" => self.nav = Nav::Automations,
            "customize" => self.open_settings(SettingsTab::Extensions),
            "explorer" => self.open_panel(PanelTab::Files),
            "source_control" => self.open_panel(PanelTab::Changes),
            "prev_thread" => self.step_thread(-1),
            "next_thread" => self.step_thread(1),
            "docs" => self.pending_dialog = Some(crate::app::Dialog::Message {
                title: "Palm documentation".into(),
                body: "Pick a project above the composer and start a thread. Mention files with @path, attach @git or @terminal context, choose a mode from the + menu, and pick a model and reasoning level from the pill in the composer (R cycles reasoning, 1–9 pick favourites). The agent edits your files; review its changes, browse files and use the terminal in the side panel (⌥⌘B), and hand the project to your editor with Open in.".into(),
                detail: Some("Every shortcut is listed in Settings → Keyboard shortcuts.".into()),
            }),
            "whats_new" => self.pending_dialog = Some(crate::app::Dialog::Message {
                title: format!("What's new in Palm {}", env!("CARGO_PKG_VERSION")),
                body: "Palm is now agent-first, in the spirit of Cursor's agent window: conversations in the middle, Changes, Files, Terminal and Browser in a side panel, one search for chats, files and actions (⌘K), coloured agent modes, tool activity folded into one line per reply, and Open in for your editor.".into(),
                detail: None,
            }),
            "feedback" => self.pending_dialog = Some(crate::app::Dialog::Message {
                title: "Send feedback".into(),
                body: "Tell us what to improve. Use the 👍 / ✕ buttons under any reply, or copy a thread as Markdown from its ··· menu and share it.".into(),
                detail: None,
            }),
            "logs" => {
                let dir = dirs_log();
                let _ = std::process::Command::new("open").arg(dir).spawn();
            }
            _ => {}
        }
    }
}

fn dirs_log() -> String {
    std::env::var("HOME").map(|h| format!("{h}/Library/Application Support")).unwrap_or_else(|_| "/".into())
}
