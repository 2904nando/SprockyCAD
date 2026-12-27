//! The 3D view: an orbit camera and a small GPU renderer.
//!
//! The scene is drawn into an off-screen texture (4x anti-aliased, with its
//! own depth buffer) and shown as an image. It is only redrawn when something
//! changed, so an idle window does no GPU work.

use eframe::egui::{self, Pos2, Rect};
use eframe::egui_wgpu;
use eframe::wgpu;
use glam::{Mat4, Quat, Vec3, Vec4};
use sprocky_core::RenderMesh;

// ---------------------------------------------------------------------------
// Camera

#[derive(Clone)]
pub struct Camera {
    pub target: Vec3,
    /// Camera-to-world rotation: +X is screen right, +Y screen up, +Z toward the viewer.
    pub rotation: Quat,
    pub distance: f32,
    pub orthographic: bool,
    /// A sphere around everything drawn, so the depth range can hug the scene
    /// (a tight range keeps hidden edges hidden).
    pub scene: (Vec3, f32),
    animation: Option<Animation>,
}

#[derive(Clone)]
struct Animation {
    from: (Vec3, Quat, f32),
    to: (Vec3, Quat, f32),
    start: f64,
}

const FOV: f32 = 0.6; // radians, about 35 degrees
const ANIMATION_SECONDS: f64 = 0.22;

pub fn iso_rotation() -> Quat {
    Quat::from_rotation_y(45f32.to_radians()) * Quat::from_rotation_x(-35.264f32.to_radians())
}

impl Default for Camera {
    fn default() -> Self {
        Self { target: Vec3::ZERO, rotation: iso_rotation(), distance: 200.0, orthographic: true, scene: (Vec3::ZERO, 100.0), animation: None }
    }
}

impl Camera {
    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::X
    }
    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::Y
    }
    pub fn back(&self) -> Vec3 {
        self.rotation * Vec3::Z
    }
    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.distance
    }
    /// Half the height of the view at the target, in model units.
    pub fn half_height(&self) -> f32 {
        self.distance * (FOV / 2.0).tan()
    }
    pub fn view(&self) -> Mat4 {
        let (r, u, b, e) = (self.right(), self.up(), self.back(), self.eye());
        Mat4::from_cols(Vec4::new(r.x, u.x, b.x, 0.0), Vec4::new(r.y, u.y, b.y, 0.0), Vec4::new(r.z, u.z, b.z, 0.0), Vec4::new(-r.dot(e), -u.dot(e), -b.dot(e), 1.0))
    }
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        // Depth of the scene's centre in front of the eye, and how far it extends either way.
        let depth = (self.eye() - self.scene.0).dot(self.back());
        let reach = self.scene.1 * 1.6 + 1.0;
        let proj = if self.orthographic {
            let h = self.half_height();
            let (near, far) = (depth - reach, depth + reach);
            Mat4::from_cols(Vec4::new(1.0 / (h * aspect), 0.0, 0.0, 0.0), Vec4::new(0.0, 1.0 / h, 0.0, 0.0), Vec4::new(0.0, 0.0, -1.0 / (far - near), 0.0), Vec4::new(0.0, 0.0, -near / (far - near), 1.0))
        } else {
            let near = (depth - reach).max(self.distance * 0.02).max(0.01);
            let (far, f) = ((depth + reach).max(near * 2.0), 1.0 / (FOV / 2.0).tan());
            Mat4::from_cols(Vec4::new(f / aspect, 0.0, 0.0, 0.0), Vec4::new(0.0, f, 0.0, 0.0), Vec4::new(0.0, 0.0, far / (near - far), -1.0), Vec4::new(0.0, 0.0, near * far / (near - far), 0.0))
        };
        proj * self.view()
    }

    /// Model units per screen point at the target.
    pub fn units_per_point(&self, rect: Rect) -> f32 {
        2.0 * self.half_height() / rect.height().max(1.0)
    }

    pub fn orbit(&mut self, delta: egui::Vec2) {
        self.animation = None;
        let (yaw, pitch) = (-delta.x * 0.008, -delta.y * 0.008);
        self.rotation = (Quat::from_rotation_y(yaw) * self.rotation * Quat::from_rotation_x(pitch)).normalize();
    }
    pub fn pan(&mut self, delta: egui::Vec2, rect: Rect) {
        self.animation = None;
        let k = self.units_per_point(rect);
        self.target += (-self.right() * delta.x + self.up() * delta.y) * k;
    }
    /// Zoom by `factor` (>1 zooms in), keeping the model point under `anchor` still.
    pub fn zoom(&mut self, factor: f32, anchor: Option<Pos2>, rect: Rect) {
        self.animation = None;
        let factor = factor.clamp(0.2, 5.0);
        if let Some(p) = anchor {
            let k = self.units_per_point(rect);
            let offset = (self.right() * (p.x - rect.center().x) - self.up() * (p.y - rect.center().y)) * k;
            self.target += offset * (1.0 - 1.0 / factor);
        }
        self.distance = (self.distance / factor).clamp(0.01, 1.0e7);
    }

    /// Glide to a new orientation, keeping what is in view.
    pub fn look(&mut self, rotation: Quat, now: f64) {
        self.animate((self.target, rotation, self.distance), now);
    }
    /// Glide so a sphere of `radius` around `center` fills the view.
    pub fn frame(&mut self, center: Vec3, radius: f32, rotation: Option<Quat>, now: f64) {
        let distance = (radius.max(1.0) * 1.25) / (FOV / 2.0).tan();
        self.animate((center, rotation.unwrap_or(self.rotation), distance), now);
    }
    fn animate(&mut self, to: (Vec3, Quat, f32), now: f64) {
        self.animation = Some(Animation { from: (self.target, self.rotation, self.distance), to, start: now });
    }
    /// Jump straight to the end of any glide (used for screenshots and tests).
    pub fn finish_animation(&mut self) {
        if let Some(a) = self.animation.take() {
            (self.target, self.rotation, self.distance) = a.to;
        }
    }
    /// Advance a glide. Returns true while still moving.
    pub fn tick(&mut self, now: f64) -> bool {
        let Some(a) = &self.animation else { return false };
        let t = (((now - a.start) / ANIMATION_SECONDS) as f32).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3); // ease out
        self.target = a.from.0.lerp(a.to.0, e);
        self.rotation = a.from.1.slerp(a.to.1, e).normalize();
        self.distance = a.from.2 + (a.to.2 - a.from.2) * e;
        if t >= 1.0 {
            self.animation = None;
        }
        true
    }

    /// Where a model point lands on screen, if it is in front of the camera.
    pub fn project(&self, p: Vec3, rect: Rect) -> Option<Pos2> {
        let clip = self.view_proj(rect.width() / rect.height().max(1.0)) * Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= 1e-6 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(Pos2::new(rect.center().x + ndc.x * rect.width() / 2.0, rect.center().y - ndc.y * rect.height() / 2.0))
    }
    /// The line of sight through a screen position: a point on it and its direction.
    pub fn ray(&self, pos: Pos2, rect: Rect) -> (Vec3, Vec3) {
        let x = (pos.x - rect.center().x) / (rect.height() / 2.0);
        let y = -(pos.y - rect.center().y) / (rect.height() / 2.0);
        let h = self.half_height();
        if self.orthographic {
            (self.eye() + self.right() * (x * h) + self.up() * (y * h), -self.back())
        } else {
            let t = (FOV / 2.0).tan();
            (self.eye(), (-self.back() + self.right() * (x * t) + self.up() * (y * t)).normalize())
        }
    }
}

// ---------------------------------------------------------------------------
// Renderer

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    /// width, height, edge width in pixels, edge opacity
    viewport: [f32; 4],
    base_color: [f32; 4],
    /// x: face under the pointer, y: selected face (-1 for none)
    highlight: [f32; 4],
    hover_color: [f32; 4],
    select_color: [f32; 4],
    /// The colour of body edges where faces are drawn as paper; alpha 0 leaves them as they are.
    wire: [f32; 4],
    /// A section plane: what lies where `dot(xyz, position) + w > 0` is not drawn.
    clip: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshVertex {
    position: [f32; 3],
    normal: [f32; 3],
    /// Which face the triangle belongs to, for highlighting.
    face: f32,
    /// Under review: 1 where material was added, 2 where it was cut away, else 0.
    change: f32,
}

/// One corner of the quad that a line segment is widened into.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex {
    a: [f32; 3],
    b: [f32; 3],
    /// x: which side of the line (-1 or 1); y: which end (0 = a, 1 = b)
    corner: [f32; 2],
    color: [f32; 4],
    /// How far along its edge each end is, in model units: lets hidden edges be dashed evenly.
    along: [f32; 2],
    /// For the outline of a curved face: the directions the surface faces on either side of this line.
    /// The line shows only where one side faces the viewer and the other faces away. Zero for a real edge.
    side_a: [f32; 3],
    side_b: [f32; 3],
}

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    viewport: vec4<f32>,
    base_color: vec4<f32>,
    highlight: vec4<f32>,
    hover_color: vec4<f32>,
    select_color: vec4<f32>,
    wire: vec4<f32>,
    clip: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct MeshOut {
    @builtin(position) position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) @interpolate(flat) face: f32,
    @location(2) @interpolate(flat) change: f32,
    @location(3) world: vec3<f32>,
};

@vertex
fn vs_mesh(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) face: f32, @location(3) change: f32) -> MeshOut {
    var out: MeshOut;
    out.position = u.view_proj * vec4<f32>(position, 1.0);
    out.normal = (u.view * vec4<f32>(normal, 0.0)).xyz;
    out.face = face;
    out.change = change;
    out.world = position;
    return out;
}

@fragment
fn fs_mesh(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let cutting = dot(u.clip.xyz, u.clip.xyz) > 0.25;
    if (cutting && dot(u.clip.xyz, in.world) + u.clip.w > 0.0) { discard; }
    if (cutting && !front) {
        // Seen through the cut: the inside of the material, in one flat colour so it reads as a cut face.
        return vec4<f32>(mix(u.base_color.rgb, vec3<f32>(0.90, 0.47, 0.30), 0.62), 1.0);
    }
    var n = normalize(in.normal);
    if (!front) { n = -n; }
    // A key light from the upper left plus a headlight, so no face ever goes black.
    let key = normalize(vec3<f32>(-0.35, 0.55, 0.75));
    let shade = 0.52 * max(dot(n, key), 0.0) + 0.30 * max(n.z, 0.0) + 0.30;
    var color = u.base_color.rgb;
    // Changes waiting for review: green where material was added, red where it was cut away.
    if (in.change > 2.5) {
        // In an assembly each part has a colour of its own, to tell them apart.
        var tints = array<vec3<f32>, 8>(vec3<f32>(0.36, 0.55, 0.86), vec3<f32>(0.93, 0.56, 0.22), vec3<f32>(0.33, 0.70, 0.42), vec3<f32>(0.84, 0.33, 0.33), vec3<f32>(0.62, 0.45, 0.80), vec3<f32>(0.25, 0.71, 0.74), vec3<f32>(0.85, 0.75, 0.25), vec3<f32>(0.60, 0.60, 0.64));
        color = mix(color, tints[i32(in.change - 2.5) % 8], 0.40);
    } else if (in.change > 1.5) {
        color = mix(color, vec3<f32>(0.93, 0.33, 0.30), 0.62);
    } else if (in.change > 0.5) {
        color = mix(color, vec3<f32>(0.22, 0.74, 0.45), 0.58);
    }
    if (abs(in.face - u.highlight.y) < 0.5) {
        color = mix(color, u.select_color.rgb, u.select_color.a);
    } else if (abs(in.face - u.highlight.x) < 0.5) {
        color = mix(color, u.hover_color.rgb, u.hover_color.a);
    }
    if (u.highlight.z > 0.5) {
        // Hidden-line view: a face is paper, tinted only where it is pointed at or selected.
        return vec4<f32>(color, 1.0);
    }
    return vec4<f32>(color * shade, 1.0);
}

struct LineOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) along: f32,
    @location(2) world: vec3<f32>,
};

@vertex
fn vs_line(@location(0) a: vec3<f32>, @location(1) b: vec3<f32>, @location(2) corner: vec2<f32>, @location(3) color: vec4<f32>, @location(4) along: vec2<f32>, @location(5) side_a: vec3<f32>, @location(6) side_b: vec3<f32>) -> LineOut {
    let ca = u.view_proj * vec4<f32>(a, 1.0);
    let cb = u.view_proj * vec4<f32>(b, 1.0);
    let half = u.viewport.xy * 0.5;
    let sa = ca.xy / ca.w * half;
    let sb = cb.xy / cb.w * half;
    var dir = sb - sa;
    let len = length(dir);
    if (len < 0.00001) { dir = vec2<f32>(1.0, 0.0); } else { dir = dir / len; }
    let normal = vec2<f32>(-dir.y, dir.x);
    let c = mix(ca, cb, corner.y);
    let offset = normal * corner.x * u.viewport.z * 0.5;
    var out: LineOut;
    // Pull edges slightly toward the viewer so they sit on top of their faces.
    out.position = vec4<f32>(c.xy + offset / half * c.w, c.z - 0.0006 * c.w, c.w);
    out.color = color;
    out.along = mix(along.x, along.y, corner.y);
    out.world = mix(a, b, corner.y);
    if (dot(side_a, side_a) > 0.25) {
        // The outline of a curved face runs where the surface turns away from the eye:
        // one side of this line faces the viewer and the other does not.
        let mid = (u.view * vec4<f32>((a + b) * 0.5, 1.0)).xyz;
        // Looking straight down -z without perspective; from the eye at the origin with it.
        var to_eye = vec3<f32>(0.0, 0.0, 1.0);
        if (u.wire.a > 1.5) { to_eye = normalize(-mid); }
        let fa = dot((u.view * vec4<f32>(side_a, 0.0)).xyz, to_eye);
        let fb = dot((u.view * vec4<f32>(side_b, 0.0)).xyz, to_eye);
        if (fa * fb > 0.0) {
            // Both sides face the same way: not on the outline. Put it where nothing is drawn.
            out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        }
    }
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    if (dot(u.clip.xyz, u.clip.xyz) > 0.25 && dot(u.clip.xyz, in.world) + u.clip.w > 0.0) { discard; }
    return vec4<f32>(edge_colour(in.color.rgb), in.color.a * u.viewport.w);
}

// Body edges are a neutral grey chosen to sit on shaded faces. On paper-coloured faces they take the wire colour, or they vanish on a dark background.
fn edge_colour(rgb: vec3<f32>) -> vec3<f32> {
    if (fract(u.wire.a * 0.5) > 0.25 && abs(rgb.r - rgb.g) < 0.04 && abs(rgb.g - rgb.b) < 0.06) { return u.wire.rgb; }
    return rgb;
}

// Edges behind the part: dashed and lighter. highlight.w is model units per pixel.
@fragment
fn fs_line_hidden(in: LineOut) -> @location(0) vec4<f32> {
    let period = max(u.highlight.w, 0.000001) * 11.0;
    if (fract(in.along / period) > 0.55) { discard; }
    if (dot(u.clip.xyz, u.clip.xyz) > 0.25 && dot(u.clip.xyz, in.world) + u.clip.w > 0.0) { discard; }
    return vec4<f32>(edge_colour(in.color.rgb), in.color.a * u.viewport.w * 0.6);
}
"#;

/// A theme colour as the shader wants it: rgb scaled so shading lands near the colour, and how strongly to mix it in.
fn tint(c: egui::Color32, strength: f32) -> [f32; 4] {
    // Lifted toward white so a tinted face stays light enough to read edges and sketches on.
    let lift = |v: u8| (v as f32 / 255.0) * 0.6 + 0.5;
    [lift(c.r()), lift(c.g()), lift(c.b()), strength]
}

/// How the body is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Display {
    /// Shaded faces with their edges drawn over them.
    ShadedEdges,
    /// Shaded faces only.
    Shaded,
    /// Edges only, with the ones behind the part hidden.
    HiddenRemoved,
    /// Edges only: those in view drawn solid, those behind the part dashed.
    Wireframe,
}

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

struct Targets {
    size: [u32; 2],
    resolved: wgpu::TextureView,
    multisampled: wgpu::TextureView,
    depth: wgpu::TextureView,
}

pub struct SceneRenderer {
    mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    /// Draws only the parts of edges that are behind a face.
    hidden_pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    mesh_bind: wgpu::BindGroup,
    line_bind: wgpu::BindGroup,
    hidden_bind: wgpu::BindGroup,
    targets: Option<Targets>,
    texture_id: Option<egui::TextureId>,
    mesh: Option<(wgpu::Buffer, u32)>,
    edges: Option<(wgpu::Buffer, u32)>,
    /// Centre and radius of a sphere around the body, for "zoom to fit".
    pub bounds: Option<(Vec3, f32)>,
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let depth = |write: bool, bias: i32| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState { constant: bias, slope_scale: if bias != 0 { 1.5 } else { 0.0 }, clamp: 0.0 },
            })
        };
        let multisample = wgpu::MultisampleState { count: SAMPLES, mask: !0, alpha_to_coverage_enabled: false };
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<MeshVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Float32],
        };
        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Float32x2, 5 => Float32x3, 6 => Float32x3],
        };
        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_mesh"), buffers: &[Some(mesh_layout)], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            // Faces are pushed back a little so edges and sketches drawn on them win.
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: depth(true, 2),
            multisample,
            multiview_mask: None,
            cache: None,
        });
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lines"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_line"), buffers: &[Some(line_layout.clone())], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: depth(false, 0),
            multisample,
            multiview_mask: None,
            cache: None,
        });
        let hidden_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hidden lines"),
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_line"), buffers: &[Some(line_layout)], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line_hidden"),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            // The reverse of the usual test: draw where something nearer is already there.
            depth_stencil: depth(false, 0).map(|d| wgpu::DepthStencilState { depth_compare: Some(wgpu::CompareFunction::Greater), ..d }),
            multisample,
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = |pipeline: &wgpu::RenderPipeline| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
            })
        };
        let (mesh_bind, line_bind, hidden_bind) = (bind(&mesh_pipeline), bind(&line_pipeline), bind(&hidden_pipeline));
        Self { mesh_pipeline, line_pipeline, hidden_pipeline, hidden_bind, uniforms, mesh_bind, line_bind, targets: None, texture_id: None, mesh: None, edges: None, bounds: None }
    }

    /// Replace the body being shown (or clear it).
    /// `faces` gives a face number for each triangle.
    pub fn set_mesh(&mut self, device: &wgpu::Device, mesh: Option<&RenderMesh>, faces: &[u32], changes: &[u8]) {
        use wgpu::util::DeviceExt;
        self.mesh = None;
        self.edges = None;
        self.bounds = None;
        let Some(mesh) = mesh.filter(|m| !m.indices.is_empty()) else { return };

        // One vertex per triangle corner, so each triangle can carry its own face number.
        let vertices: Vec<MeshVertex> = mesh
            .indices
            .iter()
            .enumerate()
            .map(|(k, i)| MeshVertex { position: mesh.positions[*i as usize], normal: mesh.normals[*i as usize], face: faces.get(k / 3).map_or(-2.0, |f| *f as f32), change: changes.get(k / 3).map_or(0.0, |c| *c as f32) })
            .collect();
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("mesh vertices"), contents: bytemuck::cast_slice(&vertices), usage: wgpu::BufferUsages::VERTEX });
        self.mesh = Some((vertex_buffer, vertices.len() as u32));

        let mut lines = Vec::with_capacity(mesh.edges.len() * 3);
        let (mut run, mut last_edge) = (0.0f32, None);
        for (k, pair) in mesh.edges.chunks_exact(2).enumerate() {
            // Length is counted along each edge of the body, starting again at the next edge.
            let edge = mesh.edge_ids.get(k).copied();
            if edge != last_edge {
                (run, last_edge) = (0.0, edge);
            }
            let end = run + Vec3::from(pair[0]).distance(Vec3::from(pair[1]));
            for corner in [[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]] {
                lines.push(LineVertex { a: pair[0], b: pair[1], corner, color: crate::theme::edge(), along: [run, end], side_a: [0.0; 3], side_b: [0.0; 3] });
            }
            run = end;
        }
        // Where a curved face could show an outline: every line between two of its triangles that do not lie flat together.
        for (a, b, side_a, side_b) in crate::outline::candidates(mesh) {
            // Counted from a fixed point along the line's own direction, so the dashes of neighbouring pieces join up.
            let along = (b - a).normalize_or_zero();
            let reach = [a.dot(along), b.dot(along)];
            for corner in [[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]] {
                lines.push(LineVertex { a: a.to_array(), b: b.to_array(), corner, color: crate::theme::edge(), along: reach, side_a: side_a.to_array(), side_b: side_b.to_array() });
            }
        }
        if !lines.is_empty() {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("edges"), contents: bytemuck::cast_slice(&lines), usage: wgpu::BufferUsages::VERTEX });
            self.edges = Some((buffer, lines.len() as u32));
        }

        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for p in &mesh.positions {
            lo = lo.min(Vec3::from(*p));
            hi = hi.max(Vec3::from(*p));
        }
        self.bounds = Some(((lo + hi) / 2.0, (hi - lo).length() / 2.0));
    }

    fn ensure_targets(&mut self, render: &egui_wgpu::RenderState, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let device = &render.device;
        let texture = |label, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let resolved = texture("scene", COLOR_FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING);
        let multisampled = texture("scene msaa", COLOR_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = texture("scene depth", DEPTH_FORMAT, SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let mut renderer = render.renderer.write();
        match self.texture_id {
            Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, &resolved, wgpu::FilterMode::Linear, id),
            None => self.texture_id = Some(renderer.register_native_texture(device, &resolved, wgpu::FilterMode::Linear)),
        }
        self.targets = Some(Targets { size, resolved, multisampled, depth });
    }

    /// The last image drawn, if any.
    pub fn texture(&self) -> Option<egui::TextureId> {
        self.targets.as_ref().and(self.texture_id)
    }

    /// Draw the scene. Returns the image to show.
    /// `presence` fades the body toward the background (1 = normal); sketch mode
    /// uses it so the sketch reads clearly on top.
    /// `faces` are the face under the pointer and the selected face, to tint.
    pub fn render(&mut self, render: &egui_wgpu::RenderState, camera: &Camera, size: [u32; 2], pixels_per_point: f32, presence: f32, faces: [Option<u32>; 2], display: Display, section: Option<(Vec3, Vec3)>) -> egui::TextureId {
        let size = [size[0].max(1), size[1].max(1)];
        self.ensure_targets(render, size);
        let targets = self.targets.as_ref().expect("targets were just created");

        let aspect = size[0] as f32 / size[1] as f32;
        let uniforms = Uniforms {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            view: camera.view().to_cols_array_2d(),
            // Body edges fade with the body, so they are not mistaken for sketch lines.
            viewport: [size[0] as f32, size[1] as f32, 1.4 * pixels_per_point, if presence < 1.0 { 0.45 } else { 1.0 }],
            base_color: [0.0; 4],
            // z: draw faces flat in the background colour, so they only hide what is behind them.
            highlight: [faces[0].map_or(-1.0, |f| f as f32), faces[1].map_or(-1.0, |f| f as f32), if matches!(display, Display::HiddenRemoved | Display::Wireframe) { 1.0 } else { 0.0 }, 2.0 * camera.half_height() / size[1] as f32],
            hover_color: tint(crate::theme::accent(), 0.22),
            select_color: tint(crate::theme::accent(), 0.50),
            wire: {
                let ink = crate::theme::text();
                [ink.r() as f32 / 255.0, ink.g() as f32 / 255.0, ink.b() as f32 / 255.0, (if matches!(display, Display::HiddenRemoved | Display::Wireframe) && presence >= 1.0 { 1.0 } else { 0.0 }) + if camera.orthographic { 0.0 } else { 2.0 }]
            },
            // A point on the plane and the direction of what is cut away.
            clip: section.map_or([0.0, 0.0, 0.0, -1.0], |(at, away)| [away.x, away.y, away.z, -away.dot(at)]),
        };
        let bg = crate::theme::viewport();
        let mut uniforms = uniforms;
        for k in 0..3 {
            // Faded, the body sits just off the background: a little lighter on the dark theme, a little darker on the light one.
            let floor = [bg.r(), bg.g(), bg.b()][k] as f32 / 255.0 * if crate::theme::is_dark() { 1.18 } else { 1.0 };
            uniforms.base_color[k] = if matches!(display, Display::HiddenRemoved | Display::Wireframe) { [bg.r(), bg.g(), bg.b()][k] as f32 / 255.0 } else { floor + (crate::theme::body()[k] - floor) * presence };
        }
        render.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));

        let clear = wgpu::Color { r: bg.r() as f64 / 255.0, g: bg.g() as f64 / 255.0, b: bg.b() as f64 / 255.0, a: 1.0 };
        let mut encoder = render.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("scene") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.multisampled,
                    depth_slice: None,
                    resolve_target: Some(&targets.resolved),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            if let Some((vertices, count)) = &self.mesh {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_bind_group(0, &self.mesh_bind, &[]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.draw(0..*count, 0..1);
            }
            if let (Some((buffer, count)), true) = (&self.edges, display != Display::Shaded) {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.line_bind, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..*count, 0..1);
                if display == Display::Wireframe {
                    pass.set_pipeline(&self.hidden_pipeline);
                    pass.set_bind_group(0, &self.hidden_bind, &[]);
                    pass.draw(0..*count, 0..1);
                }
            }
        }
        render.queue.submit([encoder.finish()]);
        self.texture_id.expect("texture was registered with the targets")
    }
}
