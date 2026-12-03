//! The file explorer: a fast, lazy tree over the real filesystem.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

use crate::theme::Theme;
use crate::ui::components;
use crate::ui::icon::Icon;

const SKIP: &[&str] = &[
    ".git", "node_modules", "target", "dist", "build", ".next", ".nuxt", "vendor", "Pods",
    "DerivedData", ".build", "bin", "obj", ".idea", ".vscode", "__pycache__", ".venv", "venv",
];

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

pub enum ExplorerEvent {
    Open(PathBuf),
    Reveal(PathBuf),
    CopyPath(PathBuf),
    CreateFile(PathBuf),
    Refresh,
}

pub struct ExplorerState {
    expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, Vec<Entry>>,
    pub filter: String,
    show_hidden: bool,
    pub scroll_to_active: bool,
}

impl Default for ExplorerState {
    fn default() -> Self {
        Self {
            expanded: HashSet::new(),
            cache: HashMap::new(),
            filter: String::new(),
            show_hidden: false,
            scroll_to_active: false,
        }
    }
}

impl ExplorerState {
    pub fn reset(&mut self) {
        self.expanded.clear();
        self.cache.clear();
        self.filter.clear();
    }

    pub fn refresh(&mut self) {
        self.cache.clear();
    }

    pub fn reveal(&mut self, path: &Path, root: &Path) {
        let mut current = path.parent();
        while let Some(dir) = current {
            self.expanded.insert(dir.to_path_buf());
            if dir == root {
                break;
            }
            current = dir.parent();
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        root: &Path,
        active: Option<&Path>,
    ) -> Option<ExplorerEvent> {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, CornerRadius::ZERO, theme.colors.panel);
        ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0_f32, theme.colors.hairline));

        let mut event: Option<ExplorerEvent> = None;

        // Header
        let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 38.0));
        ui.painter().rect_filled(header, CornerRadius::ZERO, theme.colors.panel);
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0_f32, theme.colors.hairline));
        let mut head = ui.new_child(egui::UiBuilder::new().max_rect(header));
        head.horizontal_centered(|ui| {
            ui.add_space(12.0);
            ui.label(egui::RichText::new("EXPLORER").size(11.0).color(theme.colors.text_tertiary).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                if components::icon_button(ui, theme, Icon::Refresh, 24.0, false)
                    .on_hover_text("Refresh")
                    .clicked()
                {
                    self.refresh();
                    event = Some(ExplorerEvent::Refresh);
                }
                if components::icon_button(ui, theme, Icon::FilePlus, 24.0, false)
                    .on_hover_text("New file…")
                    .clicked()
                {
                    let mut dialog = rfd::FileDialog::new().set_title("New file").set_directory(root);
                    if let Some(name) = root.file_name().and_then(|n| n.to_str()) {
                        dialog = dialog.set_file_name(format!("{name}-untitled.txt"));
                    }
                    if let Some(path) = dialog.save_file() {
                        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                            Ok(_) => {
                                event = Some(ExplorerEvent::CreateFile(path));
                                self.refresh();
                            }
                            Err(err) => {
                                eprintln!("palm: could not create file: {err}");
                            }
                        }
                    }
                }
                if components::icon_button(ui, theme, Icon::FolderPlus, 24.0, false)
                    .on_hover_text("Show hidden files")
                    .clicked()
                {
                    self.show_hidden = !self.show_hidden;
                    self.refresh();
                }
            });
        });

        // Filter
        let filter_rect = Rect::from_min_size(
            egui::pos2(full.left() + 10.0, header.bottom() + 8.0),
            Vec2::new(full.width() - 20.0, 28.0),
        );
        ui.painter().rect_filled(filter_rect, CornerRadius::same(theme.radius_small), theme.colors.input);
        ui.painter().rect_stroke(filter_rect, CornerRadius::same(theme.radius_small), Stroke::new(1.0_f32, theme.colors.border), egui::StrokeKind::Inside);
        let mut filter_ui = ui.new_child(egui::UiBuilder::new().max_rect(filter_rect.shrink2(Vec2::new(8.0, 4.0))));
        filter_ui.horizontal_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
            Icon::Search.paint(ui.painter(), r, theme.colors.text_tertiary, 1.6);
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .frame(false)
                    .hint_text(egui::RichText::new("Filter files").font(crate::theme::body(12.5)).color(theme.colors.text_tertiary))
                    .font(crate::theme::body(12.5))
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::ZERO),
            );
        });

        // Tree
        let tree_rect = Rect::from_min_max(
            egui::pos2(full.left(), filter_rect.bottom() + 8.0),
            egui::pos2(full.right(), full.bottom()),
        );
        let mut tree_ui = ui.new_child(egui::UiBuilder::new().max_rect(tree_rect));
        tree_ui.set_clip_rect(tree_rect);
        egui::ScrollArea::vertical()
            .id_salt("palm-explorer-scroll")
            .auto_shrink([false, false])
            .show(&mut tree_ui, |ui| {
                ui.add_space(2.0);
                if self.filter.trim().is_empty() {
                    let children = self.children(root);
                    let rows = children.len();
                    for (i, entry) in children.iter().enumerate() {
                        self.row(ui, theme, entry, 0, active, &mut event, i, rows, false);
                    }
                } else {
                    let query = self.filter.to_lowercase();
                    let mut count = 0;
                    for path in walk_files(root, 1500) {
                        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().to_string();
                        if !rel.to_lowercase().contains(&query) {
                            continue;
                        }
                        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::same(4), theme.colors.hover);
                        }
                        Icon::File.paint(ui.painter(), Rect::from_min_size(rect.min + Vec2::new(10.0, 5.0), Vec2::splat(13.0)), theme.colors.text_tertiary, 1.0);
                        ui.painter().text(
                            egui::pos2(rect.left() + 30.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            name,
                            FontId::new(11.5, egui::FontFamily::Proportional),
                            theme.colors.text,
                        );
                        let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                        ui.painter().text(
                            egui::pos2(rect.right() - 8.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            dir,
                            FontId::new(11.0, egui::FontFamily::Proportional),
                            theme.colors.text_disabled,
                        );
                        if resp.clicked() {
                            event = Some(ExplorerEvent::Open(path));
                        }
                        count += 1;
                        if count >= 400 {
                            break;
                        }
                    }
                    if count == 0 {
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("No matching files").size(11.0).color(theme.colors.text_tertiary));
                        });
                    }
                }
                ui.add_space(14.0);
            });

        event
    }

    fn row(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        entry: &Entry,
        depth: usize,
        active: Option<&Path>,
        event: &mut Option<ExplorerEvent>,
        index: usize,
        total: usize,
        _nested: bool,
    ) {
        let is_expanded = self.expanded.contains(&entry.path);
        let is_active = !entry.is_dir && active == Some(entry.path.as_path());
        let indent = 10.0 + depth as f32 * 13.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
        if is_active {
            ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 0.0)), CornerRadius::same(4), theme.colors.active);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 0.0)), CornerRadius::same(4), theme.colors.hover);
        }
        let icon_color = if entry.is_dir {
            theme.colors.text_secondary
        } else {
            file_color(&entry.name, theme)
        };
        if entry.is_dir {
            Icon::ChevronRight
                .paint(
                    ui.painter(),
                    Rect::from_min_size(egui::pos2(rect.left() + indent, rect.center().y - 5.0), Vec2::splat(10.0)),
                    theme.colors.text_tertiary,
                    1.0,
                );
            let icon = if is_expanded { Icon::FolderOpen } else { Icon::Folder };
            icon.paint(
                ui.painter(),
                Rect::from_min_size(egui::pos2(rect.left() + indent + 14.0, rect.center().y - 7.0), Vec2::splat(14.0)),
                icon_color,
                1.0,
            );
        } else {
            Icon::File.paint(
                ui.painter(),
                Rect::from_min_size(egui::pos2(rect.left() + indent + 14.0, rect.center().y - 7.0), Vec2::splat(14.0)),
                icon_color,
                1.0,
            );
        }
        let text_x = rect.left() + indent + 34.0;
        let max_w = rect.right() - text_x - 12.0;
        let mut job = egui::text::LayoutJob::simple(
            entry.name.clone(),
            FontId::new(11.5, egui::FontFamily::Proportional),
            if is_active { theme.colors.text } else { theme.colors.text_secondary },
            max_w,
        );
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            egui::pos2(text_x, rect.center().y - galley.size().y / 2.0),
            galley,
            theme.colors.text_secondary,
        );

        if resp.clicked() {
            if entry.is_dir {
                if is_expanded {
                    self.expanded.remove(&entry.path);
                } else {
                    self.expanded.insert(entry.path.clone());
                }
            } else {
                *event = Some(ExplorerEvent::Open(entry.path.clone()));
            }
        }

        let path = entry.path.clone();
        let is_dir = entry.is_dir;
        resp.context_menu(|ui| {
            if ui.button("Reveal in Finder").clicked() {
                *event = Some(ExplorerEvent::Reveal(path.clone()));
                ui.close_menu();
            }
            if ui.button("Copy path").clicked() {
                *event = Some(ExplorerEvent::CopyPath(path.clone()));
                ui.close_menu();
            }
            if !is_dir {
                if ui.button("Open").clicked() {
                    *event = Some(ExplorerEvent::Open(path.clone()));
                    ui.close_menu();
                }
            }
        });

        if entry.is_dir && is_expanded {
            let children = self.children(&entry.path);
            let len = children.len();
            for (i, child) in children.iter().enumerate() {
                self.row(ui, theme, child, depth + 1, active, event, index + i, total + len, true);
            }
        }
    }

    fn children(&mut self, dir: &Path) -> Vec<Entry> {
        if let Some(hit) = self.cache.get(dir) {
            return hit.clone();
        }
        let mut entries = Vec::new();
        if let Ok(read) = std::fs::read_dir(dir) {
            for item in read.flatten().take(1000) {
                let name = item.file_name().to_string_lossy().to_string();
                if !self.show_hidden && name.starts_with('.') {
                    continue;
                }
                if SKIP.contains(&name.as_str()) {
                    continue;
                }
                let path = item.path();
                let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if item.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                    continue;
                }
                entries.push(Entry { path, name, is_dir });
            }
        }
        entries.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.cache.insert(dir.to_path_buf(), entries.clone());
        entries
    }
}

fn file_color(name: &str, theme: &Theme) -> Color32 {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("");
    match ext {
        "rs" => Color32::from_rgb(222, 165, 132),
        "py" => Color32::from_rgb(150, 190, 230),
        "js" | "mjs" | "cjs" => Color32::from_rgb(230, 210, 140),
        "ts" | "tsx" => Color32::from_rgb(130, 180, 240),
        "swift" => Color32::from_rgb(240, 150, 110),
        "go" => Color32::from_rgb(130, 200, 220),
        "json" | "toml" | "yaml" | "yml" => Color32::from_rgb(190, 170, 210),
        "md" | "markdown" => theme.colors.text_tertiary,
        "html" | "css" | "scss" => Color32::from_rgb(220, 160, 190),
        "sh" | "zsh" | "bash" => Color32::from_rgb(150, 205, 160),
        _ => theme.colors.text_tertiary,
    }
}

fn walk_files(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for item in read.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            let Ok(ft) = item.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(item.path());
            } else if ft.is_file() {
                out.push(item.path());
                if out.len() >= limit {
                    out.sort();
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}
