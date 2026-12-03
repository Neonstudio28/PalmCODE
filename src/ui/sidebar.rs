//! The left side of the window, laid out like Cursor's agent sidebar: New
//! thread, Automations and Customize, then pinned and recent threads, then
//! projects. It sits directly on the window chrome (no fill of its own) so
//! the inset content card is the only raised surface.

use eframe::egui;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::app::{Nav, PalmApp};
use crate::theme::{self, Theme};
use crate::ui::components::{self, elided, hover_t, pointer};
use crate::ui::icon::Icon;
use crate::ui::settings::SettingsTab;

/// Horizontal inset of every sidebar row (Hoplite: 16 pt).
const PAD_X: f32 = 16.0;
/// Row height and pitch.
const ROW_H: f32 = 32.0;
const ROW_GAP: f32 = 4.0;

pub fn show(app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, rect: Rect) {
    let c = &theme.colors;
    let left = rect.left() + PAD_X;
    let width = rect.width() - PAD_X * 2.0 + 2.0;
    let row_h = if theme.compact { 28.0 } else { ROW_H };

    // ---- primary actions ----------------------------------------------------
    let mut y = rect.top() + 8.0;
    let home_selected = app.nav == Nav::Home && app.active_thread.is_none();
    let customize_selected = app.nav == Nav::Settings && app.settings_tab == SettingsTab::Extensions;
    // One selection pill glides between the primary rows.
    {
        let sel_idx = if home_selected {
            Some(0)
        } else if app.nav == Nav::Automations {
            Some(1)
        } else if customize_selected {
            Some(2)
        } else {
            None
        };
        let ctx = ui.ctx().clone();
        let last_id = egui::Id::new("palm-side-pill-last");
        let idx = sel_idx.or_else(|| ctx.data(|d| d.get_temp::<usize>(last_id))).unwrap_or(0);
        ctx.data_mut(|d| d.insert_temp(last_id, idx));
        let target_y = y + idx as f32 * (row_h + ROW_GAP);
        let py = ctx.animate_value_with_time(egui::Id::new("palm-side-pill-y"), target_y, theme.anim(0.14));
        let shown = ctx.animate_bool_with_time(egui::Id::new("palm-side-pill-on"), sel_idx.is_some(), theme.anim(0.1));
        if shown > 0.0 {
            let pill = Rect::from_min_size(egui::pos2(left, py), Vec2::new(width, row_h));
            ui.painter().rect_filled(pill, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, (255.0 * shown) as u8));
        }
    }
    let row = primary_row(ui, theme, Rect::from_min_size(egui::pos2(left, y), Vec2::new(width, row_h)), Icon::SquarePen, "New thread", Some("⌘N"), home_selected);
    if components::activated(ui, &row) {
        app.new_thread();
    }
    y += row_h + ROW_GAP;
    let row = primary_row(ui, theme, Rect::from_min_size(egui::pos2(left, y), Vec2::new(width, row_h)), Icon::Automations, "Automations", None, app.nav == Nav::Automations);
    if components::activated(ui, &row) {
        app.nav = Nav::Automations;
    }
    y += row_h + ROW_GAP;
    let row = primary_row(ui, theme, Rect::from_min_size(egui::pos2(left, y), Vec2::new(width, row_h)), Icon::Plug, "Customize", None, customize_selected)
        .on_hover_text("MCP servers, tools and agents");
    if components::activated(ui, &row) {
        app.open_settings(SettingsTab::Extensions);
    }
    y += row_h + 12.0;

    // ---- footer (fixed) -------------------------------------------------------
    let profile = Rect::from_min_size(egui::pos2(rect.left() + 14.0, rect.bottom() - 13.0 - 36.0), Vec2::new(width + 4.0, 36.0));
    profile_row(app, ui, theme, profile);

    // ---- scrolling middle: pinned, recent, projects -------------------------
    let list = Rect::from_min_max(egui::pos2(rect.left(), y), egui::pos2(rect.right(), profile.top() - 10.0));
    if list.height() < 24.0 {
        return;
    }
    let mut list_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(list)
            .id_salt("palm-sidebar-list")
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    list_ui.set_clip_rect(list.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt("palm-sidebar-scroll")
        .auto_shrink([false, false])
        .show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, ROW_GAP);
            threads_section(app, ui, theme, left - list.left(), width, row_h);
            projects_section(app, ui, theme, left - list.left(), width, row_h);
            ui.add_space(4.0);
        });
}

/// A grey section heading ("Pinned", "Recent", "Projects") with optional
/// icon buttons at its right edge. Returns the index of a clicked button.
fn section_header(ui: &mut egui::Ui, theme: &Theme, inset: f32, width: f32, label: &str, buttons: &[(Icon, &str)]) -> Option<usize> {
    let c = &theme.colors;
    let (full, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    let header = Rect::from_min_size(egui::pos2(full.left() + inset, full.top()), Vec2::new(width, 26.0));
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::display(11.5), c.text_tertiary);
    ui.painter().galley(egui::pos2(header.left() + 12.0, header.center().y - g.size().y / 2.0), g, c.text_tertiary);
    let mut clicked = None;
    let mut x = header.right() - 14.0;
    for (i, (icon, tip)) in buttons.iter().enumerate() {
        let r = Rect::from_center_size(egui::pos2(x, header.center().y), Vec2::splat(22.0));
        let resp = ui.interact(r, ui.id().with(("palm-section-btn", label, i)), Sense::click());
        components::paint_icon_button(ui, theme, r, &resp, *icon, false);
        if pointer(resp, theme).on_hover_text(*tip).clicked() {
            clicked = Some(i);
        }
        x -= 24.0;
    }
    clicked
}

/// "New thread", "Automations", "Customize": icon + label, filled when selected.
fn primary_row(ui: &mut egui::Ui, theme: &Theme, rect: Rect, ic: Icon, label: &str, hint: Option<&str>, selected: bool) -> egui::Response {
    let id = ui.id().with(("palm-side-row", label));
    let response = ui.interact(rect, id, Sense::click());
    let c = &theme.colors;
    let t = hover_t(ui, theme, &response);
    let sel = ui.ctx().animate_bool_with_time(id.with("sel"), selected, theme.anim(0.16));
    // Selection is the gliding pill painted by `show`; rows add hover only.
    let fill = t * 140.0 * (1.0 - sel);
    if fill > 0.0 {
        let base = if response.is_pointer_button_down_on() { c.active } else { c.hover };
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(base, fill as u8));
    }
    let fg = theme.mix(c.text_secondary, c.text, t.max(sel).max(0.35));
    ic.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)), fg, 1.6);
    let mut right = rect.right() - 10.0;
    if let Some(hint) = hint {
        // The shortcut only shows on hover, like Hoplite's quiet rows.
        if t > 0.01 {
            let g = ui.painter().layout_no_wrap(hint.to_string(), theme::body(11.0), theme.alpha(c.text_tertiary, (255.0 * t) as u8));
            ui.painter().galley(egui::pos2(right - g.size().x, rect.center().y - g.size().y / 2.0), g.clone(), c.text_tertiary);
            right -= g.size().x + 8.0;
        }
    }
    let x = rect.left() + 36.0;
    let galley = elided(ui, label, theme::display(13.0), fg, right - x);
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    pointer(response, theme)
}

fn threads_section(app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, inset: f32, width: f32, row_h: f32) {
    let c = &theme.colors;
    let mut order: Vec<usize> = (0..app.threads.len()).collect();
    order.sort_by(|&a, &b| app.threads[b].updated_at.cmp(&app.threads[a].updated_at));
    let pinned: Vec<String> = order.iter().filter(|&&i| app.threads[i].pinned).map(|&i| app.threads[i].id.clone()).collect();
    let recent: Vec<String> = order.iter().filter(|&&i| !app.threads[i].pinned).take(20).map(|&i| app.threads[i].id.clone()).collect();

    if !pinned.is_empty() {
        section_header(ui, theme, inset, width, "Pinned", &[]);
        thread_rows(app, ui, theme, inset, width, row_h, pinned);
        ui.add_space(8.0);
    }
    let all = section_header(ui, theme, inset, width, "Recent", &[(Icon::Threads, "All threads")]);
    if all == Some(0) {
        app.nav = Nav::Threads;
    }
    if app.threads.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
        let x = rect.left() + inset + 12.0;
        let g = elided(ui, "Your threads will appear here", theme::body(12.0), c.text_tertiary, width - 24.0);
        ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, c.text_tertiary);
        return;
    }
    if recent.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
        let g = elided(ui, "Everything is pinned", theme::body(12.0), c.text_tertiary, width - 24.0);
        ui.painter().galley(egui::pos2(rect.left() + inset + 12.0, rect.center().y - g.size().y / 2.0), g, c.text_tertiary);
        return;
    }
    thread_rows(app, ui, theme, inset, width, row_h, recent);
}

fn thread_rows(app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, inset: f32, width: f32, row_h: f32, ids: Vec<String>) {
    let c = &theme.colors;
    let running = app.studio.ai.running;
    let time = ui.input(|i| i.time) as f32;
    let mut open = None;
    // Walk ids, not indices: the context menu can delete a thread mid-loop.
    for tid in ids {
        let Some(thread) = app.threads.iter().find(|t| t.id == tid) else { continue };
        let (full, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
        let rect = Rect::from_min_size(egui::pos2(full.left() + inset, full.top()), Vec2::new(width, row_h));
        let id = ui.id().with(("palm-thread-row", &thread.id));
        let response = ui.interact(rect, id, Sense::click());
        let active = app.nav == Nav::Home && app.active_thread.as_deref() == Some(thread.id.as_str());
        let t = hover_t(ui, theme, &response);
        let sel = ui.ctx().animate_bool_with_time(id.with("sel"), active, theme.anim(0.16));
        let fill = (sel * 255.0).max(t * 140.0);
        if fill > 0.0 {
            ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, fill as u8));
        }
        let glyph = Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(14.0));
        let working = running && app.agent_thread.as_deref() == Some(thread.id.as_str());
        if working {
            // A ring of dots chasing round while the agent works.
            for k in 0..6 {
                let angle = k as f32 / 6.0 * std::f32::consts::TAU;
                let phase = ((time * 1.6 - k as f32 / 6.0).rem_euclid(1.0) * 255.0) as u8;
                let p = glyph.center() + Vec2::angled(angle) * 5.0;
                ui.painter().circle_filled(p, 1.2, theme.alpha(c.success, phase.max(70)));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        } else if thread.pinned {
            Icon::Pin.paint(ui.painter(), glyph, theme.mix(c.text_tertiary, c.text_secondary, t.max(sel)), 1.5);
        } else {
            // The mode the thread ran in, as a small coloured dot.
            ui.painter().circle_filled(glyph.center(), 3.0, theme.alpha(components::mode_color(theme, thread.mode), (150.0 + 105.0 * t.max(sel)) as u8));
        }
        let age = crate::ui::home::human_age(thread.updated_at);
        let age_g = ui.painter().layout_no_wrap(age, theme::body(11.5), c.text_tertiary);
        let age_x = rect.right() - 10.0 - age_g.size().x;
        ui.painter().galley(egui::pos2(age_x, rect.center().y - age_g.size().y / 2.0), age_g, c.text_tertiary);
        let fg = theme.mix(c.text_secondary, c.text, t.max(sel));
        let x = rect.left() + 36.0;
        let title = if thread.title.trim().is_empty() { "Untitled thread" } else { thread.title.as_str() };
        let g = elided(ui, title, theme::display(13.0), fg, age_x - 8.0 - x);
        ui.painter().galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        let response = pointer(response, theme);
        if components::activated(ui, &response) {
            open = Some(tid.clone());
        }
        response.context_menu(|ui| crate::ui::thread::thread_menu(ui, app, &tid));
    }
    if let Some(id) = open {
        app.open_thread(id);
    }
}

fn projects_section(app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, inset: f32, width: f32, row_h: f32) {
    let c = &theme.colors;
    ui.add_space(10.0);
    match section_header(ui, theme, inset, width, "Projects", &[(Icon::FolderPlus, "Open a project  ⌘O"), (Icon::GitPull, "Clone a repository")]) {
        Some(0) => {
            app.pick_workspace();
            return;
        }
        Some(1) => {
            app.pending_dialog = Some(crate::app::Dialog::CloneRepository {
                url: String::new(),
                target: std::env::var("HOME").unwrap_or_else(|_| "~".into()),
            });
            return;
        }
        _ => {}
    }

    let recents = app.store.settings.recent_workspaces.clone();
    if recents.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
        let g = elided(ui, "Open a folder to start", theme::body(12.0), c.text_tertiary, width - 24.0);
        ui.painter().galley(egui::pos2(rect.left() + inset + 12.0, rect.center().y - g.size().y / 2.0), g, c.text_tertiary);
        return;
    }
    let current = app.workspace.as_ref().map(|w| w.root.clone());
    let branch = app.workspace.as_ref().and_then(|w| w.branch.clone());
    enum Act {
        Open(std::path::PathBuf),
        Editor(std::path::PathBuf),
        Reveal(std::path::PathBuf),
        Forget(std::path::PathBuf),
        Close,
    }
    let mut act = None;
    for path in recents.iter().take(8) {
        let (full, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
        let rect = Rect::from_min_size(egui::pos2(full.left() + inset, full.top()), Vec2::new(width, row_h));
        let id = ui.id().with(("palm-project-row", path));
        let response = ui.interact(rect, id, Sense::click());
        let t = hover_t(ui, theme, &response);
        if t > 0.0 {
            ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, (140.0 * t) as u8));
        }
        let is_open = current.as_ref() == Some(path);
        let fg = if is_open { theme.mix(c.text_secondary, c.text, 0.6 + 0.4 * t) } else { theme.mix(c.text_secondary, c.text, t) };
        let icon = if is_open { Icon::FolderOpen } else { Icon::Folder };
        let icon_color = if is_open { c.sky } else { fg };
        icon.paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(15.0)), icon_color, 1.5);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
        let mut right = rect.right() - 10.0;
        if is_open {
            if let Some(branch) = &branch {
                let g = elided(ui, branch, theme::body(11.0), c.text_tertiary, 76.0);
                let w = g.size().x;
                ui.painter().galley(egui::pos2(right - w, rect.center().y - g.size().y / 2.0), g, c.text_tertiary);
                right -= w + 8.0;
            }
        }
        let g = elided(ui, &name, theme::display(13.0), fg, right - rect.left() - 36.0);
        ui.painter().galley(egui::pos2(rect.left() + 36.0, rect.center().y - g.size().y / 2.0), g, fg);
        let tip = if is_open { format!("{}\nClick for a new thread here", path.display()) } else { path.display().to_string() };
        let response = pointer(response, theme).on_hover_text(tip);
        if response.clicked() {
            act = Some(Act::Open(path.clone()));
        }
        response.context_menu(|ui| {
            ui.set_min_width(200.0);
            if components::menu_item(ui, theme, Some(Icon::SquarePen), "New thread here", None, false).clicked() {
                act = Some(Act::Open(path.clone()));
                ui.close_menu();
            }
            if components::menu_item(ui, theme, Some(Icon::External), "Open in editor", None, false).clicked() {
                act = Some(Act::Editor(path.clone()));
                ui.close_menu();
            }
            if components::menu_item(ui, theme, Some(Icon::Folder), "Show in Finder", None, false).clicked() {
                act = Some(Act::Reveal(path.clone()));
                ui.close_menu();
            }
            components::divider(ui, theme);
            if is_open {
                if components::menu_item(ui, theme, Some(Icon::Close), "Close project", None, false).clicked() {
                    act = Some(Act::Close);
                    ui.close_menu();
                }
            } else if components::menu_item(ui, theme, Some(Icon::Trash), "Remove from list", None, false).clicked() {
                act = Some(Act::Forget(path.clone()));
                ui.close_menu();
            }
        });
    }
    match act {
        Some(Act::Open(path)) => {
            if current.as_ref() == Some(&path) {
                app.nav = Nav::Home;
                app.active_thread = None;
                app.focus_composer = true;
            } else if path.is_dir() {
                app.open_workspace_path(path, true);
            } else {
                app.store.settings.recent_workspaces.retain(|p| p != &path);
                app.store.dirty = true;
                app.show_toast(crate::app::ToastKind::Error, "That folder no longer exists".into(), Some(path.display().to_string()));
            }
        }
        Some(Act::Editor(path)) => app.open_in_editor(None, Some(&path)),
        Some(Act::Reveal(path)) => crate::native::reveal_in_finder(&path),
        Some(Act::Forget(path)) => {
            app.store.settings.recent_workspaces.retain(|p| p != &path);
            app.store.dirty = true;
        }
        Some(Act::Close) => app.close_workspace(),
        None => {}
    }
}


/// Avatar, name and a chevron; opens a small account menu above itself.
fn profile_row(app: &mut PalmApp, ui: &mut egui::Ui, theme: &Theme, rect: Rect) {
    let c = &theme.colors;
    let id = ui.id().with("palm-profile-row");
    let popup_id = egui::Id::new("palm-profile-menu");
    let response = ui.interact(rect, id, Sense::click());
    let open = ui.memory(|m| m.is_popup_open(popup_id));
    let t = hover_t(ui, theme, &response).max(if open { 1.0 } else { 0.0 });
    if t > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(theme.radius_small), theme.alpha(c.hover, (180.0 * t) as u8));
    }
    let name = crate::native::user_display_name();
    let avatar = Rect::from_center_size(egui::pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(26.0));
    paint_avatar(ui, theme, avatar, &name);
    let x = avatar.right() + 9.0;
    let max = rect.right() - 30.0 - x;
    let name_g = elided(ui, &name, theme::medium(13.0), c.text, max);
    ui.painter().galley(
        egui::pos2(x, rect.center().y - name_g.size().y / 2.0),
        name_g,
        c.text,
    );
    Icon::ChevronUpDown.paint(
        ui.painter(),
        Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(14.0)),
        theme.mix(c.text_tertiary, c.text, t),
        1.5,
    );
    let response = pointer(response, theme);
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    #[derive(Clone, Copy)]
    enum Pick {
        Settings,
        Appearance,
        Shortcuts,
        Providers,
        OpenProject,
        Quit,
    }
    let mut pick = None;
    egui::popup::popup_above_or_below_widget(
        ui,
        popup_id,
        &response,
        egui::AboveOrBelow::Above,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_width(rect.width() - 12.0);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
            if components::menu_item(ui, theme, Some(Icon::Settings), "Settings", Some("⌘,"), false).clicked() {
                pick = Some(Pick::Settings);
            }
            if components::menu_item(ui, theme, Some(Icon::Palette), "Appearance", None, false).clicked() {
                pick = Some(Pick::Appearance);
            }
            if components::menu_item(ui, theme, Some(Icon::Keyboard), "Keyboard shortcuts", None, false).clicked() {
                pick = Some(Pick::Shortcuts);
            }
            if components::menu_item(ui, theme, Some(Icon::Key), "Accounts & keys", None, false).clicked() {
                pick = Some(Pick::Providers);
            }
            menu_separator(ui, theme);
            if components::menu_item(ui, theme, Some(Icon::FolderOpen), "Open project…", Some("⌘O"), false).clicked() {
                pick = Some(Pick::OpenProject);
            }
            menu_separator(ui, theme);
            if components::menu_item(ui, theme, Some(Icon::LogOut), "Quit Palm", Some("⌘Q"), false).clicked() {
                pick = Some(Pick::Quit);
            }
        },
    );
    match pick {
        Some(Pick::Settings) => app.open_settings(SettingsTab::General),
        Some(Pick::Appearance) => app.open_settings(SettingsTab::Appearance),
        Some(Pick::Shortcuts) => app.open_settings(SettingsTab::Shortcuts),
        Some(Pick::Providers) => app.open_settings(SettingsTab::Providers),
        Some(Pick::OpenProject) => app.pick_workspace(),
        Some(Pick::Quit) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
        None => {}
    }
}

fn menu_separator(ui: &mut egui::Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(4.0), rect.center().y, Stroke::new(1.0_f32, theme.colors.hairline));
}

/// A round avatar with the user's initial on a soft accent wash.
fn paint_avatar(ui: &egui::Ui, theme: &Theme, rect: Rect, name: &str) {
    let c = &theme.colors;
    let painter = ui.painter();
    let fill = theme.mix(c.elevated, c.accent, 0.28);
    painter.circle_filled(rect.center(), rect.width() / 2.0, fill);
    painter.circle_stroke(rect.center(), rect.width() / 2.0 - 0.5, Stroke::new(1.0_f32, c.border));
    let initial: String = name.chars().find(|ch| ch.is_alphanumeric()).map(|ch| ch.to_uppercase().collect()).unwrap_or_else(|| "P".into());
    painter.text(rect.center() + Vec2::new(0.0, 0.5), egui::Align2::CENTER_CENTER, initial, theme::display(rect.height() * 0.46), c.text);
}
