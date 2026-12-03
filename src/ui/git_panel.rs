//! Source control: real git status, staging, commits, branches and history.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

use crate::core::git::{ChangeKind, DiffMode, GitChange, GitCommit, GitService, GitStatus};
use crate::theme::Theme;
use crate::ui::components;
use crate::ui::icon::Icon;

pub enum GitEvent {
    OpenFile { path: PathBuf, staged: bool },
    ShowDiff { path: String, staged: bool },
    Refresh,
    Toast { ok: bool, message: String, detail: Option<String> },
}

enum Outcome {
    Ok(String),
    Err(String),
    History(Vec<GitCommit>),
}

pub struct GitState {
    pub message: String,
    pub staged_open: bool,
    pub changes_open: bool,
    pub history_open: bool,
    pub history: Vec<GitCommit>,
    pub busy: bool,
    pub last_error: Option<String>,
    rx: Option<Receiver<Outcome>>,
    pub confirm_discard: Option<String>,
}

impl Default for GitState {
    fn default() -> Self {
        Self {
            message: String::new(),
            staged_open: true,
            changes_open: true,
            history_open: false,
            history: Vec::new(),
            busy: false,
            last_error: None,
            rx: None,
            confirm_discard: None,
        }
    }
}

impl GitState {
    pub fn reset(&mut self) {
        self.message.clear();
        self.history.clear();
        self.history_open = false;
        self.busy = false;
        self.rx = None;
        self.last_error = None;
    }

    fn spawn<F>(&mut self, rt: &Arc<tokio::runtime::Runtime>, fut: F)
    where
        F: std::future::Future<Output = Outcome> + Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(fut.await);
        });
        self.rx = Some(rx);
        self.busy = true;
        self.last_error = None;
    }

    fn action(&mut self, rt: &Arc<tokio::runtime::Runtime>, root: PathBuf, action: GitAction) {
        let service = GitService::new();
        match action {
            GitAction::Stage(paths) => {
                self.spawn(rt, async move {
                    match service.stage(&root, &paths).await {
                        Ok(()) => Outcome::Ok("Staged".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Unstage(paths) => {
                self.spawn(rt, async move {
                    match service.unstage(&root, &paths).await {
                        Ok(()) => Outcome::Ok("Unstaged".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Discard(path) => {
                self.spawn(rt, async move {
                    let checkout = run(&root, &["checkout", "--", &path]).await;
                    if let Err(e) = checkout {
                        return Outcome::Err(e);
                    }
                    Outcome::Ok("Reverted changes".into())
                });
            }
            GitAction::Commit(message) => {
                self.spawn(rt, async move {
                    match service.commit(&root, &message).await {
                        Ok(out) => Outcome::Ok(out.lines().next().unwrap_or("Committed").to_string()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Push => {
                self.spawn(rt, async move {
                    match service.push(&root).await {
                        Ok(_) => Outcome::Ok("Pushed".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Pull => {
                self.spawn(rt, async move {
                    match service.pull(&root).await {
                        Ok(_) => Outcome::Ok("Pulled".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Fetch => {
                self.spawn(rt, async move {
                    match service.fetch(&root).await {
                        Ok(_) => Outcome::Ok("Fetched".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::Init => {
                self.spawn(rt, async move {
                    match run(&root, &["init"]).await {
                        Ok(_) => Outcome::Ok("Initialized repository".into()),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
            GitAction::History(limit) => {
                self.spawn(rt, async move {
                    match service.log(&root, limit).await {
                        Ok(log) => Outcome::History(log),
                        Err(e) => Outcome::Err(e),
                    }
                });
            }
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) -> Option<GitEvent> {
        let rx = self.rx.take()?;
        match rx.try_recv() {
            Ok(outcome) => {
                self.busy = false;
                match outcome {
                    Outcome::Ok(msg) => {
                        self.message.clear();
                        return Some(GitEvent::Toast { ok: true, message: msg, detail: None });
                    }
                    Outcome::Err(err) => {
                        self.last_error = Some(err.clone());
                        return Some(GitEvent::Toast { ok: false, message: "Git failed".into(), detail: Some(err) });
                    }
                    Outcome::History(log) => {
                        self.history = log;
                        self.history_open = true;
                        return None;
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.rx = Some(rx);
                ctx.request_repaint_after(Duration::from_millis(90));
                return None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.busy = false;
                return None;
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        root: &Path,
        status: &GitStatus,
        rt: &Arc<tokio::runtime::Runtime>,
    ) -> Option<GitEvent> {
        let mut event = None;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, CornerRadius::ZERO, theme.colors.sidebar);

        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 38.0));
        ui.painter().rect_filled(header, CornerRadius::ZERO, theme.colors.sidebar);
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0_f32, theme.colors.hairline));
        ui.painter().text(
            egui::pos2(header.left() + 14.0, header.center().y),
            egui::Align2::LEFT_CENTER,
            "SOURCE CONTROL",
            FontId::new(11.0, egui::FontFamily::Proportional),
            theme.colors.text_tertiary,
        );
        let mut head_ui = ui.new_child(egui::UiBuilder::new().max_rect(header));
        head_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            if components::icon_button(ui, theme, Icon::Refresh, 24.0, false)
                .on_hover_text("Refresh status")
                .clicked()
            {
                event = Some(GitEvent::Refresh);
            }
            if components::icon_button(ui, theme, Icon::History, 24.0, false)
                .on_hover_text("Toggle history")
                .clicked()
            {
                if self.history.is_empty() && !self.busy {
                    self.action(rt, root.to_path_buf(), GitAction::History(30));
                }
                self.history_open = !self.history_open;
            }
        });

        if !status.has_repo {
            let body = full.shrink2(Vec2::new(16.0, 16.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
            components::panel_empty(&mut child, theme, Some(Icon::FolderGit), "Not a git repository", "Initialize one to track changes.");
            child.add_space(14.0);
            child.vertical_centered(|ui| {
                if components::button(ui, theme, components::ButtonSpec::new("Initialize repository").icon(Icon::GitBranch).height(28.0)).clicked() {
                    self.action(rt, root.to_path_buf(), GitAction::Init);
                }
            });
            return event;
        }

        let mut y = header.bottom() + 8.0;

        // Branch strip
        let branch_rect = Rect::from_min_size(egui::pos2(full.left() + 10.0, y), Vec2::new(full.width() - 20.0, 26.0));
        ui.painter().rect_filled(branch_rect, CornerRadius::same(5), theme.colors.panel);
        ui.painter().rect_stroke(branch_rect, CornerRadius::same(5), Stroke::new(1.0_f32, theme.colors.hairline), egui::StrokeKind::Inside);
        Icon::GitBranch.paint(
            ui.painter(),
            Rect::from_center_size(egui::pos2(branch_rect.left() + 14.0, branch_rect.center().y), Vec2::splat(13.0)),
            theme.colors.text_secondary,
            1.0,
        );
        let branch = status.branch.clone().unwrap_or_else(|| "detached".into());
        ui.painter().text(
            egui::pos2(branch_rect.left() + 25.0, branch_rect.center().y),
            egui::Align2::LEFT_CENTER,
            &branch,
            FontId::new(11.0, egui::FontFamily::Proportional),
            theme.colors.text,
        );
        let mut x = branch_rect.right() - 8.0;
        for (label, enabled, action) in [
            ("Push", true, GitAction::Push),
            ("Pull", true, GitAction::Pull),
            ("Fetch", true, GitAction::Fetch),
        ] {
            let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::new(11.0, egui::FontFamily::Proportional), theme.colors.text_tertiary);
            let w = galley.size().x + 12.0;
            let r = Rect::from_min_size(egui::pos2(x - w, branch_rect.center().y - 9.0), Vec2::new(w, 18.0));
            let resp = ui.interact(r, ui.id().with(("git-sync", label)), Sense::click());
            if resp.hovered() && enabled {
                ui.painter().rect_filled(r, CornerRadius::same(4), theme.colors.hover);
            }
            ui.painter().galley(r.center() - galley.size() / 2.0, galley, if enabled { theme.colors.text_secondary } else { theme.colors.text_disabled });
            if resp.clicked() && enabled && !self.busy {
                self.action(rt, root.to_path_buf(), action);
            }
            x -= w + 4.0;
        }
        if status.ahead > 0 || status.behind > 0 {
            ui.painter().text(
                egui::pos2(x - 4.0, branch_rect.center().y),
                egui::Align2::RIGHT_CENTER,
                format!("↑{} ↓{}", status.ahead, status.behind),
                FontId::new(12.0, egui::FontFamily::Proportional),
                theme.colors.text_disabled,
            );
        }
        y = branch_rect.bottom() + 8.0;

        // Commit box
        let commit_rect = Rect::from_min_size(egui::pos2(branch_rect.left(), y), Vec2::new(branch_rect.width(), 26.0));
        ui.painter().rect_filled(commit_rect, CornerRadius::same(5), theme.colors.input);
        ui.painter().rect_stroke(commit_rect, CornerRadius::same(5), Stroke::new(1.0_f32, theme.colors.border), egui::StrokeKind::Inside);
        let mut commit_ui = ui.new_child(egui::UiBuilder::new().max_rect(commit_rect.shrink2(Vec2::new(7.0, 3.0))));
        let resp = commit_ui.add(
            egui::TextEdit::singleline(&mut self.message)
                .id(egui::Id::new("palm-git-message"))
                .frame(false)
                .hint_text(egui::RichText::new("Commit message").size(12.0).color(theme.colors.text_tertiary))
                .font(FontId::new(12.0, egui::FontFamily::Proportional))
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::ZERO),
        );
        let staged_count = status.staged().count();
        let has_staged = staged_count > 0;
        let submitted = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if submitted && has_staged && !self.message.trim().is_empty() && !self.busy {
            self.action(rt, root.to_path_buf(), GitAction::Commit(self.message.trim().to_string()));
        }
        y = commit_rect.bottom() + 6.0;

        // Actions row
        let mut action_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
            egui::pos2(branch_rect.left(), y),
            Vec2::new(branch_rect.width(), 26.0),
        )));
        action_ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let can_commit = has_staged && !self.message.trim().is_empty() && !self.busy;
            let commit = components::button(
                ui,
                theme,
                components::ButtonSpec::new(if self.busy { "Working…" } else { "Commit" })
                    .icon(Icon::Check)
                    .height(24.0)
                    .kind(if can_commit { components::ButtonKind::Primary } else { components::ButtonKind::Ghost }),
            );
            if commit.clicked() && can_commit {
                self.action(rt, root.to_path_buf(), GitAction::Commit(self.message.trim().to_string()));
            }
            let all: Vec<String> = status.changes.iter().map(|c| c.path.clone()).collect();
            if components::button(ui, theme, components::ButtonSpec::new("Stage all").height(24.0).kind(components::ButtonKind::Ghost))
                .clicked()
                && !all.is_empty()
            {
                self.action(rt, root.to_path_buf(), GitAction::Stage(all));
            }
            if has_staged
                && components::button(ui, theme, components::ButtonSpec::new("Unstage").height(24.0).kind(components::ButtonKind::Ghost)).clicked()
            {
                let paths: Vec<String> = status.staged().map(|c| c.path.clone()).collect();
                self.action(rt, root.to_path_buf(), GitAction::Unstage(paths));
            }
            if self.busy {
                components::draw_spinner(ui, theme, 12.0);
            }
        });
        y += 32.0;

        if let Some(err) = &self.last_error {
            let err_rect = Rect::from_min_size(egui::pos2(branch_rect.left(), y), Vec2::new(branch_rect.width(), 30.0));
            ui.painter().rect_filled(err_rect, CornerRadius::same(5), theme.alpha(theme.colors.danger, 22));
            ui.painter().text(
                egui::pos2(err_rect.left() + 8.0, err_rect.center().y),
                egui::Align2::LEFT_CENTER,
                truncate(err, 46),
                FontId::new(11.0, egui::FontFamily::Proportional),
                theme.colors.danger,
            );
            y += 36.0;
        }

        // Change list
        let list_rect = Rect::from_min_max(egui::pos2(full.left(), y), full.max);
        let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_rect));
        list_ui.set_clip_rect(list_rect);
        egui::ScrollArea::vertical()
            .id_salt("palm-git-changes")
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                if status.changes.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("Working tree clean").size(12.0).color(theme.colors.text_tertiary));
                    });
                }

                let staged = status.staged().cloned().collect::<Vec<_>>();
                let unstaged = status.unstaged().cloned().collect::<Vec<_>>();
                if !staged.is_empty() {
                    section(ui, theme, "STAGED", staged.len(), &mut self.staged_open);
                    if self.staged_open {
                        for change in &staged {
                            if let Some(ev) = change_row(ui, theme, change, true, root, rt, self) {
                                event = Some(ev);
                            }
                        }
                    }
                }
                if !unstaged.is_empty() {
                    section(ui, theme, "CHANGES", unstaged.len(), &mut self.changes_open);
                    if self.changes_open {
                        for change in &unstaged {
                            if let Some(ev) = change_row(ui, theme, change, false, root, rt, self) {
                                event = Some(ev);
                            }
                        }
                    }
                }

                if self.history_open {
                    ui.add_space(6.0);
                    let count = self.history.len();
                    section(ui, theme, "HISTORY", count, &mut self.history_open);
                    let show = self.history_open;
                    ui.add_space(2.0);
                    for commit in self.history.iter().filter(|_| show) {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::same(4), theme.colors.hover);
                        }
                        ui.painter().text(
                            egui::pos2(rect.left() + 14.0, rect.center().y - 7.0),
                            egui::Align2::LEFT_CENTER,
                            truncate(&commit.subject, 34),
                            FontId::new(12.0, egui::FontFamily::Proportional),
                            theme.colors.text_secondary,
                        );
                        ui.painter().text(
                            egui::pos2(rect.left() + 14.0, rect.center().y + 8.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{} · {} · {}", commit.short_hash, commit.author, commit.date),
                            FontId::new(11.5, egui::FontFamily::Proportional),
                            theme.colors.text_disabled,
                        );
                    }
                }
                ui.add_space(16.0);
            });

        event
    }
}

fn section(ui: &mut egui::Ui, theme: &Theme, label: &str, count: usize, open: &mut bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    let icon = if *open { Icon::ChevronDown } else { Icon::ChevronRight };
    icon.paint(
        ui.painter(),
        Rect::from_min_size(rect.min + Vec2::new(10.0, 9.0), Vec2::splat(9.0)),
        theme.colors.text_tertiary,
        1.0,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{label}  {count}"),
        FontId::new(12.0, egui::FontFamily::Proportional),
        theme.colors.text_tertiary,
    );
    if resp.clicked() {
        *open = !*open;
    }
}

fn change_row(
    ui: &mut egui::Ui,
    theme: &Theme,
    change: &GitChange,
    staged: bool,
    root: &Path,
    rt: &Arc<tokio::runtime::Runtime>,
    state: &mut GitState,
) -> Option<GitEvent> {
    let mut event = None;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 0.0)), CornerRadius::same(4), theme.colors.hover);
    }
    let color = match change.kind {
        ChangeKind::Added | ChangeKind::Untracked => theme.colors.success,
        ChangeKind::Deleted => theme.colors.danger,
        ChangeKind::Conflicted => theme.colors.danger,
        ChangeKind::Renamed => theme.colors.accent,
        _ => theme.colors.warning,
    };
    ui.painter().text(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        change.kind.letter(),
        FontId::new(11.0, egui::FontFamily::Name("palm-mono".into())),
        color,
    );
    let name = change.file_name();
    let dir = change.directory();
    ui.painter().text(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        truncate(name, 26),
        FontId::new(12.0, egui::FontFamily::Proportional),
        theme.colors.text_secondary,
    );
    let name_w = ui.painter().layout_no_wrap(truncate(name, 26), FontId::new(12.0, egui::FontFamily::Proportional), theme.colors.text_secondary).size().x;
    if !dir.is_empty() {
        ui.painter().text(
            egui::pos2(rect.left() + 38.0 + name_w, rect.center().y),
            egui::Align2::LEFT_CENTER,
            truncate(dir, 18),
            FontId::new(11.5, egui::FontFamily::Proportional),
            theme.colors.text_disabled,
        );
    }
    // Hover action: stage / unstage.
    let action_rect = Rect::from_center_size(egui::pos2(rect.right() - 16.0, rect.center().y), Vec2::splat(18.0));
    if resp.hovered() {
        let icon = if staged { Icon::Minus } else { Icon::Plus };
        ui.painter().rect_filled(action_rect, CornerRadius::same(4), theme.colors.active);
        icon.paint(ui.painter(), action_rect.shrink(5.0), theme.colors.text, 1.0);
        let ar = ui.interact(action_rect, ui.id().with(("git-stage", &change.path, staged)), Sense::click());
        if ar.clicked() {
            let action = if staged {
                GitAction::Unstage(vec![change.path.clone()])
            } else {
                GitAction::Stage(vec![change.path.clone()])
            };
            state.action(rt, root.to_path_buf(), action);
        }
    }
    // Hover action: discard (tracked, unstaged files only). The first click
    // arms it, the second reverts the file.
    let armed_id = egui::Id::new(("git-discard-armed", &change.path));
    let armed = ui.data(|d| d.get_temp::<bool>(armed_id)).unwrap_or(false);
    if !staged && !matches!(change.kind, ChangeKind::Untracked | ChangeKind::Added) && (resp.hovered() || armed) {
        let discard_rect = action_rect.translate(Vec2::new(-22.0, 0.0));
        let dr = ui.interact(discard_rect, ui.id().with(("git-discard", &change.path)), Sense::click());
        let fill = if armed { theme.alpha(theme.colors.danger, 60) } else { theme.colors.active };
        ui.painter().rect_filled(discard_rect, CornerRadius::same(4), fill);
        let ink = if armed { theme.colors.danger } else { theme.colors.text };
        Icon::RotateCcw.paint(ui.painter(), discard_rect.shrink(4.0), ink, 1.0);
        let dr = dr.on_hover_text(if armed { "Click again to discard changes" } else { "Discard changes" });
        if dr.clicked() {
            if armed {
                ui.data_mut(|d| d.remove::<bool>(armed_id));
                state.action(rt, root.to_path_buf(), GitAction::Discard(change.path.clone()));
            } else {
                ui.data_mut(|d| d.insert_temp(armed_id, true));
            }
        } else if armed && !resp.hovered() && !dr.hovered() {
            ui.data_mut(|d| d.remove::<bool>(armed_id));
        }
    }
    if resp.clicked() {
        event = Some(GitEvent::ShowDiff { path: change.path.clone(), staged });
    }
    let _ = DiffMode::Working;
    event
}

enum GitAction {
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(String),
    Commit(String),
    Push,
    Pull,
    Fetch,
    Init,
    History(usize),
}

async fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    crate::core::git::run_git(root, args).await
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[allow(dead_code)]
fn _unused(_: Instant) {}
