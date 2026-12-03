//! An open thread, laid out like Cursor's agent chat: a centred conversation
//! column where each reply folds its tool calls into one "Explored 3 files,
//! ran 1 command" line, a files-changed card to review, and the composer
//! docked at the bottom. The title lives in the titlebar tab, and changes,
//! files and the terminal open in the side panel.
//!
//! The live agent (`studio.ai`) is the single source of truth while a thread
//! is open; its messages are mirrored into the thread list every frame the
//! agent is working, so the sidebar and Threads page stay current.

use std::time::Instant;

use eframe::egui;
use egui::{CornerRadius, Rect, Sense, Stroke, Vec2};

use crate::app::{ChatEntry, ChatRole, PalmApp, ToastKind, ToolActivity};
use crate::theme::{self, Theme};
use crate::ui::ai_panel::{self, PanelMessage, PanelTool};
use crate::ui::ai_status::{self, Status, StatusKind};
use crate::ui::components;
use crate::ui::composer::{self, ComposerKind};
use crate::ui::icon::Icon;
use crate::ui::{streaming, web_search};

// ---- syncing ----------------------------------------------------------------

fn to_entry(m: &PanelMessage) -> ChatEntry {
    let now = chrono::Local::now();
    let created_at = now - chrono::Duration::from_std(m.created.elapsed()).unwrap_or_default();
    ChatEntry {
        role: if m.user { ChatRole::User } else { ChatRole::Assistant },
        text: m.text.clone(),
        reasoning: if m.reasoning.is_empty() { None } else { Some(m.reasoning.clone()) },
        tool_calls: m
            .tools
            .iter()
            .map(|t| ToolActivity { name: t.name.clone(), summary: t.summary.clone(), status: t.status, output: t.output.clone() })
            .collect(),
        created_at,
        usage: None,
        error: m.error.clone(),
        duration: m.finished.map(|f| f.duration_since(m.created)),
    }
}

fn to_panel(e: &ChatEntry) -> PanelMessage {
    let ago = (chrono::Local::now() - e.created_at).to_std().unwrap_or_default();
    let created = Instant::now().checked_sub(ago).unwrap_or_else(Instant::now);
    PanelMessage {
        user: e.role == ChatRole::User,
        text: e.text.clone(),
        reasoning: e.reasoning.clone().unwrap_or_default(),
        tools: e
            .tool_calls
            .iter()
            .map(|t| PanelTool { name: t.name.clone(), summary: t.summary.clone(), status: t.status, output: t.output.clone(), expanded: false })
            .collect(),
        error: e.error.clone(),
        created,
        finished: Some(e.duration.map_or(created, |d| created + d)),
    }
}

/// Mirror the live agent conversation into its thread.
pub fn sync_live_thread(app: &mut PalmApp) {
    let Some(id) = app.agent_thread.clone() else { return };
    let running = app.studio.ai.running;
    let live = &app.studio.ai.messages;
    let Some(t) = app.threads.iter_mut().find(|t| t.id == id) else { return };
    let stale = running
        || t.messages.len() != live.len()
        || t.messages.last().map(|m| (m.text.len(), m.tool_calls.len())) != live.last().map(|m| (m.text.len(), m.tools.len()));
    if stale {
        t.messages = live.iter().map(to_entry).collect();
        t.updated_at = chrono::Local::now();
    }
}

/// Make `id` the live agent conversation (when the agent is idle).
fn attach(app: &mut PalmApp, id: &str) {
    if app.studio.ai.running || app.agent_thread.as_deref() == Some(id) {
        return;
    }
    sync_live_thread(app);
    let Some(t) = app.threads.iter().find(|t| t.id == id) else { return };
    let messages: Vec<PanelMessage> = t.messages.iter().map(to_panel).collect();
    app.studio.ai.new_thread();
    app.studio.ai.messages = messages;
    app.studio.ai.cli_session = None;
    app.studio.ai.scroll_to_bottom = true;
    app.agent_thread = Some(id.to_string());
}

// ---- thread actions ---------------------------------------------------------

pub fn transcript(t: &crate::app::Thread) -> String {
    let mut out = format!("# {}\n\n", t.title);
    for m in &t.messages {
        let who = match m.role {
            ChatRole::User => "You",
            ChatRole::Assistant => "Palm",
            ChatRole::System => "System",
            ChatRole::Tool => "Tool",
        };
        out.push_str(&format!("**{who}** · {}\n\n", m.created_at.format("%b %-d, %H:%M")));
        for tool in &m.tool_calls {
            out.push_str(&format!("- `{}` {}\n", tool.name, tool.summary));
        }
        if !m.tool_calls.is_empty() {
            out.push('\n');
        }
        out.push_str(m.text.trim());
        out.push_str("\n\n");
    }
    out
}

/// The shared thread menu (header ··· and sidebar right-click).
pub fn thread_menu(ui: &mut egui::Ui, app: &mut PalmApp, id: &str) {
    let theme = app.theme.clone();
    let Some(t) = app.threads.iter().find(|t| t.id == id).cloned() else { return };
    ui.set_min_width(220.0);
    if components::menu_item(ui, &theme, Some(Icon::Pin), if t.pinned { "Unpin" } else { "Pin to top" }, None, false).clicked() {
        if let Some(t) = app.threads.iter_mut().find(|t| t.id == id) {
            t.pinned = !t.pinned;
        }
        ui.close_menu();
    }
    if components::menu_item(ui, &theme, Some(Icon::Pencil), "Rename…", None, false).clicked() {
        app.renaming = Some((id.to_string(), t.title.clone()));
        ui.close_menu();
    }
    if components::menu_item(ui, &theme, Some(Icon::Copy), "Copy as Markdown", None, false).clicked() {
        ui.ctx().copy_text(transcript(&t));
        app.show_toast(ToastKind::Success, "Transcript copied".into(), None);
        ui.close_menu();
    }
    if components::menu_item(ui, &theme, Some(Icon::Download), "Export transcript…", None, false).clicked() {
        let name = format!("{}.md", t.title.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect::<String>().trim());
        if let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter("Markdown", &["md"]).save_file() {
            match std::fs::write(&path, transcript(&t)) {
                Ok(_) => app.show_toast(ToastKind::Success, "Transcript exported".into(), Some(path.display().to_string())),
                Err(e) => app.show_toast(ToastKind::Error, "Could not export".into(), Some(e.to_string())),
            }
        }
        ui.close_menu();
    }
    components::divider(ui, &theme);
    if components::menu_item(ui, &theme, Some(Icon::Trash), "Delete thread", None, false).clicked() {
        delete_thread(app, id);
        ui.close_menu();
    }
}

pub fn delete_thread(app: &mut PalmApp, id: &str) {
    if app.agent_thread.as_deref() == Some(id) {
        app.studio.ai.new_thread();
        app.agent_thread = None;
    }
    app.threads.retain(|t| t.id != id);
    if app.active_thread.as_deref() == Some(id) {
        app.new_thread();
    }
    app.show_toast(ToastKind::Info, "Thread deleted".into(), None);
}

/// The rename sheet, drawn over everything.
pub fn show_rename(app: &mut PalmApp, ctx: &egui::Context) {
    let Some((id, mut title)) = app.renaming.clone() else { return };
    let theme = app.theme.clone();
    let c = &theme.colors;
    let mut done = false;
    let mut cancel = false;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("palm-rename-scrim")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(r, CornerRadius::ZERO, theme.alpha(egui::Color32::BLACK, 110));
        if resp.clicked() {
            cancel = true;
        }
    });
    egui::Area::new(egui::Id::new("palm-rename"))
        .order(egui::Order::Tooltip)
        .fixed_pos(egui::pos2(screen.center().x - 190.0, screen.top() + screen.height() * 0.3))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(c.elevated)
                .corner_radius(CornerRadius::same(16))
                .stroke(Stroke::new(1.0_f32, c.border_strong))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(344.0);
                    ui.label(egui::RichText::new("Rename thread").font(theme::title(17.0)).color(c.text));
                    ui.add_space(12.0);
                    let r = components::text_field(ui, &theme, &mut title, "Thread title", 344.0, false, false);
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        done = true;
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if components::button(ui, &theme, components::ButtonSpec::new("Rename").kind(components::ButtonKind::Primary)).clicked() {
                            done = true;
                        }
                        if components::button(ui, &theme, components::ButtonSpec::new("Cancel").kind(components::ButtonKind::Ghost)).clicked() {
                            cancel = true;
                        }
                    });
                });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        cancel = true;
    }
    if done && !title.trim().is_empty() {
        if let Some(t) = app.threads.iter_mut().find(|t| t.id == id) {
            t.title = title.trim().to_string();
        }
        app.renaming = None;
    } else if cancel {
        app.renaming = None;
    } else {
        app.renaming = Some((id, title));
    }
}

// ---- view -------------------------------------------------------------------

pub fn show(app: &mut PalmApp, ui: &mut egui::Ui, rect: Rect, id: String) {
    attach(app, &id);
    let theme = app.theme.clone();
    let c = theme.colors.clone();
    let live = app.agent_thread.as_deref() == Some(id.as_str());
    let Some(thread) = app.threads.iter().find(|t| t.id == id).cloned() else { return };

    let body = rect;
    let column_w = (body.width() - 64.0).clamp(300.0, 720.0);
    let composer_h = 118.0;
    let footer_h = composer::CONTEXT_ROW_H;
    let composer_rect = Rect::from_min_size(
        egui::pos2(body.center().x - column_w / 2.0, body.bottom() - footer_h - composer_h - 12.0),
        Vec2::new(column_w, composer_h),
    );
    let footer = Rect::from_min_size(egui::pos2(composer_rect.left(), composer_rect.bottom() + 4.0), Vec2::new(column_w, footer_h));
    let list_rect = Rect::from_min_max(body.min, egui::pos2(body.right(), composer_rect.top() - 6.0));

    // What the files-changed card under the last reply shows.
    let changes: Vec<crate::core::git::GitChange> = app.workspace.as_ref().map(|w| w.status.changes.clone()).unwrap_or_default();

    // Messages.
    let mut stored: Vec<PanelMessage> = if live { Vec::new() } else { thread.messages.iter().map(to_panel).collect() };
    let mut scroll = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
    scroll.set_clip_rect(list_rect);
    let stick = app.studio.ai.scroll_to_bottom || app.studio.ai.running;
    let mut copied: Option<String> = None;
    let mut approve: Option<(u64, bool)> = None;
    let mut retry = false;
    let mut landing = false;
    let mut card: Option<CardAction> = None;
    egui::ScrollArea::vertical()
        .id_salt(("thread-scroll", &id))
        .auto_shrink([false, false])
        .stick_to_bottom(stick)
        .show(&mut scroll, |ui| {
            ui.add_space(24.0);
            let pad = ((ui.available_width() - column_w) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(column_w);
                    let running = app.studio.ai.running && live;
                    let messages: &mut Vec<PanelMessage> = if live { &mut app.studio.ai.messages } else { &mut stored };
                    let count = messages.len();
                    let last_reply = messages.iter().rposition(|m| !m.user);
                    for (i, m) in messages.iter_mut().enumerate() {
                        let last = i + 1 == count;
                        if m.user {
                            user_bubble(ui, &theme, m, column_w);
                            ui.add_space(18.0);
                        } else {
                            let reply = egui::Id::new(("palm-reply", &id, i));
                            let can_retry = Some(i) == last_reply;
                            landing |= assistant(ui, &theme, m, reply, column_w, last && running, can_retry, &mut copied, &mut retry);
                            if Some(i) == last_reply && !running && !changes.is_empty() && m.tools.iter().any(|t| tool_kind(&t.name) == ToolKind::Edit) {
                                ui.add_space(10.0);
                                if let Some(action) = changes_card(ui, &theme, &changes, column_w) {
                                    card = Some(action);
                                }
                            }
                            ui.add_space(26.0);
                        }
                    }
                    if live {
                        if let Some(request) = app.studio.ai.approval.clone() {
                            let can = app.studio.ai.run.is_some();
                            ai_panel::approval_card(ui, &theme, &request, can, &mut approve);
                            ui.add_space(14.0);
                        }
                        if let Some((title, detail)) = app.studio.ai.error.clone() {
                            ai_panel::error_card(ui, &theme, &title, detail.as_deref());
                            ui.add_space(14.0);
                        }
                    }
                    ui.add_space(24.0);
                });
            });
        });
    // Words keep landing after the agent finishes; keep following them.
    app.studio.ai.scroll_to_bottom = landing && live;
    // The copy buttons turn into a check, so no toast is needed.
    if let Some(text) = copied {
        ui.ctx().copy_text(text);
    }
    if retry {
        if let Some(prompt) = app.studio.ai.last_prompt.clone() {
            app.composer = prompt;
            app.focus_composer = true;
        }
    }
    if let Some((rid, ok)) = approve {
        if let Some(run) = &app.studio.ai.run {
            if ok {
                run.approve(rid)
            } else {
                run.deny(rid)
            }
        }
        app.studio.ai.approval = None;
    }
    match card {
        Some(CardAction::Review) => {
            app.studio.diff = None;
            app.open_panel(crate::ui::side_panel::PanelTab::Changes);
        }
        Some(CardAction::Diff { path, staged }) => {
            if let Some(root) = app.workspace.as_ref().map(|w| w.root.clone()) {
                app.handle_git_event(crate::ui::git_panel::GitEvent::ShowDiff { path, staged }, &root);
                app.open_panel(crate::ui::side_panel::PanelTab::Changes);
            }
        }
        None => {}
    }

    // Fade the list into the composer.
    let fade = Rect::from_min_max(egui::pos2(body.left(), composer_rect.top() - 26.0), egui::pos2(body.right(), composer_rect.top()));
    paint_fade(ui, fade, c.panel);
    composer::show(app, ui, composer_rect, ComposerKind::Thread);
    composer::context_row(app, ui, footer, ComposerKind::Thread);
}

fn paint_fade(ui: &egui::Ui, rect: Rect, color: egui::Color32) {
    let mut mesh = egui::Mesh::default();
    let top = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), color);
    mesh.colored_vertex(rect.left_bottom(), color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

pub(crate) fn user_bubble(ui: &mut egui::Ui, theme: &Theme, m: &PanelMessage, width: f32) {
    let c = &theme.colors;
    let max = (width * 0.8).max(160.0);
    let job = ai_panel::inline_job(&m.text, theme, 14.0, max - 30.0, c.text);
    let galley = ui.painter().layout_job(job);
    let bw = galley.size().x + 30.0;
    let bh = galley.size().y + 22.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, bh), Sense::hover());
    let bubble = Rect::from_min_size(egui::pos2(rect.right() - bw, rect.top()), Vec2::new(bw, bh));
    ui.painter().rect(bubble, CornerRadius::same(14), c.elevated, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    ui.painter().galley(bubble.min + Vec2::new(15.0, 11.0), galley, c.text);
    if resp.hovered() {
        let ir = Rect::from_center_size(egui::pos2(bubble.left() - 18.0, bubble.center().y), Vec2::splat(24.0));
        let r = ui.interact(ir, ui.id().with(("copy-user", m.created)), Sense::click());
        components::paint_icon_button(ui, theme, ir, &r, Icon::Copy, false);
        if r.clicked() {
            ui.ctx().copy_text(m.text.clone());
        }
    }
}

/// Draw one reply. Returns whether its words are still landing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn assistant(
    ui: &mut egui::Ui,
    theme: &Theme,
    m: &mut PanelMessage,
    id: egui::Id,
    width: f32,
    working: bool,
    can_retry: bool,
    copied: &mut Option<String>,
    retry: &mut bool,
) -> bool {
    let c = &theme.colors;
    let ctx = ui.ctx().clone();
    // What the agent is doing right now, or how long it worked. When the
    // model reasoned, the line itself opens to show its thinking.
    let thinking = !m.reasoning.trim().is_empty();
    let thought_id = id.with("thought");
    let open = thinking && ctx.data(|d| d.get_temp::<bool>(thought_id)).unwrap_or(false);
    let line = ai_status::show(ui, theme, id.with("status"), &status_of(m, working), thinking.then_some(open));
    if thinking && line.clicked() {
        ctx.data_mut(|d| d.insert_temp(thought_id, !open));
    }
    if open {
        folded_body(ui, theme, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(m.reasoning.trim()).font(theme::body(12.5)).color(c.text_tertiary)).wrap());
        });
        ui.add_space(6.0);
    } else {
        ui.add_space(2.0);
    }
    if let Some(web) = web_search::collect(&m.tools, working) {
        web_search::show(ui, theme, id.with("web"), &web, width);
        ui.add_space(10.0);
    }
    let summary = Activity::of(m.tools.iter().filter(|t| tool_kind(&t.name) != ToolKind::Web));
    if summary.total() > 0 {
        let mut parts = summary.phrases(c.text_secondary, c.text_tertiary);
        if summary.waiting > 0 {
            parts.push((" · needs approval".to_string(), c.warning));
        }
        if summary.failed > 0 {
            parts.push((format!(" · {} failed", summary.failed), c.danger));
        }
        let (icon, tint) = if summary.edits > 0 { (Icon::Pencil, c.sand) } else if summary.commands > 0 && summary.files + summary.searches == 0 { (Icon::Terminal, c.sage) } else { (Icon::Search, c.sky) };
        let open = fold_row(ui, theme, id.with("activity"), icon, tint, &parts, working);
        if open {
            folded_body(ui, theme, |ui| {
                for t in m.tools.iter_mut().filter(|t| tool_kind(&t.name) != ToolKind::Web) {
                    ai_panel::tool_row(ui, theme, t);
                }
            });
        }
        ui.add_space(10.0);
    }
    // The reply arrives word by word while the agent writes it.
    let frame = streaming::pace(&ctx, theme, id.with("stream"), &m.text, working);
    let visible = &m.text[..frame.visible.min(m.text.len())];
    if !visible.trim().is_empty() {
        let end = crate::ui::rich_text::render_with(ui, theme, visible, width, copied, frame.reveal.as_ref());
        if !frame.settled {
            streaming::caret(ui, theme, id.with("stream"), end);
        }
    }
    if let Some(err) = &m.error {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(err).font(theme::body(12.5)).color(c.danger));
    }
    if frame.settled && !working && !m.text.trim().is_empty() {
        ui.add_space(4.0);
        let actions = streaming::actions(ui, theme, id.with("actions"), &m.text, can_retry);
        if let Some(text) = actions.copy {
            *copied = Some(text);
        }
        if actions.retry {
            *retry = true;
        }
    }
    streaming::pacing(&ctx, id.with("stream"))
}

/// The status line for a reply: the tool in flight decides the state while
/// the agent works; afterwards it is how long the run took.
fn status_of(m: &PanelMessage, working: bool) -> Status {
    use crate::app::ToolStatus;
    let took = m.finished.map(|f| f.duration_since(m.created)).unwrap_or_else(|| m.created.elapsed());
    let secs = took.as_secs();
    let make = |kind: StatusKind, label: &str, detail: Option<String>, site: Option<String>, shimmer: bool| Status {
        kind,
        label: label.to_string(),
        detail,
        site,
        elapsed: Some(secs),
        shimmer,
    };
    if !working {
        let time = m.finished.filter(|f| *f > m.created).map(|_| ai_status::format_elapsed(secs));
        let (kind, label) = if m.error.is_some() {
            (StatusKind::Error, time.map_or("Failed".to_string(), |t| format!("Failed after {t}")))
        } else {
            (StatusKind::Done, time.map_or("Done".to_string(), |t| format!("Worked for {t}")))
        };
        return Status { kind, label, detail: None, site: None, elapsed: None, shimmer: false };
    }
    if let Some(t) = m.tools.iter().rev().find(|t| t.status == ToolStatus::WaitingApproval) {
        return make(StatusKind::Other, "Waiting for approval", detail_of(t), None, false);
    }
    if let Some(t) = m.tools.iter().rev().find(|t| t.status == ToolStatus::Running) {
        let detail = detail_of(t);
        return match tool_kind(&t.name) {
            ToolKind::Web if web_search::is_fetch(&t.name) => {
                let url = detail.unwrap_or_default();
                let site = (!url.is_empty()).then(|| url.clone());
                let host = (!url.is_empty()).then(|| web_search::host_of(&url));
                make(StatusKind::Researching, "Researching", host, site, true)
            }
            ToolKind::Web => make(StatusKind::Researching, "Researching", detail, None, true),
            ToolKind::Search => make(StatusKind::Researching, "Searching", detail, None, true),
            ToolKind::Read => make(StatusKind::Analyzing, "Reading", detail, None, true),
            ToolKind::Command => make(StatusKind::Other, "Running", detail, None, true),
            ToolKind::Edit => make(StatusKind::Writing, "Editing", detail, None, true),
            ToolKind::Other => make(StatusKind::Analyzing, "Working", Some(t.name.clone()), None, true),
        };
    }
    if m.text.trim().is_empty() {
        make(StatusKind::Thinking, "Thinking", None, None, true)
    } else {
        make(StatusKind::Writing, "Writing", None, None, true)
    }
}

/// What a tool call is working on, for the status line: the file it reads
/// or edits, the command it runs, the query it searches.
fn detail_of(t: &PanelTool) -> Option<String> {
    let rest = t.summary.split_once(char::is_whitespace).map(|(_, r)| r.trim()).unwrap_or("");
    let first = rest.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        return None;
    }
    let path_like = !first.contains(char::is_whitespace) && first.contains('/');
    Some(match tool_kind(&t.name) {
        ToolKind::Read | ToolKind::Edit if path_like => first.trim_end_matches('/').rsplit('/').next().unwrap_or(first).to_string(),
        _ => first.to_string(),
    })
}

/// One clickable summary line that folds its details away: a tinted icon,
/// the text parts in their colours, and a chevron that shows on hover.
/// Opens by default while `default_open`; returns whether it is open.
fn fold_row(ui: &mut egui::Ui, theme: &Theme, id: egui::Id, icon: Icon, tint: egui::Color32, parts: &[(String, egui::Color32)], default_open: bool) -> bool {
    let c = &theme.colors;
    let stored = ui.data(|d| d.get_temp::<bool>(id));
    let mut open = stored.unwrap_or(default_open);
    let mut job = egui::text::LayoutJob::default();
    for (text, color) in parts {
        job.append(text, 0.0, egui::TextFormat { font_id: theme::body(13.0), color: *color, ..Default::default() });
    }
    job.wrap = egui::text::TextWrapping { max_width: (ui.available_width() - 60.0).max(80.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.painter().layout_job(job);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    let t = components::hover_t(ui, theme, &resp);
    if t > 0.0 {
        ui.painter().rect_filled(rect.expand2(Vec2::new(6.0, 0.0)), CornerRadius::same(7), theme.alpha(c.hover, (150.0 * t) as u8));
    }
    let icon_rect = Rect::from_center_size(egui::pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(14.0));
    icon.paint(ui.painter(), icon_rect, tint, 1.6);
    let text_w = galley.size().x;
    ui.painter().galley(egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0), galley, c.text_secondary);
    if t > 0.0 || open {
        let chev = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        chev.paint(
            ui.painter(),
            Rect::from_center_size(egui::pos2(rect.left() + 24.0 + text_w + 10.0, rect.center().y), Vec2::splat(11.0)),
            theme.alpha(c.text_tertiary, (255.0 * t.max(if open { 0.7 } else { 0.0 })) as u8),
            1.6,
        );
    }
    if components::pointer(resp, theme).clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    open
}

/// The details under an open fold: indented, with a hairline on the left.
fn folded_body(ui: &mut egui::Ui, theme: &Theme, add: impl FnOnce(&mut egui::Ui)) {
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 4.0).max(60.0));
            ui.add_space(2.0);
            add(ui);
            ui.add_space(2.0);
        });
    });
    let bottom = ui.min_rect().bottom();
    ui.painter().vline(left + 7.5, top..=bottom, Stroke::new(1.0_f32, theme.colors.hairline));
}

enum CardAction {
    Review,
    Diff { path: String, staged: bool },
}

/// "4 files changed · Review", with the first few files listed.
fn changes_card(ui: &mut egui::Ui, theme: &Theme, changes: &[crate::core::git::GitChange], width: f32) -> Option<CardAction> {
    use crate::core::git::ChangeKind;
    let c = &theme.colors;
    let shown = changes.len().min(4);
    let row_h = 28.0;
    let head_h = 38.0;
    let more = changes.len() > shown;
    let h = head_h + shown as f32 * row_h + if more { 26.0 } else { 0.0 } + 6.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(12), c.elevated, Stroke::new(1.0_f32, c.border), egui::StrokeKind::Inside);
    let mut action = None;

    let head = Rect::from_min_size(rect.min, Vec2::new(width, head_h));
    Icon::GitBranch.paint(ui.painter(), Rect::from_center_size(egui::pos2(head.left() + 18.0, head.center().y), Vec2::splat(14.0)), c.sunset, 1.6);
    let n = changes.len();
    let label = format!("{n} file{} changed", if n == 1 { "" } else { "s" });
    ui.painter().text(egui::pos2(head.left() + 34.0, head.center().y), egui::Align2::LEFT_CENTER, label, theme::medium(13.0), c.text);
    let review_g = ui.painter().layout_no_wrap("Review".to_string(), theme::medium(12.0), c.bg);
    let review = Rect::from_min_size(egui::pos2(head.right() - 12.0 - review_g.size().x - 22.0, head.center().y - 12.0), Vec2::new(review_g.size().x + 22.0, 24.0));
    let resp = ui.interact(review, ui.id().with("changes-card-review"), Sense::click());
    let t = components::hover_t(ui, theme, &resp);
    ui.painter().rect_filled(review, CornerRadius::same(7), theme.mix(c.text, c.text_secondary, t * 0.25));
    ui.painter().galley(egui::pos2(review.left() + 11.0, review.center().y - review_g.size().y / 2.0), review_g, c.bg);
    if components::pointer(resp, theme).on_hover_text("Review in the side panel  ⇧⌘G").clicked() {
        action = Some(CardAction::Review);
    }
    ui.painter().hline(rect.x_range().shrink(1.0), head.bottom(), Stroke::new(1.0_f32, c.hairline));

    let mut y = head.bottom() + 3.0;
    for ch in changes.iter().take(shown) {
        let r = Rect::from_min_size(egui::pos2(rect.left() + 4.0, y), Vec2::new(width - 8.0, row_h));
        let resp = ui.interact(r, ui.id().with(("changes-card-row", &ch.path, ch.staged)), Sense::click());
        let t = components::hover_t(ui, theme, &resp);
        if t > 0.0 {
            ui.painter().rect_filled(r, CornerRadius::same(8), theme.alpha(c.hover, (255.0 * t) as u8));
        }
        let color = match ch.kind {
            ChangeKind::Added | ChangeKind::Untracked => c.sage,
            ChangeKind::Deleted => c.danger,
            ChangeKind::Conflicted => c.warning,
            _ => c.sand,
        };
        ui.painter().text(egui::pos2(r.left() + 14.0, r.center().y), egui::Align2::CENTER_CENTER, ch.kind.letter(), theme::mono(11.5), color);
        let name = ch.file_name().to_string();
        let name_g = components::elided(ui, &name, theme::body(12.5), c.text, (r.width() * 0.5).max(60.0));
        let name_w = name_g.size().x;
        ui.painter().galley(egui::pos2(r.left() + 30.0, r.center().y - name_g.size().y / 2.0), name_g, c.text);
        let dir = ch.directory().to_string();
        if !dir.is_empty() {
            let x = r.left() + 30.0 + name_w + 8.0;
            let dir_g = components::elided(ui, &dir, theme::body(11.5), c.text_tertiary, (r.right() - 10.0 - x).max(10.0));
            ui.painter().galley(egui::pos2(x, r.center().y - dir_g.size().y / 2.0), dir_g, c.text_tertiary);
        }
        if components::pointer(resp, theme).on_hover_text(format!("Show the diff of {}", ch.path)).clicked() {
            action = Some(CardAction::Diff { path: ch.path.clone(), staged: ch.staged });
        }
        y += row_h;
    }
    if more {
        let extra = changes.len() - shown;
        let r = Rect::from_min_size(egui::pos2(rect.left() + 4.0, y), Vec2::new(width - 8.0, 24.0));
        let resp = ui.interact(r, ui.id().with("changes-card-more"), Sense::click());
        let t = components::hover_t(ui, theme, &resp);
        ui.painter().text(egui::pos2(r.left() + 30.0, r.center().y), egui::Align2::LEFT_CENTER, format!("and {extra} more"), theme::body(12.0), theme.mix(c.text_tertiary, c.text_secondary, t));
        if components::pointer(resp, theme).clicked() {
            action = Some(CardAction::Review);
        }
    }
    action
}

// ---- tool activity ------------------------------------------------------------

/// What a tool call did, judged by its name across Palm's own agent, Claude
/// Code, Codex, Gemini, OpenCode, Copilot CLI, Cursor and Grok Build (whose
/// ACP kinds — read, search, execute, fetch, edit — are listed too).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToolKind {
    Read,
    Search,
    /// Web searches and page fetches: shown in the web search card.
    Web,
    Command,
    Edit,
    Other,
}

pub(crate) fn tool_kind(name: &str) -> ToolKind {
    match name.to_ascii_lowercase().as_str() {
        "read_file" | "read" | "view" | "list_directory" | "list" | "ls" | "list_dir" | "glob" | "read_many_files" | "notebookread" | "git_status"
        | "git_diff" | "git_log" | "git_blame" | "read_diagnostics" => ToolKind::Read,
        "search_files" | "search_symbols" | "grep" | "search_file_content" | "codebase_search" | "search" => ToolKind::Search,
        "websearch" | "web_search" | "google_web_search" | "webfetch" | "web_fetch" | "fetch_url" | "fetch" => ToolKind::Web,
        "run_command" | "bash" | "shell" | "run_shell_command" | "exec_command" | "local_shell" | "run_terminal_cmd" | "execute" | "powershell" => {
            ToolKind::Command
        }
        "write_file" | "create_file" | "create" | "apply_patch" | "patch" | "edit" | "multiedit" | "write" | "replace" | "delete_file" | "delete"
        | "move" | "rename_file" | "notebookedit" | "edit_file" | "search_replace" | "str_replace_editor" | "str_replace_based_edit_tool" => {
            ToolKind::Edit
        }
        _ => ToolKind::Other,
    }
}

/// Counts behind a reply's summary line.
#[derive(Default, Debug, PartialEq, Eq)]
struct Activity {
    files: usize,
    searches: usize,
    commands: usize,
    other: usize,
    /// Edit calls, and the distinct files they touched.
    edits: usize,
    edited_files: usize,
    running: usize,
    waiting: usize,
    failed: usize,
}

impl Activity {
    fn of<'a>(tools: impl IntoIterator<Item = &'a PanelTool>) -> Self {
        use crate::app::ToolStatus;
        let mut a = Activity::default();
        let mut edited: Vec<String> = Vec::new();
        let mut counted_files = 0;
        for t in tools {
            match t.status {
                ToolStatus::Running => a.running += 1,
                ToolStatus::WaitingApproval => a.waiting += 1,
                ToolStatus::Failed => a.failed += 1,
                ToolStatus::Success => {}
            }
            match tool_kind(&t.name) {
                ToolKind::Read => a.files += 1,
                ToolKind::Search => a.searches += 1,
                ToolKind::Web => {}
                ToolKind::Command => a.commands += 1,
                ToolKind::Other => a.other += 1,
                ToolKind::Edit => {
                    a.edits += 1;
                    if matches!(t.status, ToolStatus::Success | ToolStatus::Running) {
                        // Summaries read "<verb> <path>"; Codex reports "Edit 3 file(s)".
                        let rest = t.summary.split_once(' ').map(|(_, r)| r.trim()).unwrap_or("");
                        if let Some(n) = rest.strip_suffix(" file(s)").and_then(|n| n.parse::<usize>().ok()) {
                            counted_files += n;
                        } else {
                            let key = if rest.is_empty() { t.summary.clone() } else { rest.to_string() };
                            if !edited.contains(&key) {
                                edited.push(key);
                            }
                        }
                    }
                }
            }
        }
        a.edited_files = edited.len() + counted_files;
        a
    }

    fn total(&self) -> usize {
        self.files + self.searches + self.commands + self.other + self.edits
    }

    /// "Explored 3 files, 2 searches, ran 1 command, edited 2 files", as
    /// (text, colour) parts: verbs in `lead`, counts in `detail`.
    fn phrases(&self, lead: egui::Color32, detail: egui::Color32) -> Vec<(String, egui::Color32)> {
        fn count(n: usize, one: &str, many: &str) -> String {
            format!("{n} {}", if n == 1 { one } else { many })
        }
        let mut groups: Vec<(&str, String)> = Vec::new();
        let explored: Vec<String> = [(self.files, "file", "files"), (self.searches, "search", "searches"), (self.other, "tool", "tools")]
            .into_iter()
            .filter(|(n, _, _)| *n > 0)
            .map(|(n, one, many)| count(n, one, many))
            .collect();
        if !explored.is_empty() {
            groups.push(("explored", explored.join(", ")));
        }
        if self.commands > 0 {
            groups.push(("ran", count(self.commands, "command", "commands")));
        }
        if self.edits > 0 {
            let n = self.edited_files.max(1);
            groups.push(("edited", count(n, "file", "files")));
        }
        let mut parts = Vec::new();
        for (i, (verb, rest)) in groups.into_iter().enumerate() {
            let verb = if i == 0 {
                let mut chars = verb.chars();
                chars.next().map(|f| f.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
            } else {
                format!(", {verb}")
            };
            parts.push((verb, lead));
            parts.push((format!(" {rest}"), detail));
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ToolStatus;

    fn tool(name: &str, summary: &str, status: ToolStatus) -> PanelTool {
        PanelTool { name: name.into(), summary: summary.into(), status, output: String::new(), expanded: false }
    }

    fn text(parts: &[(String, egui::Color32)]) -> String {
        parts.iter().map(|(t, _)| t.as_str()).collect()
    }

    #[test]
    fn tools_are_classified_across_agents() {
        assert_eq!(tool_kind("read_file"), ToolKind::Read);
        assert_eq!(tool_kind("Read"), ToolKind::Read);
        assert_eq!(tool_kind("Glob"), ToolKind::Read);
        assert_eq!(tool_kind("Grep"), ToolKind::Search);
        assert_eq!(tool_kind("search_files"), ToolKind::Search);
        assert_eq!(tool_kind("Bash"), ToolKind::Command);
        assert_eq!(tool_kind("run_command"), ToolKind::Command);
        assert_eq!(tool_kind("Edit"), ToolKind::Edit);
        assert_eq!(tool_kind("apply_patch"), ToolKind::Edit);
        assert_eq!(tool_kind("mcp__github__create_issue"), ToolKind::Other);
        assert_eq!(tool_kind("WebSearch"), ToolKind::Web);
        assert_eq!(tool_kind("webfetch"), ToolKind::Web);
        assert_eq!(tool_kind("fetch_url"), ToolKind::Web);
    }

    #[test]
    fn the_status_line_follows_the_tool_in_flight() {
        let mut m = PanelMessage { user: false, text: String::new(), reasoning: String::new(), tools: Vec::new(), error: None, created: Instant::now(), finished: None };
        assert_eq!(status_of(&m, true).kind, StatusKind::Thinking);
        m.tools.push(tool("Read", "Read /tmp/proj/src/greet.py", ToolStatus::Running));
        let s = status_of(&m, true);
        assert_eq!((s.kind, s.label.as_str(), s.detail.as_deref()), (StatusKind::Analyzing, "Reading", Some("greet.py")));
        m.tools.push(tool("Bash", "Bash cargo test --release", ToolStatus::Running));
        assert_eq!(status_of(&m, true).detail.as_deref(), Some("cargo test --release"));
        m.tools.push(tool("WebFetch", "WebFetch https://developer.mozilla.org/en-US/", ToolStatus::Running));
        let s = status_of(&m, true);
        assert_eq!((s.detail.as_deref(), s.site.as_deref()), (Some("developer.mozilla.org"), Some("https://developer.mozilla.org/en-US/")));
        m.text = "Done.".into();
        m.tools.clear();
        assert_eq!(status_of(&m, true).kind, StatusKind::Writing);
        m.finished = Some(m.created + std::time::Duration::from_secs(65));
        assert_eq!(status_of(&m, false).label, "Worked for 1m 05s");
        m.error = Some("The response stopped early.".into());
        assert_eq!(status_of(&m, false).label, "Failed after 1m 05s");
        m.finished = Some(m.created);
        m.error = None;
        assert_eq!(status_of(&m, false).label, "Done");
    }

    #[test]
    fn summary_reads_like_cursor() {
        let tools = vec![
            tool("Read", "Read src/a.rs", ToolStatus::Success),
            tool("Read", "Read src/b.rs", ToolStatus::Success),
            tool("Read", "Read src/c.rs", ToolStatus::Success),
            tool("Grep", "Grep fn main", ToolStatus::Success),
            tool("Grep", "Grep todo", ToolStatus::Success),
            tool("Bash", "Bash cargo test", ToolStatus::Success),
        ];
        let a = Activity::of(&tools);
        let parts = a.phrases(egui::Color32::WHITE, egui::Color32::GRAY);
        assert_eq!(text(&parts), "Explored 3 files, 2 searches, ran 1 command");
    }

    #[test]
    fn edits_count_distinct_files() {
        let tools = vec![
            tool("Edit", "Edit src/a.rs", ToolStatus::Success),
            tool("Edit", "Edit src/a.rs", ToolStatus::Success),
            tool("Write", "Write src/b.rs", ToolStatus::Success),
            tool("apply_patch", "Edit 3 file(s)", ToolStatus::Success),
            tool("Edit", "Edit src/c.rs", ToolStatus::Failed),
        ];
        let a = Activity::of(&tools);
        assert_eq!(a.edits, 5);
        assert_eq!(a.edited_files, 5);
        assert_eq!(a.failed, 1);
        assert_eq!(text(&a.phrases(egui::Color32::WHITE, egui::Color32::GRAY)), "Edited 5 files");
    }

    #[test]
    fn commands_alone_lead_with_ran() {
        let a = Activity::of(&[tool("run_command", "Run ls", ToolStatus::Running)]);
        assert_eq!(a.running, 1);
        assert_eq!(text(&a.phrases(egui::Color32::WHITE, egui::Color32::GRAY)), "Ran 1 command");
    }
}
