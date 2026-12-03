//! The agent panel: a real streaming assistant wired to the workspace.
//!
//! This is not a mock. Every message is sent to the selected provider, every
//! tool runs against the real filesystem, and every mutating action passes
//! through an explicit approval card.

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, CornerRadius, FontId, Rect, Sense, Stroke, Vec2};

use crate::ai::context::{clamp_text, mention_attachments, system_prompt, WorkspaceContext};
use crate::ai::permissions::{AgentMode, PermissionLevel};
use crate::ai::runtime::{self, AgentEvent, AgentOptions, AgentRun, ApprovalRequest};
use crate::ai::types::{ChatMessage, TokenUsage};
use crate::app::{PalmApp, ToolStatus};
use crate::settings::AgentProfile;
use crate::theme::Theme;
use crate::ui::icon::Icon;

pub struct PanelTool {
    pub name: String,
    pub summary: String,
    pub status: ToolStatus,
    pub output: String,
    pub expanded: bool,
}

pub struct PanelMessage {
    pub user: bool,
    pub text: String,
    pub reasoning: String,
    pub tools: Vec<PanelTool>,
    pub error: Option<String>,
    pub created: Instant,
    /// When the agent finished this reply (for "Worked for Ns").
    pub finished: Option<Instant>,
}

pub struct AiPanelState {
    pub input: String,
    pub messages: Vec<PanelMessage>,
    pub running: bool,
    pub run: Option<AgentRun>,
    pub approval: Option<ApprovalRequest>,
    pub usage: TokenUsage,
    pub error: Option<(String, Option<String>)>,
    pub scroll_to_bottom: bool,
    pub show_reasoning: bool,
    pub focus_input: bool,
    pub last_prompt: Option<String>,
    /// The command-line agent session this thread continues: (provider id, session id).
    pub cli_session: Option<(String, String)>,
}

impl Default for AiPanelState {
    fn default() -> Self {
        Self {
            input: String::new(),
            messages: Vec::new(),
            running: false,
            run: None,
            approval: None,
            usage: TokenUsage::default(),
            error: None,
            scroll_to_bottom: false,
            show_reasoning: false,
            focus_input: false,
            last_prompt: None,
            cli_session: None,
        }
    }
}

impl AiPanelState {
    pub fn new_thread(&mut self) {
        if let Some(run) = &self.run {
            run.cancel();
        }
        self.messages.clear();
        self.cli_session = None;
        self.input.clear();
        self.running = false;
        self.run = None;
        self.approval = None;
        self.error = None;
        self.usage = TokenUsage::default();
        self.focus_input = true;
    }

    fn assistant_mut(&mut self) -> Option<&mut PanelMessage> {
        self.messages.last_mut().filter(|m| !m.user)
    }

    pub fn stop(&mut self) {
        if let Some(run) = &self.run {
            if let Some(approval) = &self.approval {
                run.deny(approval.id);
            }
            run.cancel();
        }
        self.approval = None;
    }
}

impl PalmApp {
    /// Poll the agent stream. Called every frame, even when the panel is hidden.
    pub fn poll_agent(&mut self) {
        let Some(run) = &self.studio.ai.run else { return };
        let mut events = Vec::new();
        while let Ok(event) = run.rx.try_recv() {
            events.push(event);
            if events.len() > 512 {
                break;
            }
        }
        if events.is_empty() {
            if let Some(run) = &self.studio.ai.run {
                if !run.is_cancelled() {
                    self.ctx.request_repaint_after(Duration::from_millis(40));
                }
            }
            return;
        }
        for event in events {
            self.apply_agent_event(event);
        }
        self.ctx.request_repaint();
    }

    fn apply_agent_event(&mut self, event: AgentEvent) {
        match event {
            AgentEvent::Text(delta) => {
                let ai = &mut self.studio.ai;
                if ai.messages.last().map(|m| m.user).unwrap_or(true) {
                    ai.messages.push(PanelMessage {
                        user: false,
                        text: String::new(),
                        reasoning: String::new(),
                        tools: Vec::new(),
                        error: None,
                        created: Instant::now(),
                        finished: None,
                    });
                }
                if let Some(message) = ai.assistant_mut() {
                    message.text.push_str(&delta);
                }
                ai.scroll_to_bottom = true;
            }
            AgentEvent::Reasoning(delta) => {
                let ai = &mut self.studio.ai;
                if let Some(message) = ai.assistant_mut() {
                    message.reasoning.push_str(&delta);
                }
            }
            AgentEvent::ToolStarted { name, summary } => {
                let ai = &mut self.studio.ai;
                if ai.messages.last().map(|m| m.user).unwrap_or(true) {
                    ai.messages.push(PanelMessage {
                        user: false,
                        text: String::new(),
                        reasoning: String::new(),
                        tools: Vec::new(),
                        error: None,
                        created: Instant::now(),
                        finished: None,
                    });
                }
                let clears = ai
                    .approval
                    .as_ref()
                    .map(|approval| approval.summary == summary)
                    .unwrap_or(false);
                if let Some(message) = ai.assistant_mut() {
                    if let Some(tool) = message.tools.iter_mut().find(|t| {
                        t.summary == summary && matches!(t.status, ToolStatus::WaitingApproval | ToolStatus::Running)
                    }) {
                        tool.status = ToolStatus::Running;
                    } else {
                        message.tools.push(PanelTool {
                            name,
                            summary,
                            status: ToolStatus::Running,
                            output: String::new(),
                            expanded: false,
                        });
                    }
                }
                if clears {
                    ai.approval = None;
                }
                ai.scroll_to_bottom = true;
            }
            AgentEvent::ToolFinished { name, ok, output } => {
                // Edits and commands change the working tree: refresh what
                // the changes card, branch chip and side panel show.
                if matches!(crate::ui::thread::tool_kind(&name), crate::ui::thread::ToolKind::Edit | crate::ui::thread::ToolKind::Command) {
                    self.refresh_git_status();
                }
                let ai = &mut self.studio.ai;
                if let Some(message) = ai.assistant_mut() {
                    if let Some(tool) = message.tools.iter_mut().rev().find(|t| t.name == name && !matches!(t.status, ToolStatus::Success | ToolStatus::Failed)) {
                        tool.status = if ok { ToolStatus::Success } else { ToolStatus::Failed };
                        tool.output = output;
                    }
                }
                ai.scroll_to_bottom = true;
            }
            AgentEvent::Approval(request) => {
                let ai = &mut self.studio.ai;
                if ai.messages.last().map(|m| m.user).unwrap_or(true) {
                    ai.messages.push(PanelMessage {
                        user: false,
                        text: String::new(),
                        reasoning: String::new(),
                        tools: Vec::new(),
                        error: None,
                        created: Instant::now(),
                        finished: None,
                    });
                }
                if let Some(message) = ai.assistant_mut() {
                    message.tools.push(PanelTool {
                        name: request.tool.clone(),
                        summary: request.summary.clone(),
                        status: ToolStatus::WaitingApproval,
                        output: String::new(),
                        expanded: false,
                    });
                }
                ai.approval = Some(request);
                ai.scroll_to_bottom = true;
            }
            AgentEvent::Session(id) => {
                let provider = self.store.settings.ai.default_provider.clone();
                self.studio.ai.cli_session = Some((provider, id));
            }
            AgentEvent::Usage(usage) => {
                self.studio.ai.usage = usage;
            }
            AgentEvent::Notice(note) => {
                let ai = &mut self.studio.ai;
                if let Some(message) = ai.assistant_mut() {
                    if !message.text.is_empty() {
                        message.text.push_str("\n\n");
                    }
                    message.text.push_str(&note);
                }
                ai.scroll_to_bottom = true;
            }
            AgentEvent::Finished => {
                self.refresh_git_status();
                let ai = &mut self.studio.ai;
                if let Some(m) = ai.messages.last_mut() {
                    m.finished.get_or_insert_with(Instant::now);
                }
                ai.running = false;
                ai.run = None;
                ai.approval = None;
                ai.scroll_to_bottom = true;
            }
            AgentEvent::Failed { title, detail, hint } => {
                self.refresh_git_status();
                let ai = &mut self.studio.ai;
                if let Some(m) = ai.messages.last_mut() {
                    m.finished.get_or_insert_with(Instant::now);
                }
                ai.running = false;
                ai.run = None;
                ai.approval = None;
                let message = hint.map(|h| format!("{h}{}", detail.as_ref().map(|d| format!("\n\n{d}")).unwrap_or_default()));
                ai.error = Some((title, message));
                if let Some(last) = ai.assistant_mut() {
                    last.error = Some("The response stopped early.".into());
                }
            }
            AgentEvent::Cancelled => {
                self.refresh_git_status();
                let ai = &mut self.studio.ai;
                if let Some(m) = ai.messages.last_mut() {
                    m.finished.get_or_insert_with(Instant::now);
                }
                ai.running = false;
                ai.run = None;
                ai.approval = None;
                if let Some(last) = ai.assistant_mut() {
                    if last.text.trim().is_empty() {
                        last.text = "Stopped.".into();
                    }
                }
                ai.scroll_to_bottom = true;
            }
        }
    }

    pub fn submit_prompt(&mut self, prompt: String) {
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        if self.studio.ai.running {
            self.show_toast(crate::app::ToastKind::Info, "The agent is still working".into(), Some("Stop it before sending another message.".into()));
            return;
        }
        let Some(root) = self.workspace.as_ref().map(|w| w.root.clone()) else {
            self.show_toast(crate::app::ToastKind::Info, "Open a project first".into(), Some("The agent needs a workspace to read and edit.".into()));
            return;
        };
        let Some(provider) = self.store.provider(&self.store.settings.ai.default_provider).cloned() else {
            self.pending_dialog = Some(crate::app::Dialog::connect());
            return;
        };
        // The key itself is read from the Keychain when the run starts, off
        // this thread; here it is enough to know one is stored.
        if provider.needs_key() && !crate::ai::keys::has_key(&provider.id) {
            self.pending_dialog = Some(crate::app::Dialog::connect_to(crate::ui::accounts::Account::of(&provider)));
            return;
        }
        if let Some(agent) = provider.agent {
            let status = self.services.agent(agent);
            if !self.services.probing && !status.ready() {
                self.pending_dialog = Some(crate::app::Dialog::connect_to(crate::ui::accounts::Account::Agent(agent)));
                return;
            }
        }

        let model = if self.store.settings.ai.default_model.trim().is_empty() {
            provider.effective_model()
        } else {
            self.store.settings.ai.default_model.clone()
        };
        if model.trim().is_empty() {
            self.show_toast(crate::app::ToastKind::Error, "Select a model".into(), Some("Choose a model in Settings → AI.".into()));
            return;
        }

        let mode = self.store.settings.ai.mode;
        let reasoning = self.store.settings.ai.reasoning;
        let permission = self.store.settings.ai.permission;
        let temperature = self.store.settings.ai.custom_temperature.then_some(self.store.settings.ai.temperature);
        let max_context = self.store.settings.ai.max_context_chars.max(4_000);
        let profile = self
            .store
            .settings
            .agents
            .iter()
            .find(|a| a.builtin)
            .cloned()
            .unwrap_or_else(default_profile);

        let (cleaned, attachments) = mention_attachments(&prompt, &root);
        let prompt = if cleaned.trim().is_empty() { prompt.clone() } else { cleaned };
        let workspace = self.workspace.as_ref();
        let mut context = WorkspaceContext::default();
        context.name = workspace.map(|w| w.name.clone()).unwrap_or_default();
        context.root = root.display().to_string();
        context.branch = workspace.and_then(|w| w.branch.clone());
        context.top_level = top_level(&root);
        context.project_markers = markers(&root);
        // The file previewed in the side panel is what "this file" means.
        let previewed = self.panel.preview.as_ref().map(|p| p.path.clone());
        context.open_files = previewed
            .iter()
            .filter_map(|p| p.strip_prefix(&root).ok())
            .map(|p| p.display().to_string())
            .collect();
        context.current_file = context.open_files.first().cloned();
        if let Some(ws) = workspace {
            if ws.status.has_repo {
                context.git_summary = Some(format!(
                    "{} · {} changed file{}",
                    ws.branch.clone().unwrap_or_else(|| "detached".into()),
                    ws.status.count(),
                    if ws.status.count() == 1 { "" } else { "s" }
                ));
            }
        }
        context.diagnostics = Vec::new();

        let mut attached = String::new();
        for name in &attachments {
            if name == "git" {
                if let Some(summary) = &context.git_summary {
                    attached.push_str(&format!("\n<context name=\"git\">\n{summary}\n</context>\n"));
                }
                continue;
            }
            if name == "code" {
                if let Some(path) = self.panel.preview.as_ref().map(|p| p.path.clone()) {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        attached.push_str(&format!(
                            "\n<context file=\"{}\">\n{}\n</context>\n",
                            path.strip_prefix(&root).unwrap_or(&path).display(),
                            clamp_text(&text, 24_000)
                        ));
                    }
                }
                continue;
            }
            if name == "terminal" {
                let tail = self.studio.terminal.tail(80);
                if !tail.trim().is_empty() {
                    attached.push_str(&format!("\n<context name=\"terminal\">\n{}\n</context>\n", clamp_text(&tail, 8_000)));
                }
                continue;
            }
            let path = root.join(name);
            if path.is_dir() {
                let listing = list_dir(&path);
                attached.push_str(&format!("\n<context folder=\"{name}\">\n{listing}\n</context>\n"));
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                attached.push_str(&format!(
                    "\n<context file=\"{name}\">\n{}\n</context>\n",
                    clamp_text(&text, 30_000)
                ));
            }
        }

        let mut system = system_prompt(&profile.name, &profile.instructions, mode, &context);
        system.push_str(&self.store.settings.personalization.prompt_section());
        if !attached.trim().is_empty() {
            system.push_str("\n## Attached context\n");
            system.push_str(&clamp_text(&attached, max_context / 2));
        }

        let mut history: Vec<ChatMessage> = Vec::new();
        for message in &self.studio.ai.messages {
            if message.user {
                if !message.text.trim().is_empty() {
                    history.push(ChatMessage::user(message.text.clone()));
                }
            } else if !message.text.trim().is_empty() {
                history.push(ChatMessage::assistant(message.text.clone()));
            }
        }
        history.push(ChatMessage::user(prompt.clone()));

        self.studio.ai.messages.push(PanelMessage {
            user: true,
            text: prompt.clone(),
            reasoning: String::new(),
            tools: Vec::new(),
            error: None,
            created: Instant::now(),
                        finished: None,
        });
        self.studio.ai.messages.push(PanelMessage {
            user: false,
            text: String::new(),
            reasoning: String::new(),
            tools: Vec::new(),
            error: None,
            created: Instant::now(),
                        finished: None,
        });
        self.studio.ai.input.clear();
        self.studio.ai.error = None;
        self.studio.ai.running = true;
        self.studio.ai.scroll_to_bottom = true;
        self.studio.ai.last_prompt = Some(prompt);

        let index = self.workspace.as_ref().map(|w| w.index.clone());
        // A command-line agent keeps its own history; continue its session
        // only while this thread stays on the same account.
        let resume = self.studio.ai.cli_session.as_ref().filter(|(id, _)| *id == provider.id).map(|(_, session)| session.clone());
        let options = AgentOptions {
            root,
            provider,
            http: self.services.http(),
            system,
            model,
            messages: history,
            reasoning,
            temperature,
            max_tokens: 16_384,
            mode,
            permission,
            allowed_tools: if profile.allowed_tools.is_empty() {
                Vec::new()
            } else {
                profile.allowed_tools.clone()
            },
            index,
            diagnostics: String::new(),
            mcp: self.store.settings.mcp.iter().filter(|s| s.enabled).cloned().collect(),
            resume,
        };
        let handle = self.rt.handle().clone();
        let run = runtime::spawn(&handle, options);
        self.studio.ai.run = Some(run);
    }
}

fn default_profile() -> AgentProfile {
    AgentProfile {
        id: "palm-agent".into(),
        name: "Palm Agent".into(),
        role: String::new(),
        instructions: "You are a senior software engineer. Keep changes focused and verify your work.".into(),
        provider_id: None,
        model: None,
        mode: AgentMode::Agent,
        permission: PermissionLevel::AskForDestructive,
        reasoning: None,
        temperature: None,
        allowed_tools: Vec::new(),
        working_directory: None,
        builtin: true,
    }
}

fn top_level(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(read) = std::fs::read_dir(root) {
        for item in read.flatten().take(60) {
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            let dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            out.push(if dir { format!("{name}/") } else { name });
        }
    }
    out.sort();
    out
}

fn markers(root: &Path) -> Vec<String> {
    [
        "Cargo.toml",
        "package.json",
        "Package.swift",
        "project.pbxproj",
        "go.mod",
        "pyproject.toml",
        "requirements.txt",
        "Gemfile",
        "Makefile",
        "CMakeLists.txt",
        "Dockerfile",
        "README.md",
    ]
    .iter()
    .filter(|name| root.join(name).exists() || root.join(".git").exists() && **name == ".git")
    .map(|s| s.to_string())
    .collect()
}

fn list_dir(dir: &Path) -> String {
    let mut out = String::new();
    if let Ok(read) = std::fs::read_dir(dir) {
        let mut entries: Vec<(bool, String)> = Vec::new();
        for item in read.flatten().take(200) {
            let name = item.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            entries.push((is_dir, name));
        }
        entries.sort();
        for (is_dir, name) in entries {
            out.push_str(&name);
            if is_dir {
                out.push('/');
            }
            out.push('\n');
        }
    }
    out
}

pub(crate) fn tool_row(ui: &mut egui::Ui, theme: &Theme, tool: &mut PanelTool) {
    let (color, icon) = match tool.status {
        ToolStatus::Running => (theme.colors.accent, Icon::Refresh),
        ToolStatus::WaitingApproval => (theme.colors.warning, Icon::Lock),
        ToolStatus::Success => (theme.colors.success, Icon::CheckCircle),
        ToolStatus::Failed => (theme.colors.danger, Icon::Warning),
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme.colors.hover);
    }
    icon.paint(
        ui.painter(),
        Rect::from_min_size(rect.min + Vec2::new(4.0, 7.0), Vec2::splat(12.0)),
        color,
        1.1,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 22.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        ellipsize(&tool.summary, 46),
        FontId::new(12.0, egui::FontFamily::Name("palm-mono".into())),
        if tool.status == ToolStatus::WaitingApproval { theme.colors.warning } else { theme.colors.text_secondary },
    );
    ui.painter().text(
        egui::pos2(rect.right() - 6.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        if tool.status == ToolStatus::Running { "running" } else { "" },
        FontId::new(12.0, egui::FontFamily::Proportional),
        theme.colors.text_disabled,
    );
    if resp.clicked() && !tool.output.is_empty() {
        tool.expanded = !tool.expanded;
    }
    if tool.expanded && !tool.output.is_empty() {
        let output = clamp_text(&tool.output, 6_000);
        egui::Frame::new()
            .fill(theme.colors.editor_bg)
            .corner_radius(CornerRadius::same(5))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 2.0).max(60.0));
                egui::ScrollArea::both().max_height(180.0).show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(output)
                                .font(FontId::new(11.0, egui::FontFamily::Name("palm-mono".into())))
                                .color(theme.colors.text_tertiary),
                        )
                        .wrap_mode(egui::TextWrapMode::Extend)
                        .selectable(true),
                    );
                });
            });
        ui.add_space(4.0);
    }
}

pub(crate) fn approval_card(
    ui: &mut egui::Ui,
    theme: &Theme,
    request: &ApprovalRequest,
    enabled: bool,
    approve: &mut Option<(u64, bool)>,
) {
    let width = ui.available_width();
    egui::Frame::new()
        .fill(theme.colors.elevated)
        .corner_radius(CornerRadius::same(theme.radius_card))
        .stroke(Stroke::new(1.0_f32, theme.alpha(theme.colors.warning, 110)))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width((width - 24.0).max(80.0));
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                Icon::Shield.paint(ui.painter(), r, theme.colors.warning, 1.5);
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Approval needed").size(11.5).color(theme.colors.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(match request.risk {
                            crate::ai::permissions::Risk::Safe => "read-only",
                            crate::ai::permissions::Risk::Mutating => "modifies files",
                            crate::ai::permissions::Risk::Destructive => "destructive",
                        })
                        .size(10.5)
                        .color(theme.colors.text_tertiary),
                    );
                });
            });
            ui.add_space(5.0);
            ui.label(egui::RichText::new(ellipsize(&request.summary, 80)).size(11.0).color(theme.colors.text_secondary));
            if let Some(preview) = &request.preview {
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(theme.colors.editor_bg)
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width((width - 40.0).max(60.0));
                        egui::ScrollArea::both().max_height(150.0).show(ui, |ui| {
                            for line in preview.lines().take(80) {
                                let color = if line.starts_with('+') {
                                    theme.colors.success
                                } else if line.starts_with('-') {
                                    theme.colors.danger
                                } else {
                                    theme.colors.text_tertiary
                                };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line)
                                            .font(FontId::new(11.0, egui::FontFamily::Name("palm-mono".into())))
                                            .color(color),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .selectable(true),
                                );
                            }
                        });
                    });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let allow = ui.add_enabled(
                    enabled,
                    egui::Button::new(egui::RichText::new("Allow once").size(11.0))
                        .fill(theme.colors.text)
                        .min_size(Vec2::new(82.0, 24.0)),
                );
                // egui buttons do not automatically contrast the label; repaint it.
                if allow.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if allow.clicked() {
                    *approve = Some((request.id, true));
                }
                let deny = ui.add_enabled(
                    enabled,
                    egui::Button::new(egui::RichText::new("Deny").size(11.0))
                        .fill(Color32::TRANSPARENT)
                        .min_size(Vec2::new(54.0, 24.0)),
                );
                if deny.clicked() {
                    *approve = Some((request.id, false));
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Palm will not run this without your consent.")
                        .size(10.5)
                        .color(theme.colors.text_disabled),
                );
            });
        });
}

pub(crate) fn error_card(ui: &mut egui::Ui, theme: &Theme, title: &str, detail: Option<&str>) {
    let width = ui.available_width();
    egui::Frame::new()
        .fill(theme.alpha(theme.colors.danger, 18))
        .corner_radius(CornerRadius::same(theme.radius_medium))
        .stroke(Stroke::new(1.0_f32, theme.alpha(theme.colors.danger, 70)))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width((width - 20.0).max(60.0));
            ui.label(egui::RichText::new(title).size(11.5).color(theme.colors.danger));
            if let Some(detail) = detail {
                ui.add_space(3.0);
                ui.label(egui::RichText::new(detail).size(11.5).color(theme.colors.text_secondary));
            }
        });
}

pub(crate) fn inline_job(text: &str, theme: &Theme, size: f32, max_width: f32, color: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width;
    let base = egui::TextFormat {
        font_id: FontId::new(size, egui::FontFamily::Proportional),
        color,
        ..Default::default()
    };
    let code = egui::TextFormat {
        font_id: FontId::new(size - 1.0, egui::FontFamily::Name("palm-mono".into())),
        color,
        background: theme.colors.hover,
        ..Default::default()
    };
    let mut in_code = false;
    let mut start = 0usize;
    for (i, ch) in text.char_indices() {
        if ch == '`' {
            if i > start {
                job.append(&text[start..i], 0.0, if in_code { code.clone() } else { base.clone() });
            }
            in_code = !in_code;
            start = i + 1;
        }
    }
    if start < text.len() {
        job.append(&text[start..], 0.0, if in_code { code } else { base });
    }
    job
}

pub(crate) fn ellipsize(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
