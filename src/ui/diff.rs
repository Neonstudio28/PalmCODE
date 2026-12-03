//! A real unified-diff review surface for git changes and agent patches.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use eframe::egui;
use egui::{CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

use crate::core::diff::{parse_diff, DiffLineKind, FileDiff};
use crate::theme::Theme;
use crate::ui::components;
use crate::ui::icon::Icon;

pub enum DiffAction {
    Close,
    OpenFile { path: String, line: Option<usize> },
}

pub struct DiffView {
    pub path: String,
    pub staged: bool,
    pub file: Option<FileDiff>,
    pub raw: String,
    pub error: Option<String>,
    pub loading: bool,
    rx: Option<Receiver<Result<String, String>>>,
}

impl DiffView {
    pub fn load(
        rt: &Arc<tokio::runtime::Runtime>,
        root: PathBuf,
        path: String,
        staged: bool,
        untracked: bool,
    ) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let file_for_task = path.clone();
        let task_root = root.clone();
        rt.spawn(async move {
            let result = if untracked {
                match std::fs::read_to_string(task_root.join(&file_for_task)) {
                    Ok(text) => {
                        let diff = crate::core::diff::make_unified_diff("", &text, &file_for_task);
                        if diff.trim().is_empty() {
                            Ok(String::new())
                        } else {
                            Ok(diff)
                        }
                    }
                    Err(err) => Err(format!("Could not read {file_for_task}: {err}")),
                }
            } else {
                let mut args = vec!["diff", "--no-color", "--unified=3"];
                if staged {
                    args.push("--cached");
                }
                args.push("--");
                args.push(&file_for_task);
                crate::core::git::run_git(&task_root, &args).await
            };
            let _ = tx.send(result);
        });
        let _ = root;
        Self {
            path,
            staged,
            file: None,
            raw: String::new(),
            error: None,
            loading: true,
            rx: Some(rx),
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) -> Option<(String, Option<usize>)> {
        let _ = ctx;
        let rx = self.rx.take()?;
        match rx.try_recv() {
            Ok(Ok(text)) => {
                self.loading = false;
                self.raw = text.clone();
                if text.trim().is_empty() {
                    self.file = None;
                    self.error = Some("This file has no textual changes.".into());
                } else {
                    let parsed = parse_diff(&text);
                    self.file = parsed
                        .into_iter()
                        .find(|f| f.path == self.path || f.path.ends_with(&self.path))
                        .or_else(|| None);
                    if self.file.is_none() {
                        self.error = Some("The diff could not be parsed.".into());
                    }
                }
                ctx.request_repaint();
                None
            }
            Ok(Err(err)) => {
                self.loading = false;
                self.error = Some(err);
                ctx.request_repaint();
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.rx = Some(rx);
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
                None
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.loading = false;
                self.error = Some("The diff task stopped unexpectedly.".into());
                None
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme, root: &Path) -> Option<DiffAction> {
        let mut action = None;
        let full = ui.max_rect();
        ui.painter().rect_filled(full, CornerRadius::ZERO, theme.colors.editor_bg);

        // Header
        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 42.0));
        ui.painter().rect_filled(header, CornerRadius::ZERO, theme.colors.tab_inactive);
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0_f32, theme.colors.hairline));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(header.shrink2(Vec2::new(8.0, 0.0))));
        child.horizontal_centered(|ui| {
            if components::icon_button(ui, theme, Icon::ArrowLeft, 26.0, false)
                .on_hover_text("Close diff")
                .clicked()
            {
                action = Some(DiffAction::Close);
            }
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
            Icon::GitCommit.paint(ui.painter(), r, theme.colors.text_secondary, 1.5);
            ui.add_space(6.0);
            ui.label(egui::RichText::new(&self.path).size(12.0).color(theme.colors.text));
            if self.staged {
                ui.add_space(6.0);
                ui.label(egui::RichText::new("staged").size(9.0).color(theme.colors.success));
            }
            if let Some(file) = &self.file {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(format!("+{}", file.added)).size(10.0).color(theme.colors.success));
                ui.label(egui::RichText::new(format!("−{}", file.removed)).size(10.0).color(theme.colors.danger));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if components::icon_button(ui, theme, Icon::Close, 24.0, false)
                    .on_hover_text("Close")
                    .clicked()
                {
                    action = Some(DiffAction::Close);
                }
                if !self.raw.is_empty()
                    && components::icon_button(ui, theme, Icon::Copy, 24.0, false)
                        .on_hover_text("Copy diff")
                        .clicked()
                {
                    ui.ctx().copy_text(self.raw.clone());
                }
                if components::button(ui, theme, components::ButtonSpec::new("Open file").height(24.0)).clicked() {
                    action = Some(DiffAction::OpenFile { path: self.path.clone(), line: None });
                }
            });
        });

        if self.loading {
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                egui::pos2(full.left(), header.bottom()),
                full.max,
            )));
            body.add_space(30.0);
            body.horizontal(|ui| {
                ui.add_space(20.0);
                components::draw_spinner(ui, theme, 12.0);
                ui.add_space(20.0);
                ui.label(egui::RichText::new("Loading diff…").size(11.0).color(theme.colors.text_tertiary));
            });
            return action;
        }

        if let Some(err) = &self.error {
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(
                egui::pos2(full.left(), header.bottom()),
                full.max,
            )));
            body.add_space(26.0);
            body.horizontal(|ui| {
                ui.add_space(18.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                Icon::Info.paint(ui.painter(), r, theme.colors.text_tertiary, 1.5);
                ui.add_space(6.0);
                ui.label(egui::RichText::new(err).size(11.0).color(theme.colors.text_secondary));
            });
            if !self.raw.is_empty() {
                body.add_space(12.0);
                show_raw(&mut body, theme, &self.raw);
            }
            return action;
        }

        let Some(file) = &self.file else { return action };
        let gutter = 96.0;
        let mut max_chars = 40usize;
        for hunk in &file.hunks {
            for line in &hunk.lines {
                max_chars = max_chars.max(line.text.chars().count());
            }
        }
        let content_w = gutter + (max_chars as f32 * 6.2) + 24.0;

        let body_rect = Rect::from_min_max(egui::pos2(full.left(), header.bottom()), full.max);
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(body_rect));
        body.set_clip_rect(body_rect);
        egui::ScrollArea::both()
            .id_salt("palm-diff-scroll")
            .auto_shrink([false, false])
            .show(&mut body, |ui| {
                ui.set_min_width(content_w.max(ui.available_width()));
                let row_h = 18.0;
                for hunk in &file.hunks {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.alpha(theme.colors.accent, 16));
                    ui.painter().text(
                        egui::pos2(rect.left() + 10.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &hunk.header,
                        FontId::new(11.5, egui::FontFamily::Name("palm-mono".into())),
                        theme.colors.accent,
                    );
                    for line in &hunk.lines {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                        let (bg, sign) = match line.kind {
                            DiffLineKind::Added => (theme.alpha(theme.colors.success, 20), "+"),
                            DiffLineKind::Removed => (theme.alpha(theme.colors.danger, 20), "−"),
                            DiffLineKind::Context => (egui::Color32::TRANSPARENT, " "),
                        };
                        if bg != egui::Color32::TRANSPARENT {
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::ZERO, theme.colors.hover);
                        }
                        let old = line.old_line.map(|n| n.to_string()).unwrap_or_default();
                        let new = line.new_line.map(|n| n.to_string()).unwrap_or_default();
                        ui.painter().text(
                            egui::pos2(rect.left() + 10.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            old,
                            FontId::new(10.5, egui::FontFamily::Name("palm-mono".into())),
                            theme.colors.text_disabled,
                        );
                        ui.painter().text(
                            egui::pos2(rect.left() + 48.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            new,
                            FontId::new(10.5, egui::FontFamily::Name("palm-mono".into())),
                            theme.colors.text_disabled,
                        );
                        let color = match line.kind {
                            DiffLineKind::Added => theme.colors.success,
                            DiffLineKind::Removed => theme.colors.danger,
                            DiffLineKind::Context => theme.colors.text_secondary,
                        };
                        ui.painter().text(
                            egui::pos2(rect.left() + 62.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            sign,
                            FontId::new(11.5, egui::FontFamily::Name("palm-mono".into())),
                            color,
                        );
                        ui.painter().with_clip_rect(rect).text(
                            egui::pos2(rect.left() + gutter, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &line.text,
                            FontId::new(12.0, egui::FontFamily::Name("palm-mono".into())),
                            color,
                        );
                        let _ = root;
                    }
                }
                ui.add_space(20.0);
            });

        action
    }
}

fn show_raw(ui: &mut egui::Ui, theme: &Theme, raw: &str) {
    egui::Frame::new()
        .fill(theme.colors.editor_bg)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            egui::ScrollArea::both().max_height(400.0).show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(raw)
                            .font(FontId::new(10.5, egui::FontFamily::Name("palm-mono".into())))
                            .color(theme.colors.text_tertiary),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selectable(true),
                );
            });
        });
}
