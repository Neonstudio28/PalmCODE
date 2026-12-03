//! A native port of React Bits' `<GradientASCII />`: a soft gradient of light
//! read back as a grid of characters, with drifting light, cursor scramble,
//! click waves and a decode-in intro. One fragment pass on the GPU through an
//! egui-wgpu paint callback.
//!
//! The web version renders the light field to a half-size texture and blurs a
//! separate halo target. Here the field is evaluated analytically, once at
//! each pixel for the wash and once at its cell's centre for the character,
//! and the glow comes from a blurrier mip level of the glyph atlas, so it all
//! fits in one draw with no offscreen targets.
//!
//! Beyond the original, the shape can morph between two of the four shapes
//! (`shape_mix`), the light/dark look crossfades (`light` is 0..1), and a
//! global `scramble` pulse re-decodes the characters, used between steps.

use std::num::NonZeroU64;

use eframe::egui;
use egui::{Color32, Rect};
use egui_wgpu::wgpu;

const MAX_COLORS: usize = 8;
const MAX_TRAIL: usize = 16;
const MAX_CLICKS: usize = 4;
const CLICK_LIFE: f32 = 1.2;
const TRAIL_LIFE: f32 = 0.7;
const TRAIL_STEP: f32 = 0.015;
const INTRO_SECONDS: f32 = 2.4;
const ATLAS_CELL_W: u32 = 60;
const ATLAS_CELL_H: u32 = 100;
const ATLAS_COLUMNS: u32 = 16;
const FONT_SCALE: f32 = 0.78;
const UNIFORM_FLOATS: usize = 4 * (11 + MAX_COLORS + MAX_TRAIL + MAX_CLICKS);

pub const DEFAULT_COLORS: [Color32; 4] = [
    Color32::from_rgb(0x1e, 0x3f, 0xd8),
    Color32::from_rgb(0xf6, 0xf8, 0xff),
    Color32::from_rgb(0xa5, 0xd8, 0xff),
    Color32::from_rgb(0x38, 0xbd, 0xf8),
];
/// The glyphs the light is drawn with. Symbols only (letters read as
/// garbled text): dots, rings, dashes and marks. They are sorted by how much
/// ink each one puts down when the atlas is built, so the order here is free.
pub const CHARACTERS: &str = " ·.:∙-~◦=+×•*÷≈○≡#%◎&@●";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Horizon = 0,
    Pinch = 1,
    Rise = 2,
    Eclipse = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickEffect {
    None = 0,
    Wave = 1,
    Burst = 2,
}

/// Everything the component's props control.
#[derive(Debug, Clone)]
pub struct Params {
    pub colors: Vec<Color32>,
    pub shape: Shape,
    pub cell_size: f32,
    pub density: f32,
    pub glyph_opacity: f32,
    pub gradient_opacity: f32,
    pub glow: f32,
    pub depth_of_field: f32,
    pub flicker: f32,
    pub softness: f32,
    pub scale: f32,
    pub flow: f32,
    pub speed: f32,
    pub grain: f32,
    pub variation: f32,
    pub mouse_interaction: bool,
    pub scramble_radius: f32,
    pub click_effect: ClickEffect,
    /// 0 = drawn as light on dark, 1 = a wash on paper. In between crossfades.
    pub light: f32,
    /// What sits behind the light (black in the dark, paper in the light).
    pub background: Color32,
    /// A thin line of colour along the edge of the glow (the home
    /// wallpaper's warm rim), drawn over the ramp instead of blended into it.
    pub rim: Color32,
    /// 0 = no rim.
    pub rim_strength: f32,
    /// Reduced motion: no drift, flicker, intro or pointer effects.
    pub reduce_motion: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            colors: DEFAULT_COLORS.to_vec(),
            shape: Shape::Horizon,
            cell_size: 18.0,
            density: 0.8,
            glyph_opacity: 0.85,
            gradient_opacity: 0.9,
            glow: 0.2,
            depth_of_field: 0.0,
            flicker: 0.2,
            softness: 0.5,
            scale: 1.0,
            flow: 0.5,
            speed: 1.0,
            grain: 0.08,
            variation: 0.0,
            mouse_interaction: true,
            scramble_radius: 0.1,
            click_effect: ClickEffect::Wave,
            light: 0.0,
            background: Color32::BLACK,
            rim: Color32::TRANSPARENT,
            rim_strength: 0.0,
            reduce_motion: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
    age: f32,
}

/// The animation clock and pointer history. Keep one per on-screen instance.
#[derive(Debug)]
pub struct GradientAscii {
    time: f32,
    glyph_time: f32,
    intro: f32,
    frame_seed: f32,
    grain_clock: f32,
    last: Option<f64>,
    trail: Vec<Point>,
    clicks: Vec<Point>,
    /// The shape being left, the one arriving, and how far along (0..1).
    from: Shape,
    to: Shape,
    morph: f32,
    scramble: f32,
}

impl GradientAscii {
    pub fn new(shape: Shape, intro: bool) -> Self {
        Self {
            time: 0.0,
            glyph_time: 0.0,
            intro: if intro { 0.0 } else { 1.0 },
            frame_seed: 0.0,
            grain_clock: 0.0,
            last: None,
            trail: Vec::new(),
            clicks: Vec::new(),
            from: shape,
            to: shape,
            morph: 1.0,
            scramble: 0.0,
        }
    }

    /// Scramble every character for a moment, as they decode back in.
    pub fn pulse(&mut self, strength: f32) {
        self.scramble = self.scramble.max(strength.clamp(0.0, 1.0));
    }

    /// Paint into `rect`. Requests repaints while anything moves.
    pub fn show(&mut self, ui: &egui::Ui, rect: Rect, params: &Params) {
        let ctx = ui.ctx();
        let now = ctx.input(|i| i.time);
        let dt = self.last.map(|l| ((now - l) as f32).clamp(0.001, 0.05)).unwrap_or(1.0 / 60.0);
        self.last = Some(now);
        let reduce = params.reduce_motion;

        if params.shape != self.to {
            // Start a new morph from wherever the current one stands.
            self.from = if self.morph < 0.5 { self.from } else { self.to };
            self.morph = if self.morph < 0.5 { self.morph } else { 1.0 - self.morph };
            self.to = params.shape;
            if self.from == self.to {
                self.morph = 1.0;
            }
        }
        if self.morph < 1.0 {
            self.morph = if reduce { 1.0 } else { (self.morph + dt / 1.4).min(1.0) };
        }
        self.scramble = (self.scramble - dt / 0.9).max(0.0);

        if !reduce {
            self.time += dt * params.speed.max(0.0) * 0.5;
            self.glyph_time += dt * params.speed.max(0.15);
            self.grain_clock += dt;
            if self.grain_clock > 1.0 / 24.0 {
                self.grain_clock = 0.0;
                self.frame_seed = (self.frame_seed + 1.0) % 97.0;
            }
        }
        self.intro = if reduce { 1.0 } else { (self.intro + dt / INTRO_SECONDS).min(1.0) };

        // Pointer, in the shader's space: height-normalised, centred, y up.
        let aspect = rect.width() / rect.height().max(1.0);
        let to_local = |pos: egui::Pos2| {
            let x = (pos.x - rect.left()) / rect.width().max(1.0);
            let y = 1.0 - (pos.y - rect.top()) / rect.height().max(1.0);
            let inside = (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
            (inside, (x - 0.5) * aspect, y - 0.5)
        };
        for point in self.trail.iter_mut().chain(self.clicks.iter_mut()) {
            point.age += dt;
        }
        self.trail.retain(|p| p.age <= TRAIL_LIFE);
        self.clicks.retain(|p| p.age <= CLICK_LIFE);
        if !reduce {
            let (hover, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()));
            if let (true, Some(pos)) = (params.mouse_interaction, hover) {
                let (inside, x, y) = to_local(pos);
                if inside {
                    let head = self.trail.first().copied();
                    let gap = head.map(|h| (x - h.x).hypot(y - h.y)).unwrap_or(f32::INFINITY);
                    if gap >= TRAIL_STEP {
                        if let Some(h) = head.filter(|h| h.age < 0.1) {
                            let steps = ((gap / (TRAIL_STEP * 2.0)).floor() as usize).min(6);
                            for i in 1..=steps {
                                let k = i as f32 / (steps + 1) as f32;
                                self.trail.insert(0, Point { x: h.x + (x - h.x) * k, y: h.y + (y - h.y) * k, age: 0.0 });
                            }
                        }
                        self.trail.insert(0, Point { x, y, age: 0.0 });
                        self.trail.truncate(MAX_TRAIL);
                    }
                }
            }
            if let (false, Some(pos)) = (params.click_effect == ClickEffect::None, pressed) {
                let (inside, x, y) = to_local(pos);
                if inside {
                    self.clicks.insert(0, Point { x, y, age: 0.0 });
                    self.clicks.truncate(MAX_CLICKS);
                }
            }
        }

        let ppp = ctx.pixels_per_point();
        let uniforms = self.uniforms(params, rect, ppp);
        let (width, height) = (uniforms[0], uniforms[1]);
        let (cell_w, cell_h) = (uniforms[16], uniforms[17]);
        let wash_size = (((width / 4.0).ceil() as u32).max(1), ((height / 4.0).ceil() as u32).max(1));
        let cells_size = ((width / cell_w).ceil() as u32 + 2, (height / cell_h).ceil() as u32 + 2);
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, Paint { uniforms, wash_size, cells_size }));

        let busy = !reduce || self.intro < 1.0 || self.morph < 1.0 || self.scramble > 0.0 || !self.trail.is_empty() || !self.clicks.is_empty();
        if busy {
            ctx.request_repaint();
        }
    }

    fn uniforms(&self, p: &Params, rect: Rect, ppp: f32) -> Box<[f32; UNIFORM_FLOATS]> {
        let width = (rect.width() * ppp).max(1.0);
        let height = (rect.height() * ppp).max(1.0);
        let cell_h = p.cell_size.clamp(6.0, 64.0) * ppp;
        let cell_w = cell_h * (ATLAS_CELL_W as f32 / ATLAS_CELL_H as f32);
        let offset = ((width - (width / cell_w).ceil() * cell_w) / 2.0, (height - (height / cell_h).ceil() * cell_h) / 2.0);
        let colors: Vec<Color32> = match p.colors.len() {
            0 => DEFAULT_COLORS.to_vec(),
            1 => vec![p.colors[0], p.colors[0]],
            _ => p.colors.iter().copied().take(MAX_COLORS).collect(),
        };
        let atlas = atlas_layout();
        let bg = p.background;
        let reduce = p.reduce_motion;
        let mut u = Box::new([0.0f32; UNIFORM_FLOATS]);
        let rim = p.rim;
        let rows: [[f32; 4]; 11] = [
            [width, height, self.time, self.glyph_time],
            [width / height, p.scale.clamp(0.4, 2.5), p.softness.clamp(0.0, 1.0), p.flow.clamp(0.0, 2.0)],
            [self.from as i32 as f32, self.to as i32 as f32, smooth(self.morph), colors.len() as f32],
            [self.intro, self.frame_seed, p.scramble_radius.clamp(0.02, 0.4), p.click_effect as i32 as f32],
            [cell_w, cell_h, offset.0, offset.1],
            [atlas.0 as f32, atlas.1 as f32, atlas.2 as f32, p.density.clamp(0.0, 1.0)],
            [p.glyph_opacity.clamp(0.0, 1.0), if reduce { 0.0 } else { p.flicker.clamp(0.0, 1.0) }, p.depth_of_field.clamp(0.0, 1.0), p.variation.max(0.0)],
            [p.light.clamp(0.0, 1.0), p.gradient_opacity.clamp(0.0, 1.0), p.glow.clamp(0.0, 2.0), p.grain.clamp(0.0, 0.4)],
            [self.scramble, 0.0, 0.0, 0.0],
            [bg.r() as f32 / 255.0, bg.g() as f32 / 255.0, bg.b() as f32 / 255.0, 1.0],
            [rim.r() as f32 / 255.0, rim.g() as f32 / 255.0, rim.b() as f32 / 255.0, p.rim_strength.clamp(0.0, 1.0)],
        ];
        let mut i = 0;
        let mut push = |v: [f32; 4]| {
            u[i..i + 4].copy_from_slice(&v);
            i += 4;
        };
        for row in rows {
            push(row);
        }
        for k in 0..MAX_COLORS {
            let lab = colors.get(k).map(|c| to_lab(*c)).unwrap_or([0.0; 3]);
            push([lab[0], lab[1], lab[2], 0.0]);
        }
        for k in 0..MAX_TRAIL {
            push(match self.trail.get(k) {
                Some(pt) => {
                    let f = 1.0 - pt.age / TRAIL_LIFE;
                    [pt.x, pt.y, f * f, 0.0]
                }
                None => [0.0; 4],
            });
        }
        for k in 0..MAX_CLICKS {
            push(match self.clicks.get(k) {
                Some(c) => {
                    let f = c.age / CLICK_LIFE;
                    let envelope = (c.age / 0.08).min(1.0) * (1.0 - f) * (1.0 - f);
                    [c.x, c.y, c.age, envelope]
                }
                None => [0.0; 4],
            });
        }
        u
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn to_lab(c: Color32) -> [f32; 3] {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(c.r()), lin(c.g()), lin(c.b()));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The face the atlas is drawn in: a monospaced system face keeps the grid
/// even; Redaction is the fallback.
fn atlas_font() -> &'static [u8] {
    static BYTES: once_cell::sync::Lazy<Vec<u8>> = once_cell::sync::Lazy::new(|| {
        ["/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Supplemental/Menlo.ttc", "/System/Library/Fonts/Menlo.ttc"]
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .unwrap_or_else(|| include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Redaction35-Regular.ttf")).to_vec())
    });
    &BYTES
}

/// Rasterise one glyph centred in an atlas cell at (`x0`, `y0`), calling
/// `put` with each covered pixel. False when the face has no such glyph.
fn draw_glyph(font: &ab_glyph::FontRef, ch: char, x0: f32, y0: f32, mut put: impl FnMut(i32, i32, f32)) -> bool {
    use ab_glyph::{Font, PxScale, ScaleFont};
    let id = font.glyph_id(ch);
    if id.0 == 0 {
        return ch == ' ';
    }
    let scale = PxScale::from(ATLAS_CELL_H as f32 * FONT_SCALE);
    let scaled = font.as_scaled(scale);
    let x = x0 + (ATLAS_CELL_W as f32 - scaled.h_advance(id)) / 2.0;
    let y = y0 + ATLAS_CELL_H as f32 / 2.0 + (scaled.ascent() + scaled.descent()) / 2.0 + 3.0;
    if let Some(outline) = font.outline_glyph(id.with_scale_and_position(scale, ab_glyph::point(x, y))) {
        let bounds = outline.px_bounds();
        outline.draw(|gx, gy, coverage| put(bounds.min.x as i32 + gx as i32, bounds.min.y as i32 + gy as i32, coverage));
    }
    true
}

/// The glyphs in atlas order: those the face can draw, dimmest first.
fn glyphs() -> &'static [char] {
    static LIST: once_cell::sync::Lazy<Vec<char>> = once_cell::sync::Lazy::new(|| {
        let font = ab_glyph::FontRef::try_from_slice(atlas_font()).ok();
        let mut seen: Vec<char> = Vec::new();
        let mut inked: Vec<(char, f32)> = Vec::new();
        for ch in CHARACTERS.chars().filter(|c| *c != '\n' && *c != '\r') {
            if seen.contains(&ch) {
                continue;
            }
            seen.push(ch);
            let mut ink = 0.0;
            let drawn = match &font {
                Some(font) => draw_glyph(font, ch, 0.0, 0.0, |_, _, c| ink += c),
                None => true,
            };
            if drawn {
                inked.push((ch, ink));
            }
        }
        inked.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut list: Vec<char> = inked.into_iter().map(|(c, _)| c).collect();
        if list.first() != Some(&' ') {
            list.retain(|c| *c != ' ');
            list.insert(0, ' ');
        }
        list
    });
    &LIST
}

/// The atlas grid: (columns, rows, count).
fn atlas_layout() -> (u32, u32, u32) {
    let count = glyphs().len().max(1) as u32;
    let columns = count.min(ATLAS_COLUMNS);
    (columns, count.div_ceil(columns), count)
}

/// Rasterise the glyphs into a single-channel atlas with its mip chain.
fn build_atlas() -> (u32, u32, Vec<Vec<u8>>) {
    let (columns, rows, _) = atlas_layout();
    let (w, h) = (ATLAS_CELL_W * columns, ATLAS_CELL_H * rows);
    let mut pixels = vec![0u8; (w * h) as usize];
    if let Ok(font) = ab_glyph::FontRef::try_from_slice(atlas_font()) {
        for (index, ch) in glyphs().iter().enumerate() {
            let x0 = ((index as u32 % columns) * ATLAS_CELL_W) as f32;
            let y0 = ((index as u32 / columns) * ATLAS_CELL_H) as f32;
            draw_glyph(&font, *ch, x0, y0, |px, py, coverage| {
                if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                    let i = (py as u32 * w + px as u32) as usize;
                    pixels[i] = pixels[i].max((coverage.clamp(0.0, 1.0) * 255.0) as u8);
                }
            });
        }
    }
    let mut levels = vec![pixels];
    let (mut lw, mut lh) = (w, h);
    while lw > 1 || lh > 1 {
        let (nw, nh) = ((lw / 2).max(1), (lh / 2).max(1));
        let prev = levels.last().unwrap();
        let mut next = vec![0u8; (nw * nh) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(lw - 1);
                    let sy = (y * 2 + dy).min(lh - 1);
                    sum += prev[(sy * lw + sx) as usize] as u32;
                }
                next[(y * nw + x) as usize] = (sum / 4) as u8;
            }
        }
        levels.push(next);
        lw = nw;
        lh = nh;
    }
    (w, h, levels)
}

/// GPU objects, created once and kept in egui-wgpu's callback resources.
///
/// Three passes a frame: the soft wash at quarter resolution, the light at
/// each character cell's centre (one texel per cell), then the composite,
/// which only reads those two and the glyph atlas. Working the light out per
/// pixel instead costs several times more and drops frames on retina screens.
struct Gpu {
    composite: wgpu::RenderPipeline,
    wash: wgpu::RenderPipeline,
    cells: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    field_group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    atlas_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    targets: Option<Targets>,
}

/// The offscreen results, recreated when the window or cell size changes.
struct Targets {
    wash_size: (u32, u32),
    cells_size: (u32, u32),
    wash: wgpu::TextureView,
    cell_color: wgpu::TextureView,
    cell_aux: wgpu::TextureView,
    group: wgpu::BindGroup,
}

const OFFSCREEN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

/// Create the pipelines and atlas. Call once with the app's render state.
pub fn install(render_state: &egui_wgpu::RenderState) {
    let device = &render_state.device;
    let queue = &render_state.queue;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("gradient-ascii"),
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let uniform_size = (UNIFORM_FLOATS * 4) as u64;
    let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gradient-ascii-uniforms"),
        size: uniform_size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let (aw, ah, levels) = build_atlas();
    let atlas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gradient-ascii-atlas"),
        size: wgpu::Extent3d { width: aw, height: ah, depth_or_array_layers: 1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut lw, mut lh) = (aw, ah);
    for (level, data) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &atlas, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
        lw = (lw / 2).max(1);
        lh = (lh / 2).max(1);
    }
    let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("gradient-ascii-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let uniform_entry = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: NonZeroU64::new(uniform_size) },
        count: None,
    };
    // The light passes read only the uniforms.
    let field_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("gradient-ascii-field-layout"), entries: &[uniform_entry] });
    let field_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("gradient-ascii-field-group"),
        layout: &field_layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
    });
    // The composite reads the atlas and the two offscreen results too.
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("gradient-ascii-layout"),
        entries: &[
            uniform_entry,
            texture_entry(1),
            wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            texture_entry(3),
            texture_entry(4),
            texture_entry(5),
        ],
    });

    let pipeline = |label: &str, layout: &wgpu::BindGroupLayout, entry: &str, targets: &[Option<wgpu::ColorTargetState>]| {
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[layout], push_constant_ranges: &[] });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some(entry), targets, compilation_options: Default::default() }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        })
    };
    let offscreen = Some(wgpu::ColorTargetState { format: OFFSCREEN, blend: None, write_mask: wgpu::ColorWrites::ALL });
    let wash = pipeline("gradient-ascii-wash", &field_layout, "fs_wash", &[offscreen.clone()]);
    let cells = pipeline("gradient-ascii-cells", &field_layout, "fs_cells", &[offscreen.clone(), offscreen]);
    let composite = pipeline(
        "gradient-ascii-composite",
        &layout,
        "fs_main",
        &[Some(wgpu::ColorTargetState { format: render_state.target_format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
    );

    render_state.renderer.write().callback_resources.insert(Gpu { composite, wash, cells, uniforms, field_group, layout, atlas_view, sampler, targets: None });
}

impl Gpu {
    fn ensure_targets(&mut self, device: &wgpu::Device, wash_size: (u32, u32), cells_size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.wash_size == wash_size && t.cells_size == cells_size) {
            return;
        }
        let make = |label: &str, (w, h): (u32, u32)| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OFFSCREEN,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let wash = make("gradient-ascii-wash-target", wash_size);
        let cell_color = make("gradient-ascii-cell-color", cells_size);
        let cell_aux = make("gradient-ascii-cell-aux", cells_size);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gradient-ascii-group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.atlas_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&wash) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&cell_color) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&cell_aux) },
            ],
        });
        self.targets = Some(Targets { wash_size, cells_size, wash, cell_color, cell_aux, group });
    }
}

struct Paint {
    uniforms: Box<[f32; UNIFORM_FLOATS]>,
    /// Quarter-resolution wash, and one texel per character cell.
    wash_size: (u32, u32),
    cells_size: (u32, u32),
}

fn attachment(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
    })
}

impl egui_wgpu::CallbackTrait for Paint {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = resources.get_mut::<Gpu>() else { return Vec::new() };
        let bytes: Vec<u8> = self.uniforms.iter().flat_map(|f| f.to_le_bytes()).collect();
        queue.write_buffer(&gpu.uniforms, 0, &bytes);
        gpu.ensure_targets(device, self.wash_size, self.cells_size);
        let targets = gpu.targets.as_ref().expect("targets were just made");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gradient-ascii-wash"),
                color_attachments: &[attachment(&targets.wash)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&gpu.wash);
            pass.set_bind_group(0, &gpu.field_group, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gradient-ascii-cells"),
                color_attachments: &[attachment(&targets.cell_color), attachment(&targets.cell_aux)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&gpu.cells);
            pass.set_bind_group(0, &gpu.field_group, &[]);
            pass.draw(0..3, 0..1);
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<Gpu>() else { return };
        let Some(targets) = gpu.targets.as_ref() else { return };
        pass.set_pipeline(&gpu.composite);
        pass.set_bind_group(0, &targets.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

const SHADER: &str = r#"
struct U {
  res: vec4<f32>,      // width px, height px, time, glyph time
  a: vec4<f32>,        // aspect, scale, softness, flow
  b: vec4<f32>,        // shape from, shape to, morph, colour count
  c: vec4<f32>,        // intro, frame, scramble radius, click effect
  d: vec4<f32>,        // cell w, cell h, offset x, offset y
  e: vec4<f32>,        // atlas columns, atlas rows, glyph count, density
  f: vec4<f32>,        // glyph opacity, flicker, depth of field, variation
  g: vec4<f32>,        // light, gradient opacity, glow, grain
  h: vec4<f32>,        // global scramble
  bg: vec4<f32>,
  rim: vec4<f32>,      // rim colour, strength
  ramp: array<vec4<f32>, 8>,
  trail: array<vec4<f32>, 16>,
  clicks: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
@group(0) @binding(3) var wash_tex: texture_2d<f32>;
@group(0) @binding(4) var cell_color_tex: texture_2d<f32>;
@group(0) @binding(5) var cell_aux_tex: texture_2d<f32>;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  var out: VOut;
  out.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
  out.uv = p;
  return out;
}

fn hash12(p: vec2<f32>) -> f32 {
  var q = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
  var q = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.103, 0.0973));
  q += dot(q, q.yzx + 33.33);
  return fract((q.xx + q.yz) * q.zy) * 2.0 - 1.0;
}

fn noise(p: vec2<f32>) -> f32 {
  let i = floor(p);
  let f = fract(p);
  let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let a = dot(hash22(i), f);
  let b = dot(hash22(i + vec2<f32>(1.0, 0.0)), f - vec2<f32>(1.0, 0.0));
  let c = dot(hash22(i + vec2<f32>(0.0, 1.0)), f - vec2<f32>(0.0, 1.0));
  let d = dot(hash22(i + vec2<f32>(1.0, 1.0)), f - vec2<f32>(1.0, 1.0));
  return 0.5 + 0.5 * mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
}

fn lab_to_rgb(lab: vec3<f32>) -> vec3<f32> {
  var l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
  var m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
  var s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
  l = l * l * l;
  m = m * m * m;
  s = s * s * s;
  return vec3<f32>(
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
  );
}

fn encode(c0: vec3<f32>) -> vec3<f32> {
  let c = clamp(c0, vec3<f32>(0.0), vec3<f32>(1.0));
  return mix(c * 12.92, 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, step(vec3<f32>(0.0031308), c));
}

// Each shape returns (rim, sky, blend, order).
fn horizon(p: vec2<f32>, time: f32) -> vec4<f32> {
  let span = 0.5 * max(u.a.x, 1.0);
  let x = p.x / span;
  let arch = -0.17 - 0.2 * x * x + 0.02 * sin(time * 0.6);
  let soft = mix(0.05, 0.22, u.a.z);
  let edge = p.y - arch;
  let rim = 0.38 * smoothstep(-soft, 0.42, edge);
  let sun = vec2<f32>(0.08 * sin(time * 0.31) * span, 0.58);
  let spread = length((p - sun) / vec2<f32>(0.95 * span, 0.75));
  let sky = mix(0.55, 1.0, smoothstep(0.2, 0.95, spread));
  return vec4<f32>(rim, sky, smoothstep(0.18, 0.62, edge), clamp(edge * 1.3, 0.0, 1.0));
}

fn pinch(p: vec2<f32>, time: f32) -> vec4<f32> {
  let span = 0.5 * max(u.a.x, 0.75);
  let x = p.x / span;
  let sway = 0.02 * sin(x * 1.7 + time * 0.55);
  let breathe = 1.0 + 0.06 * sin(time * 0.8);
  let width = (0.13 + 0.22 * x * x) * breathe * mix(0.85, 1.2, u.a.z);
  let y = abs(p.y - sway) / width;
  let t = exp(-pow(y, 2.2)) * (0.42 + 0.58 * exp(-x * x * 1.8));
  return vec4<f32>(t, t, 0.0, clamp(abs(p.y - sway) * 2.4 + abs(x) * 0.3, 0.0, 1.0));
}

fn rise(p: vec2<f32>, time: f32) -> vec4<f32> {
  let wide = max(u.a.x, 0.9);
  // The glow sways about the centre, to either side in turn: a 14-second
  // cycle (time runs at half speed), so it reaches both sides within a few
  // seconds instead of only drifting right for the first fourteen.
  let center = vec2<f32>(0.05 * sin(time * 0.9) * wide, -0.7);
  let radius = vec2<f32>(0.82 * wide, 0.64 * (1.0 + 0.04 * sin(time * 0.8)));
  let d = length((p - center) / radius);
  let soft = mix(0.6, 1.15, u.a.z);
  let t = clamp(pow(clamp(1.0 - d, 0.0, 1.0), soft) * 1.35, 0.0, 1.0);
  return vec4<f32>(t, t, 0.0, clamp((d - 0.2) * 1.3, 0.0, 1.0));
}

fn eclipse(p: vec2<f32>, time: f32) -> vec4<f32> {
  let fit = min(1.0, u.a.x * 1.25);
  let r = 0.23 * fit * (1.0 + 0.015 * sin(time * 0.9));
  let angle = atan2(p.y, p.x);
  let rays = noise(vec2<f32>(cos(angle), sin(angle)) * 2.2 + time * 0.08) * 0.8 + 0.6;
  let d = length(p) - r;
  let reach = mix(0.07, 0.15, u.a.z) * rays * fit;
  let t = smoothstep(-0.006, 0.006 + 0.02 * u.a.z, d) * exp(-max(d, 0.0) / reach);
  return vec4<f32>(t, t, 0.0, clamp(d * 2.0, 0.0, 1.0));
}

fn shape_at(kind: i32, q: vec2<f32>, time: f32) -> vec4<f32> {
  if (kind == 0) { return horizon(q, time); }
  if (kind == 1) { return pinch(q, time); }
  if (kind == 2) { return rise(q, time); }
  return eclipse(q, time);
}

fn tone(t: f32) -> vec4<f32> {
  let count = i32(u.b.w);
  let x = smoothstep(0.3, 1.0, t) * f32(count - 1);
  let index = min(i32(floor(x)), count - 1);
  let next = min(index + 1, count - 1);
  return vec4<f32>(mix(u.ramp[index].xyz, u.ramp[next].xyz, fract(x)), smoothstep(0.0, 0.38, t));
}

// One shape, sampled through the drifting warp: (rim, sky, blend, order).
fn shade(kind: i32, p: vec2<f32>, warp: vec2<f32>, time: f32) -> vec4<f32> {
  var amount = 0.18;
  if (kind == 3) { amount = 0.04; }
  let q = p / u.a.y + warp * u.a.w * amount;
  return shape_at(kind, q, time);
}

struct Field {
  color: vec4<f32>,
  reveal: f32,
  scramble: f32,
};

fn field(uv: vec2<f32>, with_pointer: bool) -> Field {
  let p = (uv - 0.5) * vec2<f32>(u.a.x, 1.0);
  let time = u.res.z;
  let seed = vec2<f32>(u.f.w * 3.17, u.f.w * 1.91);
  let q0 = p / u.a.y;
  let warp = vec2<f32>(
    noise(q0 * 1.6 + seed + vec2<f32>(0.0, time * 0.3)),
    noise(q0 * 1.6 + seed.yx + vec2<f32>(4.3, -time * 0.24))
  ) - 0.5;

  let morph = u.b.z;
  let sa = shade(i32(u.b.x), p, warp, time);
  var sb = sa;
  if (morph > 0.0 && u.b.x != u.b.y) {
    sb = shade(i32(u.b.y), p, warp, time);
  }
  let order = mix(sa.w, sb.w, morph);
  var reveal = clamp((u.c.x * 1.45 - order) / 0.45, 0.0, 1.0);
  reveal = reveal * reveal * (3.0 - 2.0 * reveal);

  let ta = clamp(sa.xy * mix(0.7, 1.0, reveal), vec2<f32>(0.0), vec2<f32>(1.0));
  let tb = clamp(sb.xy * mix(0.7, 1.0, reveal), vec2<f32>(0.0), vec2<f32>(1.0));
  let ma = mix(tone(ta.x), tone(ta.y), sa.z);
  let mb = mix(tone(tb.x), tone(tb.y), sb.z);
  let mixed = mix(ma, mb, morph);
  var color = encode(lab_to_rgb(mixed.rgb));
  var alpha = mixed.a * reveal;

  // The warm rim: a thin line at the edge of the glow, a little stronger on
  // the left, like the home wallpaper's blade.
  if (u.rim.w > 0.0) {
    let edge = mix(ta.x, tb.x, morph);
    let side = 0.6 + 0.4 * smoothstep(0.6, -0.6, p.x / max(u.a.x, 1.0));
    let w = u.rim.w * exp(-pow((edge - 0.3) / 0.075, 2.0)) * side * reveal;
    color = mix(color, u.rim.rgb, w);
    alpha = max(alpha, w * 0.9);
  }

  var scramble = u.h.x;
  if (with_pointer) {
    let radius = u.c.z;
    for (var i = 0; i < 16; i++) {
      let point = u.trail[i];
      if (point.z <= 0.0) { continue; }
      let d = p - point.xy;
      scramble = max(scramble, point.z * exp(-dot(d, d) / (radius * radius)));
    }
    let effect = i32(u.c.w);
    for (var i = 0; i < 4; i++) {
      let c = u.clicks[i];
      if (c.w <= 0.0) { continue; }
      let d = length(p - c.xy);
      if (effect == 1) {
        scramble = max(scramble, exp(-pow((d - c.z * 0.75) / 0.06, 2.0)) * c.w);
      } else if (effect == 2) {
        let size = 0.08 + 0.22 * (1.0 - exp(-c.z * 5.0));
        scramble = max(scramble, (1.0 - smoothstep(size * 0.6, size, d)) * c.w);
      }
    }
  }
  var out: Field;
  out.color = vec4<f32>(color * alpha, alpha);
  out.reveal = reveal;
  out.scramble = scramble;
  return out;
}

// Pass 1: the soft wash, at quarter resolution.
@fragment
fn fs_wash(in: VOut) -> @location(0) vec4<f32> {
  return field(in.uv, false).color;
}

struct CellOut {
  @location(0) color: vec4<f32>,
  @location(1) aux: vec4<f32>,
};

// Pass 2: the light at each character cell's centre, one texel per cell.
@fragment
fn fs_cells(in: VOut) -> CellOut {
  let cell = floor(in.pos.xy);
  let uv = clamp(((cell + 0.5) * u.d.xy + u.d.zw) / u.res.xy, vec2<f32>(0.0), vec2<f32>(1.0));
  let f = field(uv, true);
  var out: CellOut;
  out.color = f.color;
  out.aux = vec4<f32>(f.reveal, f.scramble, 0.0, 1.0);
  return out;
}

fn sample_glyph(index: f32, local: vec2<f32>, gx: vec2<f32>, gy: vec2<f32>, soft: f32) -> f32 {
  let grid = u.e.xy;
  let column = index - grid.x * floor(index / grid.x);
  let row = floor(index / grid.x);
  let atlas_uv = vec2<f32>((column + local.x) / grid.x, (row + 1.0 - local.y) / grid.y);
  let scale = exp2(soft);
  return textureSampleGrad(atlas, atlas_sampler, atlas_uv, gx * scale, gy * scale).r;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
  let res = u.res.xy;
  let px = in.uv * res;
  let cell_size = u.d.xy;
  let offset = u.d.zw;
  let coord = (px - offset) / cell_size;
  let continuous = coord / u.e.xy;
  let gx = dpdx(continuous);
  let gy = dpdy(continuous);
  let cell = floor(coord);
  let local = coord - cell;
  let light = u.g.x;
  let frame = u.c.y;

  // The wash, read back from pass 1 (render targets run top-down).
  let wash = textureSampleLevel(wash_tex, atlas_sampler, vec2<f32>(in.uv.x, 1.0 - in.uv.y), 0.0);
  let dither = (hash12(px + frame * 13.7) - 0.5) / 255.0;
  let base = clamp(wash + vec4<f32>(dither), vec4<f32>(0.0), vec4<f32>(1.0)) * u.g.y;

  // The character for this cell, from the light at its centre (pass 2).
  let dims = vec2<i32>(textureDimensions(cell_color_tex));
  let texel = clamp(vec2<i32>(cell), vec2<i32>(0), dims - 1);
  let f = textureLoad(cell_color_tex, texel, 0);
  let aux = textureLoad(cell_aux_tex, texel, 0);
  let visible_dark = f.rgb;
  let visible_light = f.rgb + (1.0 - f.a);
  let luma_dark = dot(visible_dark, vec3<f32>(0.2126, 0.7152, 0.0722));
  let luma_light = dot(visible_light, vec3<f32>(0.2126, 0.7152, 0.0722));
  let value = mix(luma_dark, clamp((1.0 - luma_light) * 1.5, 0.0, 1.0), light);

  let seed = u.f.w;
  let count = u.e.z;
  let pick = hash12(cell + seed * 7.31);
  let level = hash12(cell * 1.73 + 4.1 + seed);
  let glyph_time = u.res.w;
  let tick = floor(glyph_time * 9.0 + level * 9.0);
  let wobble = (hash12(cell * 2.31 + tick * 17.7) - 0.5) * u.f.y * 0.4 + (level - 0.5) * 0.1;
  let tone_v = clamp(pow(value, 0.75) + wobble, 0.0, 1.0);
  var index = floor(tone_v * (count - 1.0) + 0.5);
  let decode = max(aux.g, 1.0 - aux.r);
  if (decode > 0.02) {
    let fr = floor(glyph_time * 20.0);
    if (hash12(cell * 3.7 + fr * 5.3) < decode * 1.25) {
      index = 1.0 + floor(hash12(cell + fr * 1.37) * (count - 1.0));
    }
  }
  let present = step(pick, u.e.w * mix(1.0, 0.3 + tone_v * 1.1, 0.55));
  let cutoff = smoothstep(0.03, 0.1, value);
  let focus = step(hash12(cell * 0.71 + 9.2 + seed), u.f.z);
  let coverage = sample_glyph(index, local, gx, gy, focus * 1.2);
  let blurred = sample_glyph(index, local, gx, gy, 2.6);
  let weight = u.f.x * present * cutoff * mix(1.0, 0.35 + 0.65 * level, 0.55) * (1.0 - focus * 0.5);
  let alpha = weight * coverage;
  let halo_alpha = weight * blurred;

  let tint_dark = visible_dark * 0.55 + vec3<f32>(0.03) * f.a;
  let glyph_dark = vec4<f32>(tint_dark * alpha, 0.6 * f.a * alpha);
  let halo_dark = vec4<f32>(tint_dark * halo_alpha, 0.6 * f.a * halo_alpha);
  let ink = visible_light * 0.8;
  let glyph_light = vec4<f32>(ink * alpha, alpha);
  let halo_light = vec4<f32>(ink * halo_alpha, halo_alpha);

  let glow = u.g.z;
  let dark = base + glyph_dark + halo_dark * glow * 2.0;
  var paper = glyph_light + base * (1.0 - glyph_light.a);
  paper += halo_light * glow * 1.2 * (1.0 - paper.a);
  var color = mix(dark, paper, light);

  let grain = (hash12(px + frame * vec2<f32>(17.0, 59.0)) + hash12(px * 1.31 + frame * 7.0) - 1.0) * u.g.w;
  let body = clamp(color.a, 0.0, 1.0);
  color = vec4<f32>(color.rgb + grain * (0.25 + body) * 0.5, clamp(color.a, 0.0, 1.0));
  color = vec4<f32>(clamp(color.rgb, vec3<f32>(0.0), vec3<f32>(color.a)), color.a);

  // Over the background, opaque.
  return vec4<f32>(color.rgb + u.bg.rgb * (1.0 - color.a), 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniforms_fill_the_buffer_exactly() {
        let state = GradientAscii::new(Shape::Horizon, true);
        let u = state.uniforms(&Params::default(), Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0)), 2.0);
        assert_eq!(u.len(), UNIFORM_FLOATS);
        assert_eq!(u[0], 1600.0);
        assert_eq!(u[11], 4.0, "colour count");
    }

    #[test]
    fn atlas_has_a_full_mip_chain() {
        let (w, h, levels) = build_atlas();
        let (columns, rows, count) = atlas_layout();
        assert_eq!((w, h), (columns * 60, rows * 100));
        assert!(count >= 16, "most of the symbols are drawable ({count})");
        assert_eq!(glyphs()[0], ' ', "space is the dimmest");
        assert_eq!(levels.last().unwrap().len(), 1);
        // Something was drawn for the visible characters.
        assert!(levels[0].iter().any(|v| *v > 128));
    }

    #[test]
    fn white_is_oklab_one() {
        let lab = to_lab(Color32::WHITE);
        assert!((lab[0] - 1.0).abs() < 1e-3 && lab[1].abs() < 1e-3 && lab[2].abs() < 1e-3);
    }

    #[test]
    fn shader_parses() {
        // naga is what wgpu validates with; a parse failure would only show at runtime.
        let module = naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        validator.validate(&module).expect("WGSL validates");
    }
}
