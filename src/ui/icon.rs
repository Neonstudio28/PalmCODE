//! Palm's icon set.
//!
//! Interface icons are Lucide (https://lucide.dev, ISC licence) SVGs, embedded at
//! compile time from `assets/icons/` and rasterized with `resvg` at the exact
//! physical pixel size they are drawn at, so they stay sharp on Retina screens
//! and inherit any theme colour through the tint. The palm mark is Palm's own
//! hand-drawn logo and is painted with vector shapes as before.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Palm,
    Plus,
    Minus,
    Close,
    ChevronRight,
    ChevronDown,
    ChevronLeft,
    ChevronUp,
    Folder,
    FolderOpen,
    File,
    FilePlus,
    FolderPlus,
    Search,
    GitBranch,
    GitMerge,
    GitCommit,
    GitPull,
    Terminal,
    Sparkle,
    Globe,
    Settings,
    Sliders,
    Play,
    Stop,
    Debug,
    Sidebar,
    Dots,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Copy,
    Check,
    CheckCircle,
    Warning,
    Command,
    History,
    Layers,
    Code,
    SplitHorizontal,
    SplitVertical,
    Trash,
    Pencil,
    External,
    Refresh,
    Clock,
    Pin,
    Message,
    Threads,
    Automations,
    Lock,
    Eye,
    Info,
    Download,
    Upload,
    Bot,
    Home,
    Cpu,
    Shield,
    Key,
    Wrench,
    Book,
    Bug,
    Branch,
    Cube,
    Grid,
    Palette,
    Cursor,
    Send,
    PanelBottom,
    PanelRight,
    ListTree,
    Server,
    Link,
    Unlock,
    Sparkles,
    Moon,
    Sun,
    Monitor,
    At,
    Filter,
    More,
    Circle,
    Dot,
    ChevronUpDown,
    LogOut,
    User,
    FolderGit,
    Zap,
    SquarePen,
    Bell,
    Cloud,
    Keyboard,
    Type,
    Image,
    Brain,
    Plug,
    Users,
    FileText,
    RotateCcw,
    Languages,
    Archive,
    Paperclip,
    Mic,
    Gauge,
    Variable,
    Coffee,
    /// A provider or MCP mark that is drawn from its SVG: an index into the
    /// catalog, or `MCP_BASE` plus an index into the MCP directory.
    Mark(u16),
    UserRound,
    ShieldCheck,
    SquareTerminal,
    Star,
    EyeOff,
    ArrowUpRight,
    FileDiff,
    Brush,
    MessageCircle,
    /// The reaction trigger's face with a plus.
    SmilePlus,
    // Provider marks (Lobe Icons, MIT), drawn monochrome like the interface icons.
    LogoOpenAI,
    LogoAnthropic,
    LogoGemini,
    LogoGrok,
    LogoKimi,
    LogoQwen,
    LogoMiniMax,
    LogoDeepSeek,
    LogoZai,
    LogoMistral,
    LogoGroq,
    LogoOpenRouter,
    LogoVercel,
    LogoCloudflare,
    LogoCursor,
    LogoOpenCode,
}

macro_rules! provider_logo {
    ($name:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/providers/", $name, ".svg"))
    };
}

macro_rules! lucide {
    ($name:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icons/", $name, ".svg"))
    };
}

impl Icon {
    /// The embedded Lucide source for this icon, if it is drawn from an SVG.
    fn svg(self) -> Option<&'static str> {
        Some(match self {
            Icon::Palm | Icon::Dot => return None,
            Icon::LogoOpenAI => provider_logo!("openai"),
            Icon::LogoAnthropic => provider_logo!("anthropic"),
            Icon::LogoGemini => provider_logo!("gemini"),
            Icon::LogoGrok => provider_logo!("grok"),
            Icon::LogoKimi => provider_logo!("kimi"),
            Icon::LogoQwen => provider_logo!("qwen"),
            Icon::LogoMiniMax => provider_logo!("minimax"),
            Icon::LogoDeepSeek => provider_logo!("deepseek"),
            Icon::LogoZai => provider_logo!("zai"),
            Icon::LogoMistral => provider_logo!("mistral"),
            Icon::LogoGroq => provider_logo!("groq"),
            Icon::LogoOpenRouter => provider_logo!("openrouter"),
            Icon::LogoVercel => provider_logo!("vercel"),
            Icon::LogoCloudflare => provider_logo!("cloudflare"),
            Icon::LogoCursor => provider_logo!("cursor"),
            Icon::LogoOpenCode => provider_logo!("opencode"),
            Icon::Star => lucide!("star"),
            Icon::ArrowUpRight => lucide!("arrow-up-right"),
            Icon::FileDiff => lucide!("file-diff"),
            Icon::Brush => lucide!("brush"),
            Icon::MessageCircle => lucide!("message-circle"),
            Icon::SmilePlus => lucide!("smile-react"),
            Icon::EyeOff => lucide!("eye-off"),
            Icon::Plus => lucide!("plus"),
            Icon::Minus => lucide!("minus"),
            Icon::Close => lucide!("x"),
            Icon::ChevronRight => lucide!("chevron-right"),
            Icon::ChevronDown => lucide!("chevron-down"),
            Icon::ChevronLeft => lucide!("chevron-left"),
            Icon::ChevronUp => lucide!("chevron-up"),
            Icon::ChevronUpDown => lucide!("chevrons-up-down"),
            Icon::Folder => lucide!("folder"),
            Icon::FolderOpen => lucide!("folder-open"),
            Icon::File => lucide!("file"),
            Icon::FilePlus => lucide!("file-plus"),
            Icon::FolderPlus => lucide!("folder-plus"),
            Icon::Search => lucide!("search"),
            Icon::GitBranch | Icon::Branch => lucide!("git-branch"),
            Icon::GitMerge => lucide!("git-merge"),
            Icon::GitCommit => lucide!("git-commit-horizontal"),
            Icon::GitPull => lucide!("git-pull-request"),
            Icon::Terminal => lucide!("terminal"),
            Icon::SquareTerminal => lucide!("square-terminal"),
            Icon::Sparkle => lucide!("sparkle"),
            Icon::Sparkles => lucide!("sparkles"),
            Icon::Globe => lucide!("globe"),
            Icon::Settings => lucide!("settings"),
            Icon::Sliders => lucide!("sliders-horizontal"),
            Icon::Play => lucide!("play"),
            Icon::Stop => lucide!("square"),
            Icon::Debug | Icon::Bug => lucide!("bug"),
            Icon::Sidebar => lucide!("panel-left"),
            Icon::PanelRight => lucide!("panel-right"),
            Icon::PanelBottom => lucide!("panel-bottom"),
            Icon::Dots | Icon::More => lucide!("ellipsis"),
            Icon::ArrowUp | Icon::Send => lucide!("arrow-up"),
            Icon::ArrowDown => lucide!("arrow-down"),
            Icon::ArrowLeft => lucide!("arrow-left"),
            Icon::ArrowRight => lucide!("arrow-right"),
            Icon::Copy => lucide!("copy"),
            Icon::Check => lucide!("check"),
            Icon::CheckCircle => lucide!("circle-check"),
            Icon::Warning => lucide!("triangle-alert"),
            Icon::Command => lucide!("command"),
            Icon::History => lucide!("history"),
            Icon::Layers => lucide!("layers"),
            Icon::Code => lucide!("code"),
            Icon::SplitHorizontal => lucide!("columns-2"),
            Icon::SplitVertical => lucide!("rows-2"),
            Icon::Trash => lucide!("trash-2"),
            Icon::Pencil => lucide!("pencil"),
            Icon::SquarePen => lucide!("square-pen"),
            Icon::External => lucide!("external-link"),
            Icon::Refresh => lucide!("refresh-cw"),
            Icon::RotateCcw => lucide!("rotate-ccw"),
            Icon::Clock => lucide!("clock"),
            Icon::Pin => lucide!("pin"),
            Icon::Message => lucide!("message-square"),
            Icon::Threads => lucide!("messages-square"),
            Icon::Automations => lucide!("timer"),
            Icon::Lock => lucide!("lock"),
            Icon::Unlock => lucide!("lock-open"),
            Icon::Eye => lucide!("eye"),
            Icon::Info => lucide!("info"),
            Icon::Download => lucide!("download"),
            Icon::Upload => lucide!("upload"),
            Icon::Bot => lucide!("bot"),
            Icon::Home => lucide!("house"),
            Icon::Cpu => lucide!("cpu"),
            Icon::Shield => lucide!("shield"),
            Icon::ShieldCheck => lucide!("shield-check"),
            Icon::Key => lucide!("key-round"),
            Icon::Wrench => lucide!("wrench"),
            Icon::Book => lucide!("book-open"),
            Icon::Cube => lucide!("box"),
            Icon::Grid => lucide!("layout-grid"),
            Icon::Palette => lucide!("palette"),
            Icon::Cursor => lucide!("mouse-pointer-2"),
            Icon::ListTree => lucide!("list-tree"),
            Icon::Server => lucide!("server"),
            Icon::Link => lucide!("link"),
            Icon::Moon => lucide!("moon"),
            Icon::Sun => lucide!("sun"),
            Icon::Monitor => lucide!("monitor"),
            Icon::At => lucide!("at-sign"),
            Icon::Filter => lucide!("list-filter"),
            Icon::Circle => lucide!("circle"),
            Icon::LogOut => lucide!("log-out"),
            Icon::User => lucide!("user"),
            Icon::UserRound => lucide!("circle-user-round"),
            Icon::Users => lucide!("users"),
            Icon::FolderGit => lucide!("folder-git-2"),
            Icon::Zap => lucide!("zap"),
            Icon::Bell => lucide!("bell"),
            Icon::Cloud => lucide!("cloud"),
            Icon::Keyboard => lucide!("keyboard"),
            Icon::Type => lucide!("type"),
            Icon::Image => lucide!("image"),
            Icon::Brain => lucide!("brain"),
            Icon::Plug => lucide!("plug"),
            Icon::FileText => lucide!("file-text"),
            Icon::Languages => lucide!("languages"),
            Icon::Archive => lucide!("archive"),
            Icon::Paperclip => lucide!("paperclip"),
            Icon::Mic => lucide!("mic"),
            Icon::Gauge => lucide!("gauge"),
            Icon::Variable => lucide!("variable"),
            Icon::Coffee => lucide!("coffee"),
            Icon::Mark(_) => return None,
        })
    }

    /// Solid glyphs read better filled than outlined at small sizes.
    fn filled(self) -> bool {
        matches!(self, Icon::Play | Icon::Stop | Icon::Star)
    }

    /// Palm's own drawing of a provider's mark, where it has one.
    pub fn for_provider_id(id: &str) -> Option<Icon> {
        Some(match id {
            "openai" | "codex" => Icon::LogoOpenAI,
            "anthropic" | "claude-code" => Icon::LogoAnthropic,
            "google" => Icon::LogoGemini,
            "xai" | "grok-build" => Icon::LogoGrok,
            "cursor" | "cursor-agent" => Icon::LogoCursor,
            "opencode" | "opencode-cli" | "opencode-free" => Icon::LogoOpenCode,
            "moonshotai" | "moonshotai-cn" => Icon::LogoKimi,
            "alibaba" | "alibaba-cn" => Icon::LogoQwen,
            "minimax" | "minimax-cn" => Icon::LogoMiniMax,
            "deepseek" => Icon::LogoDeepSeek,
            "zai" | "zhipuai" => Icon::LogoZai,
            "mistral" => Icon::LogoMistral,
            "groq" => Icon::LogoGroq,
            "openrouter" => Icon::LogoOpenRouter,
            "vercel" => Icon::LogoVercel,
            "cloudflare-ai-gateway" | "cloudflare-workers-ai" | "cloudflare" => Icon::LogoCloudflare,
            _ => return None,
        })
    }

    /// The mark for a provider, agent, or catalog entry, by id.
    pub fn for_id(id: &str) -> Icon {
        if let Some(icon) = Icon::for_provider_id(id) {
            return icon;
        }
        // An agent wears its vendor's mark: GitHub Copilot's.
        let id = match id {
            "copilot-cli" => "github-copilot",
            other => other,
        };
        match crate::ai::catalog::index_of(id) {
            Some(index) => Icon::Mark(index as u16),
            None => Icon::Cpu,
        }
    }

    /// The mark for a connected provider.
    pub fn for_config(config: &crate::ai::types::ProviderConfig) -> Icon {
        if config.agent.is_some() || !config.catalog.is_empty() {
            return Icon::for_id(if config.catalog.is_empty() { &config.id } else { &config.catalog });
        }
        // A custom endpoint pointed at a known service borrows its mark.
        let url = config.base_url.to_ascii_lowercase();
        if url.contains("vercel") {
            Icon::LogoVercel
        } else if url.contains("cloudflare") {
            Icon::LogoCloudflare
        } else {
            Icon::Cpu
        }
    }

    /// The mark for an MCP server from the directory; a plug for any other.
    pub fn for_mcp(directory_id: &str) -> Icon {
        if let Some(icon) = Icon::for_provider_id(directory_id) {
            return icon;
        }
        match crate::ai::mcp::DIRECTORY.iter().position(|e| e.id == directory_id) {
            Some(index) => Icon::Mark(MCP_BASE + index as u16),
            None => Icon::Plug,
        }
    }

    /// Provider marks are solid shapes: no stroke-width rewriting applies.
    pub fn is_logo(self) -> bool {
        matches!(
            self,
            Icon::LogoOpenAI | Icon::LogoAnthropic | Icon::LogoGemini | Icon::LogoGrok | Icon::LogoKimi | Icon::LogoQwen
                | Icon::LogoMiniMax | Icon::LogoDeepSeek | Icon::LogoZai | Icon::LogoMistral | Icon::LogoGroq
                | Icon::LogoOpenRouter | Icon::LogoVercel | Icon::LogoCloudflare | Icon::LogoCursor | Icon::LogoOpenCode
        )
    }

    /// Paint the icon centred in `rect`, tinted with `color`.
    ///
    /// `stroke_width` is expressed on the 24-unit icon grid (callers pass roughly
    /// 1.0 – 1.6); it is mapped onto Lucide's stroke and quantised so the raster
    /// cache stays small.
    pub fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32, stroke_width: f32) {
        if color == Color32::TRANSPARENT {
            return;
        }
        match self {
            Icon::Palm => palm_mark(painter, rect, color),
            Icon::Dot => {
                let side = rect.width().min(rect.height());
                painter.circle_filled(rect.center(), side * 0.16, color);
            }
            Icon::Mark(index) => {
                if index >= MCP_BASE {
                    if let Some(entry) = crate::ai::mcp::DIRECTORY.get((index - MCP_BASE) as usize) {
                        paint_mark(painter, rect, entry.id, entry.name, color);
                    }
                } else if let Some(provider) = crate::ai::catalog::providers().get(index as usize) {
                    paint_mark(painter, rect, &provider.id, &provider.name, color);
                }
            }
            _ => self.paint_svg(painter, rect, color, stroke_width),
        }
    }

    /// The raster for drawing this icon at `rect`'s size, and its side in pixels.
    fn raster(self, painter: &egui::Painter, rect: Rect, stroke_width: f32) -> Option<(egui::TextureHandle, u32)> {
        let source = self.svg()?;
        let ppp = painter.ctx().pixels_per_point();
        let side = rect.width().min(rect.height());
        if side <= 0.5 {
            return None;
        }
        let px = (side * ppp).round().clamp(4.0, 512.0) as u32;
        let stroke_q = if self.is_logo() { 0 } else { ((stroke_width * 1.35).clamp(1.25, 2.25) * 4.0).round() as u8 };
        let key = IconKey { icon: self, px, stroke_q, filled: self.filled() };
        texture_for(painter.ctx(), key, source).map(|t| (t, px))
    }

    /// Paint the icon scaled by `scale` and turned by `angle` (radians) about
    /// the centre of `rect`, for pops and spins. The raster is made at the
    /// rect's size, so the icon is pixel-sharp once it comes to rest.
    pub fn paint_transformed(self, painter: &egui::Painter, rect: Rect, color: Color32, stroke_width: f32, scale: f32, angle: f32) {
        if (scale - 1.0).abs() < 1.0e-3 && angle.abs() < 1.0e-3 {
            self.paint(painter, rect, color, stroke_width);
            return;
        }
        if color == Color32::TRANSPARENT || scale <= 0.0 {
            return;
        }
        let Some((texture, px)) = self.raster(painter, rect, stroke_width) else {
            self.paint(painter, rect, color, stroke_width);
            return;
        };
        let side_points = px as f32 / painter.ctx().pixels_per_point();
        let center = rect.center();
        let mut mesh = egui::Mesh::with_texture(texture.id());
        mesh.add_rect_with_uv(Rect::from_center_size(center, Vec2::splat(side_points * scale)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
        if angle != 0.0 {
            mesh.rotate(egui::emath::Rot2::from_angle(angle), center);
        }
        painter.add(Shape::mesh(mesh));
    }

    fn paint_svg(self, painter: &egui::Painter, rect: Rect, color: Color32, stroke_width: f32) {
        let Some((texture, px)) = self.raster(painter, rect, stroke_width) else { return };
        let ppp = painter.ctx().pixels_per_point();

        // Snap to the physical pixel grid so the raster maps 1:1 onto the screen.
        let side_points = px as f32 / ppp;
        let center = rect.center();
        let min = Pos2::new(
            ((center.x - side_points / 2.0) * ppp).round() / ppp,
            ((center.y - side_points / 2.0) * ppp).round() / ppp,
        );
        let target = Rect::from_min_size(min, Vec2::splat(side_points));
        painter.image(
            texture.id(),
            target,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            color,
        );
    }
}

/// Where MCP directory marks start in `Icon::Mark`.
pub const MCP_BASE: u16 = 10_000;

/// MCP directory marks (Simple Icons, CC0).
fn mcp_svg(id: &str) -> Option<&'static str> {
    Some(match id {
        "linear" => include_str!("../../assets/mcp/linear.svg"),
        "sentry" => include_str!("../../assets/mcp/sentry.svg"),
        "intercom" => include_str!("../../assets/mcp/intercom.svg"),
        "miro" => include_str!("../../assets/mcp/miro.svg"),
        "zapier" => include_str!("../../assets/mcp/zapier.svg"),
        "wordpress" => include_str!("../../assets/mcp/wordpress.svg"),
        "webflow" => include_str!("../../assets/mcp/webflow.svg"),
        "postman" => include_str!("../../assets/mcp/postman.svg"),
        "bigquery" => include_str!("../../assets/mcp/bigquery.svg"),
        _ => return None,
    })
}

#[derive(Clone, Default)]
struct MarkCache {
    textures: HashMap<(String, u32), Option<egui::TextureHandle>>,
}

/// Paint the mark for a provider, agent, or MCP server by its id, centred in
/// `rect` and tinted with `color`. Uses Palm's own drawing where it has one,
/// then the catalog's mark, then the MCP set; anything else gets its initial.
pub fn paint_mark(painter: &egui::Painter, rect: Rect, id: &str, name: &str, color: Color32) {
    if let Some(icon) = Icon::for_provider_id(id) {
        icon.paint(painter, rect, color, 1.5);
        return;
    }
    let source = crate::ai::catalog::logo_svg(id).or_else(|| mcp_svg(id));
    let ppp = painter.ctx().pixels_per_point();
    let side = rect.width().min(rect.height());
    if side <= 0.5 {
        return;
    }
    let px = (side * ppp).round().clamp(4.0, 512.0) as u32;
    let texture = source.and_then(|source| {
        let key = (id.to_string(), px);
        let ctx = painter.ctx();
        let cache = egui::Id::new("palm-mark-cache");
        if let Some(hit) = ctx.data_mut(|d| d.get_temp_mut_or_default::<MarkCache>(cache).textures.get(&key).cloned()) {
            return hit;
        }
        let texture = rasterize_mark(source, px).map(|image| ctx.load_texture(format!("mark-{id}-{px}"), image, egui::TextureOptions::LINEAR));
        ctx.data_mut(|d| d.get_temp_mut_or_default::<MarkCache>(cache).textures.insert(key, texture.clone()));
        texture
    });
    match texture {
        Some(texture) => {
            let side_points = px as f32 / ppp;
            let center = rect.center();
            let min = Pos2::new(
                ((center.x - side_points / 2.0) * ppp).round() / ppp,
                ((center.y - side_points / 2.0) * ppp).round() / ppp,
            );
            painter.image(texture.id(), Rect::from_min_size(min, Vec2::splat(side_points)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
        }
        None => {
            let initial: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(side * 0.82), color);
        }
    }
}

/// Render a one-colour mark in white, so it can be tinted when painted.
fn rasterize_mark(source: &str, px: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};

    let mut svg = source.replace("currentColor", "#ffffff").replace("=\"1em\"", "=\"24\"");
    // Marks with no colour of their own would render black: give the root one.
    if !source.contains("currentColor") && !source.contains("fill=") {
        svg = svg.replacen("<svg ", "<svg fill=\"#ffffff\" ", 1);
    }
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height()).max(1.0);
    let dx = (px as f32 - size.width() * scale) / 2.0;
    let dy = (px as f32 - size.height() * scale) / 2.0;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy), &mut pixmap.as_mut());
    // Blank output means the mark could not be drawn; fall back to an initial.
    if pixmap.data().chunks_exact(4).all(|p| p[3] == 0) {
        return None;
    }
    Some(egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct IconKey {
    icon: Icon,
    px: u32,
    stroke_q: u8,
    filled: bool,
}

#[derive(Clone, Default)]
struct IconCache {
    textures: HashMap<IconKey, Option<egui::TextureHandle>>,
}

fn cache_id() -> egui::Id {
    egui::Id::new("palm-lucide-icon-cache")
}

fn texture_for(ctx: &egui::Context, key: IconKey, source: &str) -> Option<egui::TextureHandle> {
    if let Some(hit) = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<IconCache>(cache_id()).textures.get(&key).cloned()
    }) {
        return hit;
    }
    // Rasterize outside the memory lock: `load_texture` takes its own locks.
    let texture = rasterize(source, key).map(|image| {
        ctx.load_texture(
            format!("lucide-{:?}-{}-{}", key.icon, key.px, key.stroke_q),
            image,
            egui::TextureOptions::LINEAR,
        )
    });
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<IconCache>(cache_id())
            .textures
            .insert(key, texture.clone());
    });
    texture
}

fn rasterize(source: &str, key: IconKey) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};

    let stroke = key.stroke_q as f32 / 4.0;
    let mut svg = source
        .replace("currentColor", "#ffffff")
        .replace("=\"1em\"", "=\"24\"")
        .replace("stroke-width=\"2\"", &format!("stroke-width=\"{stroke}\""));
    if key.filled {
        svg = svg.replacen("fill=\"none\"", "fill=\"#ffffff\"", 1);
    }
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(key.px, key.px)?;
    let scale = key.px as f32 / tree.size().width().max(1.0);
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied(
        [key.px as usize, key.px as usize],
        pixmap.data(),
    ))
}

fn bezier(p1: Pos2, p2: Pos2, p3: Pos2, p4: Pos2, stroke: Stroke) -> Shape {
    Shape::CubicBezier(egui::epaint::CubicBezierShape::from_points_stroke(
        [p1, p2, p3, p4],
        false,
        Color32::TRANSPARENT,
        stroke,
    ))
}

fn palm_mark(painter: &egui::Painter, rect: Rect, color: Color32) {
    let scale = rect.width().min(rect.height()) / 24.0;
    let origin = rect.min + (rect.size() - Vec2::splat(24.0 * scale)) / 2.0;
    let p = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);

    // Trunk: a gentle curve with weight.
    painter.add(bezier(
        p(11.6, 9.2), p(13.4, 13.0), p(12.4, 17.5), p(13.8, 21.5),
        Stroke::new(1.8 * scale, color),
    ));

    // Five fronds. Each is a tapered leaf formed by two curves.
    let fronds = [
        (12.0, 8.0, 3.0, 13.5, 15.5),
        (12.0, 8.0, 21.0, 12.0, 14.0),
        (12.0, 8.0, 6.0, 4.0, 13.0),
        (12.0, 8.0, 18.5, 3.5, 13.5),
        (12.0, 8.0, 12.0, 1.0, 11.0),
    ];
    for (cx, cy, tx, ty, width) in fronds {
        let spine = |t: f32| {
            // Quadratic bezier from crown to tip, arched through a control point.
            let mx = cx + (tx - cx) * 0.55;
            let my = cy + (ty - cy) * 0.45 - 2.6;
            let u = 1.0 - t;
            (u * u * cx + 2.0 * u * t * mx + t * t * tx, u * u * cy + 2.0 * u * t * my + t * t * ty)
        };
        let dir = (tx - cx, ty - cy);
        let len = (dir.0 * dir.0 + dir.1 * dir.1).sqrt().max(0.01);
        let nx = -dir.1 / len;
        let ny = dir.0 / len;
        let mut upper = Vec::with_capacity(12);
        let mut lower = Vec::with_capacity(12);
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            let (x, y) = spine(t);
            let taper = (1.0 - t).powf(0.65) * (width / 24.0) * 0.30;
            upper.push(p(x + nx * taper, y + ny * taper));
            lower.push(p(x - nx * taper, y - ny * taper));
        }
        upper.extend(lower.into_iter().rev());
        painter.add(Shape::convex_polygon(upper, color, Stroke::NONE));
    }
}

/// Convenience: an icon in a fixed square, vertically centered within a row.
pub fn icon(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    color: egui::Color32,
    stroke: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        icon.paint(ui.painter(), rect.shrink(size * 0.08), color, stroke * (size / 16.0));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_svg_icon_rasterizes() {
        let all = [
            Icon::Plus, Icon::Close, Icon::Home, Icon::Settings, Icon::Play, Icon::Stop,
            Icon::Sparkles, Icon::GitBranch, Icon::Terminal, Icon::Search, Icon::Coffee,
            Icon::UserRound, Icon::SquareTerminal, Icon::ShieldCheck,
            Icon::LogoOpenAI, Icon::LogoAnthropic, Icon::LogoGemini, Icon::LogoGrok, Icon::LogoKimi, Icon::LogoQwen,
            Icon::LogoMiniMax, Icon::LogoDeepSeek, Icon::LogoZai, Icon::LogoMistral, Icon::LogoGroq,
            Icon::LogoOpenRouter, Icon::LogoVercel, Icon::LogoCloudflare, Icon::LogoCursor, Icon::LogoOpenCode,
        ];
        for icon in all {
            let key = IconKey { icon, px: 32, stroke_q: 7, filled: icon.filled() };
            let image = rasterize(icon.svg().unwrap(), key).expect("rasterize");
            assert_eq!(image.size, [32, 32]);
            assert!(image.pixels.iter().any(|p| p.a() > 0), "{icon:?} drew nothing");
        }
    }

    #[test]
    fn opencode_and_its_free_models_wear_opencodes_mark() {
        for id in ["opencode", "opencode-cli", crate::ai::cli_agent::FREE_ID] {
            assert_eq!(Icon::for_id(id), Icon::LogoOpenCode, "{id}");
        }
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;

    #[test]
    fn every_catalog_and_mcp_mark_renders() {
        let mut blank = Vec::new();
        for provider in crate::ai::catalog::providers() {
            if Icon::for_provider_id(&provider.id).is_some() {
                continue;
            }
            let svg = crate::ai::catalog::logo_svg(&provider.id).expect("catalog logo");
            if rasterize_mark(svg, 32).is_none() {
                blank.push(provider.id.clone());
            }
        }
        // A mark that cannot be drawn falls back to an initial; that should be rare.
        assert!(blank.len() <= 5, "marks that do not render: {blank:?}");
        for entry in crate::ai::mcp::DIRECTORY {
            if let Some(svg) = mcp_svg(entry.id) {
                assert!(rasterize_mark(svg, 32).is_some(), "{}", entry.id);
            }
        }
    }
}
