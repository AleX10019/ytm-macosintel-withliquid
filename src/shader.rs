//! Animated album-art background, a port of Kawarp (MIT © 2026 Better Lyrics), the
//! effect behind better-lyrics-shaders: the blurred cover is domain-warped by two
//! octaves of simplex noise, zoomed, vignetted, saturated and dithered. Tracks
//! crossfade. Everything runs in one fragment pass over a 64×64 texture. The same
//! shader is written twice: GLSL for OpenGL, WGSL for wgpu (see renderer.rs).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::glow::{self, HasContext};

use crate::art::{Art, SIZE};

const FRAGMENT: &str = r#"
precision highp float;
uniform sampler2D u_a;
uniform sampler2D u_b;
uniform float u_blend;
uniform float u_time;
uniform float u_intensity;
uniform float u_scale;
uniform float u_saturation;
uniform float u_dim;
uniform float u_contrast;
uniform float u_dither;
uniform float u_rotate;
uniform float u_alpha;
uniform vec2 u_resolution;
IN vec2 v_uv;
#if NEW_SHADER_INTERFACE
out vec4 frag_color;
#define FRAG frag_color
#define TEX texture
#else
#define FRAG gl_FragColor
#define TEX texture2D
#endif

vec3 mod289(vec3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec2 mod289(vec2 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec3 permute(vec3 x) { return mod289(((x * 34.0) + 1.0) * x); }
float snoise(vec2 v) {
  const vec4 C = vec4(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
  vec2 i = floor(v + dot(v, C.yy));
  vec2 x0 = v - i + dot(i, C.xx);
  vec2 i1 = (x0.x > x0.y) ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
  vec4 x12 = x0.xyxy + C.xxzz;
  x12.xy -= i1;
  i = mod289(i);
  vec3 p = permute(permute(i.y + vec3(0.0, i1.y, 1.0)) + i.x + vec3(0.0, i1.x, 1.0));
  vec3 m = max(0.5 - vec3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);
  m = m * m; m = m * m;
  vec3 x = 2.0 * fract(p * C.www) - 1.0;
  vec3 h = abs(x) - 0.5;
  vec3 ox = floor(x + 0.5);
  vec3 a0 = x - ox;
  m *= 1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h);
  vec3 g;
  g.x = a0.x * x0.x + h.x * x0.y;
  g.yz = a0.yz * x12.xz + h.yz * x12.yw;
  return 130.0 * dot(m, g);
}
float hash(vec3 p) {
  p = fract(p * 0.1031);
  p += dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}

void main() {
  // Zoom in so warped edges never show the clamp.
  vec2 uv = (v_uv - 0.5) / u_scale + 0.5;
  if (u_rotate != 0.0) {
    float s = sin(u_rotate), k = cos(u_rotate);
    uv = mat2(k, s, -s, k) * (uv - 0.5) + 0.5;
  }
  // A still background (intensity 0) skips the noise: that's most of this shader's cost.
  vec2 w = clamp(uv, 0.0, 1.0);
  if (u_intensity != 0.0) {
    float t = u_time * 0.05;
    float centerWeight = 1.0 - smoothstep(0.0, 0.7, length(uv - 0.5));
    float n1 = snoise(uv * 0.35 + vec2(t, t * 0.7));
    float n2 = snoise(uv * 0.35 + vec2(-t * 0.8, t * 0.5) + vec2(50.0, 50.0));
    float n3 = snoise(uv * 0.9 + vec2(t * 1.2, -t) + vec2(100.0, 0.0));
    float n4 = snoise(uv * 0.9 + vec2(-t, t * 1.1) + vec2(0.0, 100.0));
    vec2 warp = vec2(n1 * 0.65 + n3 * 0.35, n2 * 0.65 + n4 * 0.35) * centerWeight;
    w = clamp(uv + warp * u_intensity, 0.0, 1.0);
  }

  vec3 color = mix(TEX(u_b, w).rgb, TEX(u_a, w).rgb, u_blend);

  vec2 c = v_uv - 0.5;
  color *= 1.0 - dot(c, c) * 0.3;
  float gray = dot(color, vec3(0.299, 0.587, 0.114));
  color = mix(vec3(gray), color, u_saturation);
  color = (color - 0.5) * u_contrast + 0.5;
  color *= u_dim;
  // Dither to hide banding in the smooth gradients.
  color += (hash(vec3(floor(v_uv * u_resolution), floor(u_time * 30.0))) - 0.5) * u_dither;
  // Premultiplied, as egui blends: under 1 it shows what was painted before it.
  FRAG = vec4(color * u_alpha, u_alpha);
}
"#;

const VERTEX: &str = r#"
OUT vec2 v_uv;
void main() {
  // Full-screen triangle from the vertex index; no vertex buffers needed.
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  // Texture row 0 is the image's top edge, drawn at the top of the rect.
  v_uv = vec2(p.x, 1.0 - p.y);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// [`VERTEX`] and [`FRAGMENT`] in WGSL, for wgpu; keep the two in step.
const WGSL: &str = r#"
struct U {
  blend: f32,
  time: f32,
  intensity: f32,
  scale: f32,
  saturation: f32,
  dim: f32,
  resolution: vec2<f32>,
  contrast: f32,
  dither: f32,
  rotate: f32,
  alpha: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
  // Full-screen triangle from the vertex index, as in VERTEX.
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  var o: VOut;
  o.uv = vec2<f32>(p.x, 1.0 - p.y);
  o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
  return o;
}

fn mod289_3(x: vec3<f32>) -> vec3<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn mod289_2(x: vec2<f32>) -> vec2<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn permute(x: vec3<f32>) -> vec3<f32> { return mod289_3(((x * 34.0) + 1.0) * x); }
fn snoise(v: vec2<f32>) -> f32 {
  let C = vec4<f32>(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
  var i = floor(v + dot(v, C.yy));
  let x0 = v - i + dot(i, C.xx);
  var i1 = vec2<f32>(0.0, 1.0);
  if (x0.x > x0.y) { i1 = vec2<f32>(1.0, 0.0); }
  var x12 = x0.xyxy + C.xxzz;
  x12 = vec4<f32>(x12.xy - i1, x12.zw);
  i = mod289_2(i);
  let p = permute(permute(i.y + vec3<f32>(0.0, i1.y, 1.0)) + i.x + vec3<f32>(0.0, i1.x, 1.0));
  var m = max(0.5 - vec3<f32>(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), vec3<f32>(0.0));
  m = m * m;
  m = m * m;
  let x = 2.0 * fract(p * C.www) - 1.0;
  let h = abs(x) - 0.5;
  let ox = floor(x + 0.5);
  let a0 = x - ox;
  m = m * (1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h));
  let g = vec3<f32>(a0.x * x0.x + h.x * x0.y, a0.yz * x12.xz + h.yz * x12.yw);
  return 130.0 * dot(m, g);
}
fn hash(q: vec3<f32>) -> f32 {
  var p = fract(q * 0.1031);
  p = p + dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
  var uv = (in.uv - 0.5) / u.scale + 0.5;
  if (u.rotate != 0.0) {
    let s = sin(u.rotate);
    let k = cos(u.rotate);
    uv = mat2x2<f32>(k, s, -s, k) * (uv - 0.5) + 0.5;
  }
  var w = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
  if (u.intensity != 0.0) {
    let t = u.time * 0.05;
    let centerWeight = 1.0 - smoothstep(0.0, 0.7, length(uv - 0.5));
    let n1 = snoise(uv * 0.35 + vec2<f32>(t, t * 0.7));
    let n2 = snoise(uv * 0.35 + vec2<f32>(-t * 0.8, t * 0.5) + vec2<f32>(50.0, 50.0));
    let n3 = snoise(uv * 0.9 + vec2<f32>(t * 1.2, -t) + vec2<f32>(100.0, 0.0));
    let n4 = snoise(uv * 0.9 + vec2<f32>(-t, t * 1.1) + vec2<f32>(0.0, 100.0));
    let warp = vec2<f32>(n1 * 0.65 + n3 * 0.35, n2 * 0.65 + n4 * 0.35) * centerWeight;
    w = clamp(uv + warp * u.intensity, vec2<f32>(0.0), vec2<f32>(1.0));
  }

  var color = mix(textureSample(tex_b, samp, w).rgb, textureSample(tex_a, samp, w).rgb, u.blend);

  let c = in.uv - 0.5;
  color = color * (1.0 - dot(c, c) * 0.3);
  let gray = dot(color, vec3<f32>(0.299, 0.587, 0.114));
  color = mix(vec3<f32>(gray), color, u.saturation);
  color = (color - 0.5) * u.contrast + 0.5;
  color = color * u.dim;
  color = color + (hash(vec3<f32>(floor(in.uv * u.resolution), floor(u.time * 30.0))) - 0.5) * u.dither;
  return vec4<f32>(color * u.alpha, u.alpha);
}
"#;

pub struct Params {
    pub time: f32,
    /// 0..1 crossfade from the previous texture to the current one.
    pub blend: f32,
    pub intensity: f32,
    pub saturation: f32,
    /// Brightness multiplier (lower behind text-heavy pages).
    pub dim: f32,
    /// Extra zoom (audio-reactive pulse rides on this).
    pub scale: f32,
    pub contrast: f32,
    /// Noise against banding, fractions of full brightness.
    pub dither: f32,
    /// Radians.
    pub rotate: f32,
    /// Under 1, what was painted before shows through (1 replaces it).
    pub alpha: f32,
}

struct Gl {
    program: glow::Program,
    vao: glow::VertexArray,
    tex: [glow::Texture; 2],
    /// Index of the texture holding the current art.
    cur: usize,
    /// Uniform locations, looked up once: u_a, u_b, u_blend, u_time, u_intensity,
    /// u_scale, u_saturation, u_dim, u_resolution, u_contrast, u_dither, u_rotate, u_alpha.
    loc: [Option<glow::UniformLocation>; 13],
}

const UNIFORMS: [&str; 13] = ["u_a", "u_b", "u_blend", "u_time", "u_intensity", "u_scale", "u_saturation", "u_dim", "u_resolution", "u_contrast", "u_dither", "u_rotate", "u_alpha"];

/// The wgpu side, kept in egui-wgpu's callback resources.
struct Wgpu {
    pipeline: wgpu::RenderPipeline,
    tex: [wgpu::Texture; 2],
    /// One for each time the background is drawn in a frame (the page, now playing's layer
    /// and canvas, the sidebar's tint, the bar's cover): every draw's uniforms are written
    /// before any of them is painted, so each needs a buffer of its own.
    draws: Vec<WgpuDraw>,
    /// The next of `draws` to hand out, round and round.
    next: usize,
    cur: usize,
}

struct WgpuDraw {
    uniforms: wgpu::Buffer,
    /// Bind group `i` samples `tex[i]` as the current art and the other as the previous.
    groups: [wgpu::BindGroup; 2],
}

/// More than the background is ever drawn in one frame.
const WGPU_DRAWS: usize = 8;

#[derive(Clone)]
pub struct Background {
    gl: Arc<Mutex<Option<Gl>>>,
    pending: Arc<Mutex<Option<Art>>>,
    /// A video's picture, replacing the current art with no crossfade.
    live: Arc<Mutex<Option<Art>>>,
    /// Drawn through wgpu, whose state lives with the renderer (`gl` stays empty).
    wgpu: bool,
}

impl Background {
    pub fn new_wgpu(rs: &eframe::egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("background"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("background"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                texture(1),
                texture(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("background"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("background"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: rs.target_format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let tex = [0, 1].map(|_| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("background art"),
                size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("background"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let views = tex.each_ref().map(|t| t.create_view(&Default::default()));
        let draws = (0..WGPU_DRAWS)
            .map(|_| {
                let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("background uniforms"),
                    size: 48,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let groups = [0, 1].map(|i| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("background"),
                        layout: &layout,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[i]) },
                            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[i ^ 1]) },
                            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                        ],
                    })
                });
                WgpuDraw { uniforms, groups }
            })
            .collect();
        // Both slots start with the idle backdrop.
        let idle = crate::art::idle();
        for t in &tex {
            upload_wgpu(&rs.queue, t, &idle);
        }
        rs.renderer.write().callback_resources.insert(Wgpu { pipeline, tex, draws, next: 0, cur: 0 });
        Self { gl: Default::default(), pending: Default::default(), live: Default::default(), wgpu: true }
    }

    pub fn new(gl: &glow::Context) -> anyhow::Result<Self> {
        let version = eframe::egui_glow::ShaderVersion::get(gl);
        let header = format!(
            "{}\n#define NEW_SHADER_INTERFACE {}\n{}\n",
            version.version_declaration(),
            version.is_new_shader_interface() as i32,
            if version.is_new_shader_interface() {
                "#define IN in\n#define OUT out"
            } else {
                "#define IN varying\n#define OUT varying"
            }
        );
        unsafe {
            let program = gl.create_program().map_err(anyhow::Error::msg)?;
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let s = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
                gl.shader_source(s, &format!("{header}{src}"));
                gl.compile_shader(s);
                anyhow::ensure!(gl.get_shader_compile_status(s), "shader: {}", gl.get_shader_info_log(s));
                gl.attach_shader(program, s);
                shaders.push(s);
            }
            gl.link_program(program);
            anyhow::ensure!(gl.get_program_link_status(program), "link: {}", gl.get_program_info_log(program));
            for s in shaders {
                gl.detach_shader(program, s);
                gl.delete_shader(s);
            }
            let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
            let mk = || -> anyhow::Result<glow::Texture> {
                let t = gl.create_texture().map_err(anyhow::Error::msg)?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                for (p, v) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
                }
                // Its storage, made once: new art only overwrites it (`upload`).
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, SIZE as i32, SIZE as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                Ok(t)
            };
            let tex = [mk()?, mk()?];
            let loc = UNIFORMS.map(|n| gl.get_uniform_location(program, n));
            let this = Self {
                gl: Arc::new(Mutex::new(Some(Gl { program, vao, tex, cur: 0, loc }))),
                pending: Default::default(),
                live: Default::default(),
                wgpu: false,
            };
            // Both slots start with the idle backdrop.
            let idle = crate::art::idle();
            for t in tex {
                upload(gl, t, &idle);
            }
            Ok(this)
        }
    }

    /// Queue new art; it is uploaded on the GL thread at the next paint.
    pub fn set_art(&self, art: Art) {
        *self.pending.lock().unwrap() = Some(art);
    }

    /// Show this in place of the current art right away (a video's picture).
    pub fn set_live(&self, art: Art) {
        *self.live.lock().unwrap() = Some(art);
    }

    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect, p: Params) {
        if self.wgpu {
            painter.add(eframe::egui_wgpu::Callback::new_paint_callback(rect, WgpuPaint { pending: self.pending.clone(), live: self.live.clone(), rect, p, draw: Default::default() }));
            return;
        }
        let (gl_state, pending, live) = (self.gl.clone(), self.pending.clone(), self.live.clone());
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let mut guard = gl_state.lock().unwrap();
            let Some(s) = guard.as_mut() else { return };
            unsafe {
                if let Some(art) = pending.lock().unwrap().take() {
                    // New art goes into the other slot; the app animates `blend` 0→1.
                    s.cur ^= 1;
                    upload(gl, s.tex[s.cur], &art);
                }
                if let Some(art) = live.lock().unwrap().take() {
                    upload(gl, s.tex[s.cur], &art);
                }
                gl.use_program(Some(s.program));
                gl.bind_vertex_array(Some(s.vao));
                let [a, b, blend, time, intensity, scale, saturation, dim, resolution, contrast, dither, rotate, alpha] = s.loc.each_ref();
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(s.tex[s.cur]));
                gl.uniform_1_i32(a.as_ref(), 0);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(s.tex[s.cur ^ 1]));
                gl.uniform_1_i32(b.as_ref(), 1);
                gl.active_texture(glow::TEXTURE0);
                gl.uniform_1_f32(blend.as_ref(), p.blend);
                gl.uniform_1_f32(time.as_ref(), p.time);
                gl.uniform_1_f32(intensity.as_ref(), p.intensity);
                gl.uniform_1_f32(scale.as_ref(), p.scale);
                gl.uniform_1_f32(saturation.as_ref(), p.saturation);
                gl.uniform_1_f32(dim.as_ref(), p.dim);
                gl.uniform_1_f32(contrast.as_ref(), p.contrast);
                gl.uniform_1_f32(dither.as_ref(), p.dither);
                gl.uniform_1_f32(rotate.as_ref(), p.rotate);
                gl.uniform_1_f32(alpha.as_ref(), p.alpha);
                let vp = info.viewport_in_pixels();
                gl.uniform_2_f32(resolution.as_ref(), vp.width_px as f32, vp.height_px as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        });
        painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Some(s) = self.gl.lock().unwrap().take() {
            unsafe {
                gl.delete_program(s.program);
                gl.delete_vertex_array(s.vao);
                for t in s.tex {
                    gl.delete_texture(t);
                }
            }
        }
    }
}

struct WgpuPaint {
    pending: Arc<Mutex<Option<Art>>>,
    live: Arc<Mutex<Option<Art>>>,
    rect: egui::Rect,
    p: Params,
    /// Which of `Wgpu::draws` this one's uniforms went into.
    draw: std::sync::atomic::AtomicUsize,
}

impl eframe::egui_wgpu::CallbackTrait for WgpuPaint {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &eframe::egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut eframe::egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(s) = resources.get_mut::<Wgpu>() else { return Vec::new() };
        if let Some(art) = self.pending.lock().unwrap().take() {
            // New art goes into the other slot; the app animates `blend` 0→1.
            s.cur ^= 1;
            upload_wgpu(queue, &s.tex[s.cur], &art);
        }
        if let Some(art) = self.live.lock().unwrap().take() {
            upload_wgpu(queue, &s.tex[s.cur], &art);
        }
        let p = &self.p;
        let px = self.rect.size() * screen.pixels_per_point;
        let u = [p.blend, p.time, p.intensity, p.scale, p.saturation, p.dim, px.x, px.y, p.contrast, p.dither, p.rotate, p.alpha];
        let draw = s.next;
        s.next = (s.next + 1) % s.draws.len();
        self.draw.store(draw, std::sync::atomic::Ordering::Relaxed);
        queue.write_buffer(&s.draws[draw].uniforms, 0, &u.iter().flat_map(|f| f.to_ne_bytes()).collect::<Vec<u8>>());
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &eframe::egui_wgpu::CallbackResources) {
        let Some(s) = resources.get::<Wgpu>() else { return };
        pass.set_pipeline(&s.pipeline);
        let draw = &s.draws[self.draw.load(std::sync::atomic::Ordering::Relaxed)];
        pass.set_bind_group(0, &draw.groups[s.cur], &[]);
        pass.draw(0..3, 0..1);
    }
}

fn upload_wgpu(queue: &wgpu::Queue, tex: &wgpu::Texture, art: &Art) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &art.rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * SIZE), rows_per_image: Some(SIZE) },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
}

/// Into the texture's existing storage. Making it anew for each cover (and each frame of
/// a music video's picture) has drivers keep the old storage while frames still in flight
/// use it, which NVIDIA's on Linux may not give back (#107).
unsafe fn upload(gl: &glow::Context, tex: glow::Texture, art: &Art) {
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, SIZE as i32, SIZE as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&art.rgba)));
    }
}

// ------------------------------------------------------------------ liquid glass (liquid-rust)

/// Apple-style Liquid Glass powered by `liquid-rust` (al1h3n):
/// captures the live backdrop behind each panel into a full-res source texture and a
/// Jimenez 13-tap downsample pyramid, then refracts it through a continuous squircle bevel
/// (Snell's law + per-channel chromatic dispersion), samples continuous B-spline frost,
/// applies Apple's light/dark tone mapping, optional OKLab stained-glass tint, directional
/// specular rim light, inner rim/hairline/shade, and Increase Contrast border.
/// Completely replaces the old Dual-Kawase frosted blur.
const GLASS_VERTEX: &str = r#"
OUT vec2 v_uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  v_uv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const LIQUID_DOWN_FRAG: &str = r#"
precision highp float;
IN vec2 v_uv;
out vec4 frag_color;
uniform sampler2D u_tex;
uniform vec4 u_src;
uniform vec2 u_step;
uniform int u_first;

float luminance(vec3 c) {
  return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

vec4 tap(vec2 uv) {
  vec4 c = textureLod(u_tex, clamp(uv, u_src.xy, u_src.zw), 0.0);
  if (u_first != 0) {
    float l = luminance(c.rgb);
    return vec4(c.rgb, l * l);
  }
  return c;
}

void main() {
  vec2 uv = mix(u_src.xy, u_src.zw, v_uv);
  vec2 t = u_step;
  vec4 a = tap(uv + t * vec2(-2.0, -2.0));
  vec4 b = tap(uv + t * vec2( 0.0, -2.0));
  vec4 c = tap(uv + t * vec2( 2.0, -2.0));
  vec4 d = tap(uv + t * vec2(-1.0, -1.0));
  vec4 e = tap(uv + t * vec2( 1.0, -1.0));
  vec4 f = tap(uv + t * vec2(-2.0,  0.0));
  vec4 g = tap(uv);
  vec4 h = tap(uv + t * vec2( 2.0,  0.0));
  vec4 i = tap(uv + t * vec2(-1.0,  1.0));
  vec4 j = tap(uv + t * vec2( 1.0,  1.0));
  vec4 k = tap(uv + t * vec2(-2.0,  2.0));
  vec4 l = tap(uv + t * vec2( 0.0,  2.0));
  vec4 m = tap(uv + t * vec2( 2.0,  2.0));
  frag_color = (d + e + i + j) * 0.125 + g * 0.125 + (b + f + h + l) * 0.0625 + (a + c + k + m) * 0.03125;
}
"#;

const LIQUID_GLASS_FRAG: &str = r#"
precision highp float;
IN vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_src;
uniform sampler2D u_pyr;
uniform vec4 u_src_bounds; // valid blitted screen UV [u0, v0, u1, v1]
uniform vec4 u_rect_px;    // panel [left_px, from_bottom_px, width_px, height_px]
uniform vec4 u_screen_pt;  // [screen_w, screen_h, pixels_per_point, pyr_levels]
uniform vec4 u_shape;      // [radius_px, corner_exponent, bevel_depth_px, fade_px]
uniform vec4 u_misc;       // [opacity, scheme_is_light, brightness, 0.0]
uniform vec2 u_light_dir;  // unit vector toward light (Y-up)
uniform vec4 u_optics;     // [refraction, adapt, dispersion, frost_sigma_px]
uniform vec4 u_lighting;   // [splay, specular, rim, rim_shade]
uniform vec4 u_edge;       // [hairline, edge_burn, contrast_border, dim]
uniform vec4 u_light_a;    // light tone: lift, luminance, luminance_mix, lighten
uniform vec4 u_light_b;    // light tone: darken_to, darken, 0, 0
uniform vec4 u_dark_a;     // dark tone: lift, luminance, luminance_mix, lighten
uniform vec4 u_dark_b;     // dark tone: darken_to, darken, 0, 0
uniform vec4 u_tint;       // OKLab L, a, b, strength

const float ETA = 1.5;
const float KIT_OFFSET = 40.0;
const float PYRAMID_SIGMA0 = 1.9;

vec3 sdg_rrect(vec2 p, vec2 half_sz, float r, float n, float soft) {
  vec2 sg = vec2(p.x >= 0.0 ? 1.0 : -1.0, p.y >= 0.0 ? 1.0 : -1.0);
  vec2 w = abs(p) - (half_sz - vec2(r));
  float g = max(w.x, w.y);
  if (g > 0.0) {
    vec2 q = max(w, vec2(1e-6));
    if (abs(n - 2.0) < 1e-3) {
      float l = length(q);
      return vec3(l - r, sg * q / l);
    }
    float l = pow(pow(q.x, n) + pow(q.y, n), 1.0 / n);
    vec2 grad = pow(max(q / max(l, 1e-6), vec2(1e-6)), vec2(n - 1.0));
    float gl = max(length(grad), 1e-6);
    return vec3((l - r) / gl, sg * grad / gl);
  }
  vec2 e = exp((w - vec2(g)) / max(soft, 1e-3));
  return vec3(g - r, sg * normalize(e));
}

float erf_approx(float x) {
  float c = clamp(x, -4.0, 4.0);
  return tanh(c * (1.1283792 + 0.1003 * c * c));
}

float phi(float x, float sigma) {
  return 0.5 + 0.5 * erf_approx(x / (max(sigma, 1e-3) * 1.4142135));
}

float coverage(float d) {
  return clamp(0.5 - d, 0.0, 1.0);
}

vec3 encode_srgb(vec3 c) {
  return pow(max(c, vec3(0.0)), vec3(1.0 / 2.2));
}

vec3 decode_srgb(vec3 c) {
  return pow(max(c, vec3(0.0)), vec3(2.2));
}

float blend_lum(vec3 c) {
  return dot(c, vec3(0.3, 0.59, 0.11));
}

float luminance(vec3 c) {
  return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

vec3 set_lum(vec3 c, float l) {
  vec3 x = c + vec3(l - blend_lum(c));
  float lx = blend_lum(x);
  float lo = min(min(x.r, x.g), x.b);
  float hi = max(max(x.r, x.g), x.b);
  if (lo < 0.0) {
    x = vec3(lx) + (x - vec3(lx)) * lx / max(lx - lo, 1e-5);
  }
  if (hi > 1.0) {
    x = vec3(lx) + (x - vec3(lx)) * (1.0 - lx) / max(hi - lx, 1e-5);
  }
  return x;
}

vec3 tone(vec3 c, vec4 a, vec4 b) {
  vec3 x = min(c + vec3(a.x), vec3(1.0));
  x = mix(x, set_lum(x, a.y), a.z);
  x = mix(x, vec3(1.0), a.w);
  x = mix(x, min(x, vec3(b.x)), b.y);
  return x;
}

vec3 oklab(vec3 c) {
  vec3 lms = pow(max(vec3(
    dot(c, vec3(0.4122214708, 0.5363325363, 0.0514459929)),
    dot(c, vec3(0.2119034982, 0.6806995451, 0.1073969566)),
    dot(c, vec3(0.0883024619, 0.2817188376, 0.6299787005))
  ), vec3(0.0)), vec3(1.0 / 3.0));
  return vec3(
    dot(lms, vec3(0.2104542553, 0.7936177850, -0.0040720468)),
    dot(lms, vec3(1.9779984951, -2.4285922050, 0.4505937099)),
    dot(lms, vec3(0.0259040371, 0.7827717662, -0.8086757660))
  );
}

vec3 oklab_to_linear(vec3 lab) {
  float l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
  float m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
  float s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
  vec3 lms = vec3(l * l * l, m * m * m, s * s * s);
  return vec3(
    dot(lms, vec3(4.0767416621, -3.3077115913, 0.2309699292)),
    dot(lms, vec3(-1.2684380046, 2.6097574011, -0.3413193965)),
    dot(lms, vec3(-0.0041960863, -0.7034186147, 1.7076147010))
  );
}

vec3 bspline(vec2 uv, float mip) {
  vec2 size = max(vec2(textureSize(u_pyr, int(mip))), vec2(1.0));
  vec2 t = uv * size - 0.5;
  vec2 i = floor(t);
  vec2 f = t - i;
  vec2 f2 = f * f;
  vec2 f3 = f2 * f;
  vec2 omf = 1.0 - f;
  vec2 w0 = omf * omf * omf / 6.0;
  vec2 w1 = (3.0 * f3 - 6.0 * f2 + 4.0) / 6.0;
  vec2 w2 = (-3.0 * f3 + 3.0 * f2 + 3.0 * f + 1.0) / 6.0;
  vec2 w3 = f3 / 6.0;
  vec2 g0 = w0 + w1;
  vec2 g1 = w2 + w3;
  vec2 h0 = clamp((i - 0.5 + w1 / g0) / size, u_src_bounds.xy, u_src_bounds.zw);
  vec2 h1 = clamp((i + 1.5 + w3 / g1) / size, u_src_bounds.xy, u_src_bounds.zw);
  vec3 a = textureLod(u_pyr, vec2(h0.x, h0.y), mip).rgb;
  vec3 b = textureLod(u_pyr, vec2(h1.x, h0.y), mip).rgb;
  vec3 c = textureLod(u_pyr, vec2(h0.x, h1.y), mip).rgb;
  vec3 d = textureLod(u_pyr, vec2(h1.x, h1.y), mip).rgb;
  return g0.y * (g0.x * a + g1.x * b) + g1.y * (g0.x * c + g1.x * d);
}

vec3 sample_frost(vec2 q_screen, float sigma) {
  vec2 uv = clamp(q_screen / u_screen_pt.xy, u_src_bounds.xy, u_src_bounds.zw);
  float level = log2(max(sigma, 1e-4) / PYRAMID_SIGMA0) + 1.0;
  if (level <= 0.0) {
    return textureLod(u_src, uv, 0.0).rgb;
  }
  float top = u_screen_pt.w;
  if (level < 1.0) {
    return mix(textureLod(u_src, uv, 0.0).rgb, bspline(uv, 0.0), level);
  }
  float l = min(level, top);
  float lo = min(floor(l), top - 1.0);
  return mix(bspline(uv, lo - 1.0), bspline(uv, lo), clamp(l - lo, 0.0, 1.0));
}

float bevel_slope(float t) {
  float u = 1.0 - t;
  float u3 = u * u * u;
  return u3 * pow(max(1.0 - u3 * u, 1e-5), -0.75);
}

float refract_offset(float slope, float eta) {
  float theta = atan(slope);
  return tan(theta - asin(clamp(sin(theta) / eta, -1.0, 1.0)));
}

float inner_shadow_rect(vec2 p_local, vec2 half_sz, float r, float n_exp, float soft, vec2 offset, float grow, float sigma) {
  float hole = sdg_rrect(p_local - offset, half_sz, r, n_exp, soft).x - grow;
  return phi(hole, sigma);
}

void main() {
  vec2 half_sz = u_rect_px.zw * 0.5;
  vec2 p_local = (v_uv - 0.5) * u_rect_px.zw;
  vec2 p_screen = u_rect_px.xy + v_uv * u_rect_px.zw;
  float pt = max(u_screen_pt.z, 1.0);
  float r = u_shape.x;
  float n_exp = u_shape.y;
  float depth = max(u_shape.z, 1.0);
  float soft = depth * 0.35;

  vec3 dg = sdg_rrect(p_local, half_sz, r, n_exp, soft);
  float glen = max(length(dg.yz), 1e-3);
  float d = dg.x / glen;
  vec2 n = dg.yz / glen;
  float cov = coverage(d);

  float fade_mul = 1.0;
  if (u_shape.w > 0.0) {
    fade_mul = clamp(v_uv.y * u_rect_px.w / u_shape.w, 0.0, 1.0);
  }
  float presence = clamp(u_misc.x, 0.0, 1.0) * fade_mul;

  // Outer darkened hairline edge (iOS 27 edge) right outside the panel.
  float dark = 0.0;
  if (cov < 1.0 && u_edge.y > 0.0 && d < 2.5 * pt) {
    float line_w = max(0.5 * pt, 1.0);
    float ring = clamp(coverage(d - line_w) - cov, 0.0, 1.0);
    vec2 uv_under = clamp(p_screen / u_screen_pt.xy, u_src_bounds.xy, u_src_bounds.zw);
    vec3 under = textureLod(u_src, uv_under, 0.0).rgb;
    float burn = u_edge.y * ring;
    vec3 burnt = max(under - vec3(burn), vec3(0.0));
    float darkening = 1.0 - luminance(decode_srgb(burnt)) / max(luminance(decode_srgb(under)), 1e-4);
    float edge_dark = min(darkening, 0.45) * smoothstep(0.12, 0.45, luminance(under));
    dark = clamp(edge_dark, 0.0, 1.0) * (1.0 - cov) * presence;
  }

  if (cov <= 0.0) {
    frag_color = vec4(0.0, 0.0, 0.0, dark);
    return;
  }

  // Refraction through the squircle bevel, per channel for chromatic dispersion.
  float t = clamp(-d / depth, 0.0, 1.0);
  float sigma = u_optics.w;
  vec3 col;
  if (t < 1.0 && u_optics.x > 0.0) {
    float slope = bevel_slope(t);
    float reach = u_optics.x * depth;
    float disp = u_optics.z * 0.25;
    float off_g = reach * refract_offset(slope, ETA);
    if (disp > 0.0) {
      float off_r = reach * refract_offset(slope, ETA - disp);
      float off_b = reach * refract_offset(slope, ETA + disp);
      col = vec3(
        sample_frost(p_screen - n * off_r, sigma).r,
        sample_frost(p_screen - n * off_g, sigma).g,
        sample_frost(p_screen - n * off_b, sigma).b
      );
    } else {
      col = sample_frost(p_screen - n * off_g, sigma);
    }
  } else {
    col = sample_frost(p_screen, sigma);
  }
  col = min(col * (1.0 - u_edge.w) * u_misc.z, vec3(1.0));

  // Tone mapping in sRGB-encoded space (egui_glow framebuffer is already sRGB RGBA8).
  vec3 g = col;
  vec2 center_uv = clamp((u_rect_px.xy + half_sz) / u_screen_pt.xy, u_src_bounds.xy, u_src_bounds.zw);
  float top_mip = max(u_screen_pt.w - 1.0, 0.0);
  float bg = luminance(textureLod(u_pyr, center_uv, top_mip).rgb);
  float scheme_edge = u_misc.y > 0.5 ? -0.2 : 1.2;
  float flip = mix(scheme_edge, 0.36, u_optics.y);
  float lightness = smoothstep(flip - 0.06, flip + 0.06, bg);
  g = mix(tone(g, u_dark_a, u_dark_b), tone(g, u_light_a, u_light_b), lightness);

  // Stained-glass OKLab tint: keep hue and chroma, let lightness follow backdrop.
  if (u_tint.w > 0.0) {
    vec3 lab = oklab(decode_srgb(g));
    float l = clamp(u_tint.x + (lab.x - 0.65) * 0.6, 0.15, 0.97);
    g = mix(g, encode_srgb(oklab_to_linear(vec3(l, u_tint.y, u_tint.z))), u_tint.w);
  }

  // Directional specular rim light (brightest facing the light, secondary on opposite edge).
  vec2 to_light = u_light_dir;
  float facing = dot(n, to_light);
  float splay = u_lighting.x;
  float lit = splay + (1.0 - splay) * pow(max(facing, 0.0), 2.0);
  float back = splay + (0.4 - splay) * pow(max(-facing, 0.0), 2.0);
  float dir = facing > 0.0 ? lit : back;
  float line = exp(d / (0.25 * pt * (1.0 + splay)));
  vec3 vivid = vec3(blend_lum(g)) + (g - vec3(blend_lum(g))) * 2.2;
  vec3 highlight = vivid * 1.45 + vec3(0.05);
  g = mix(g, highlight, clamp(line * dir * u_lighting.y * 2.5, 0.0, 1.0));

  // Inner rim shadows & crisp dock hairline.
  float rim_sigma = 5.0 * pt;
  if (-d < 45.0 * pt) {
    float o = KIT_OFFSET * pt;
    vec2 away = -to_light * o;
    if (u_lighting.z > 0.0) {
      float rims = inner_shadow_rect(p_local, half_sz, r, n_exp, soft, away, o, rim_sigma)
                 + inner_shadow_rect(p_local, half_sz, r, n_exp, soft, -away, o, rim_sigma);
      g += vec3(u_lighting.z * rims);
    }
    if (u_lighting.w > 0.0) {
      g -= vec3(u_lighting.w * inner_shadow_rect(p_local, half_sz, r, n_exp, soft, away, o, 15.0 * pt));
    }
    if (u_edge.x > 0.0) {
      vec2 h = -to_light * 1.25 * pt;
      float lines = inner_shadow_rect(p_local, half_sz, r, n_exp, soft, h, 0.0, 0.125 * pt)
                  + inner_shadow_rect(p_local, half_sz, r, n_exp, soft, -h, 0.0, 0.125 * pt);
      g += vec3(u_edge.x * lines);
    }
  }

  // Increase Contrast border.
  if (u_edge.z > 0.0) {
    float border = clamp(1.0 - (-d) / pt, 0.0, 1.0);
    g = mix(g, vec3(1.0 - step(0.5, lightness)), border * u_edge.z);
  }

  g = clamp(g, vec3(0.0), vec3(1.0));
  float a = cov * presence;
  frag_color = vec4(g * a, a + dark);
}
"#;

/// How a glass surface is placed (radius, opacity, optional bottom fade).
#[derive(Clone, Copy)]
pub struct Frost {
    /// Theme-provided `[blur px, saturation, contrast]`; kept for call-site compatibility.
    #[allow(dead_code)]
    pub look: [f32; 3],
    pub radius: f32,
    pub opacity: f32,
    /// Fades out over this many points at the bottom.
    pub fade: f32,
}

const LEVELS: usize = 6;

struct DownProgram {
    program: glow::Program,
    tex: Option<glow::UniformLocation>,
    src: Option<glow::UniformLocation>,
    step: Option<glow::UniformLocation>,
    first: Option<glow::UniformLocation>,
}

struct LiquidProgram {
    program: glow::Program,
    src: Option<glow::UniformLocation>,
    pyr: Option<glow::UniformLocation>,
    src_bounds: Option<glow::UniformLocation>,
    rect_px: Option<glow::UniformLocation>,
    screen_pt: Option<glow::UniformLocation>,
    shape: Option<glow::UniformLocation>,
    misc: Option<glow::UniformLocation>,
    light_dir: Option<glow::UniformLocation>,
    optics: Option<glow::UniformLocation>,
    lighting: Option<glow::UniformLocation>,
    edge: Option<glow::UniformLocation>,
    light_a: Option<glow::UniformLocation>,
    light_b: Option<glow::UniformLocation>,
    dark_a: Option<glow::UniformLocation>,
    dark_b: Option<glow::UniformLocation>,
    tint: Option<glow::UniformLocation>,
}

struct GlassGl {
    down: DownProgram,
    liquid: LiquidProgram,
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    /// Full-resolution backdrop capture.
    src_tex: glow::Texture,
    /// Mipmapped Jimenez 13-tap pyramid (`LEVELS` levels, starting at half resolution).
    pyr_tex: glow::Texture,
    /// The window's size the textures were made for.
    size: [i32; 2],
}

static GLASS: OnceLock<Mutex<Option<GlassGl>>> = OnceLock::new();
static GLASS_ON: AtomicBool = AtomicBool::new(true);
static LIQUID_STATE: OnceLock<Mutex<(crate::liquid::LiquidConfig, bool)>> = OnceLock::new();

fn liquid_state() -> (crate::liquid::LiquidConfig, bool) {
    *LIQUID_STATE.get_or_init(|| Mutex::new((crate::liquid::LiquidConfig::default(), true))).lock().unwrap()
}

/// Settings › Appearance: Liquid Glass on or off.
pub fn set_glass_on(on: bool) {
    GLASS_ON.store(on, Ordering::Relaxed);
}

/// Updates the active Liquid Glass parameters and light/dark scheme for this frame.
pub fn set_liquid_config(cfg: crate::liquid::LiquidConfig, dark: bool) {
    let lock = LIQUID_STATE.get_or_init(|| Mutex::new((cfg, dark)));
    *lock.lock().unwrap() = (cfg, dark);
}

/// Whether panels render with Liquid Glass now. If not, they stay opaque enough to read over
/// what's behind them.
pub fn glass_ready() -> bool {
    GLASS_ON.load(Ordering::Relaxed) && GLASS.get().is_some_and(|g| g.lock().unwrap().is_some())
}

/// Make the Liquid Glass programs. Failing only leaves panels with their plain tint.
pub fn install_glass(gl: &glow::Context) {
    if std::env::var_os("YTM_NO_GLASS").is_some() {
        return;
    }
    match make_glass(gl) {
        Ok(g) => {
            let _ = GLASS.set(Mutex::new(Some(g)));
        }
        Err(e) => log::warn!("liquid glass unavailable: {e:#}"),
    }
}

pub fn destroy_glass(gl: &glow::Context) {
    if let Some(g) = GLASS.get().and_then(|g| g.lock().unwrap().take()) {
        unsafe {
            gl.delete_program(g.down.program);
            gl.delete_program(g.liquid.program);
            gl.delete_vertex_array(g.vao);
            gl.delete_framebuffer(g.fbo);
            gl.delete_texture(g.src_tex);
            gl.delete_texture(g.pyr_tex);
        }
    }
}

fn make_glass(gl: &glow::Context) -> anyhow::Result<GlassGl> {
    let version = eframe::egui_glow::ShaderVersion::get(gl);
    anyhow::ensure!(version.is_new_shader_interface(), "needs a newer OpenGL");
    let header = format!("{}\n#define IN in\n#define OUT out\n", version.version_declaration());
    unsafe {
        let compile = |frag: &str| -> anyhow::Result<glow::Program> {
            let p = gl.create_program().map_err(anyhow::Error::msg)?;
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, format!("{header}{GLASS_VERTEX}")), (glow::FRAGMENT_SHADER, format!("{header}{frag}"))] {
                let s = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
                gl.shader_source(s, &src);
                gl.compile_shader(s);
                anyhow::ensure!(gl.get_shader_compile_status(s), "liquid glass shader: {}", gl.get_shader_info_log(s));
                gl.attach_shader(p, s);
                shaders.push(s);
            }
            gl.link_program(p);
            anyhow::ensure!(gl.get_program_link_status(p), "liquid glass link: {}", gl.get_program_info_log(p));
            for s in shaders {
                gl.detach_shader(p, s);
                gl.delete_shader(s);
            }
            Ok(p)
        };
        let down_prog = compile(LIQUID_DOWN_FRAG)?;
        let down = DownProgram {
            program: down_prog,
            tex: gl.get_uniform_location(down_prog, "u_tex"),
            src: gl.get_uniform_location(down_prog, "u_src"),
            step: gl.get_uniform_location(down_prog, "u_step"),
            first: gl.get_uniform_location(down_prog, "u_first"),
        };
        let liq_prog = compile(LIQUID_GLASS_FRAG)?;
        let liquid = LiquidProgram {
            program: liq_prog,
            src: gl.get_uniform_location(liq_prog, "u_src"),
            pyr: gl.get_uniform_location(liq_prog, "u_pyr"),
            src_bounds: gl.get_uniform_location(liq_prog, "u_src_bounds"),
            rect_px: gl.get_uniform_location(liq_prog, "u_rect_px"),
            screen_pt: gl.get_uniform_location(liq_prog, "u_screen_pt"),
            shape: gl.get_uniform_location(liq_prog, "u_shape"),
            misc: gl.get_uniform_location(liq_prog, "u_misc"),
            light_dir: gl.get_uniform_location(liq_prog, "u_light_dir"),
            optics: gl.get_uniform_location(liq_prog, "u_optics"),
            lighting: gl.get_uniform_location(liq_prog, "u_lighting"),
            edge: gl.get_uniform_location(liq_prog, "u_edge"),
            light_a: gl.get_uniform_location(liq_prog, "u_light_a"),
            light_b: gl.get_uniform_location(liq_prog, "u_light_b"),
            dark_a: gl.get_uniform_location(liq_prog, "u_dark_a"),
            dark_b: gl.get_uniform_location(liq_prog, "u_dark_b"),
            tint: gl.get_uniform_location(liq_prog, "u_tint"),
        };
        let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
        let fbo = gl.create_framebuffer().map_err(anyhow::Error::msg)?;

        let src_tex = gl.create_texture().map_err(anyhow::Error::msg)?;
        gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
        for (p, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }

        let pyr_tex = gl.create_texture().map_err(anyhow::Error::msg)?;
        gl.bind_texture(glow::TEXTURE_2D, Some(pyr_tex));
        for (p, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_BASE_LEVEL, 0);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, (LEVELS - 1) as i32);

        Ok(GlassGl { down, liquid, vao, fbo, src_tex, pyr_tex, size: [0, 0] })
    }
}

/// Renders Liquid Glass over what's already been drawn behind `rect`. Does nothing when glass isn't available.
pub fn frost(painter: &egui::Painter, rect: egui::Rect, f: Frost) {
    frost_bright(painter, rect, f, 1.0);
}

/// `frost`, with a brightness multiplier too.
pub fn frost_bright(painter: &egui::Painter, rect: egui::Rect, f: Frost, bright: f32) {
    if f.opacity <= 0.0 || !glass_ready() {
        return;
    }
    let (cfg, dark) = liquid_state();
    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
        let gl = painter.gl();
        let Some(lock) = GLASS.get() else { return };
        let mut guard = lock.lock().unwrap();
        let Some(g) = guard.as_mut() else { return };
        unsafe { draw_liquid_glass(gl, g, &info, f, bright, cfg, dark) };
    });
    painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

unsafe fn draw_liquid_glass(
    gl: &glow::Context,
    g: &mut GlassGl,
    info: &egui::PaintCallbackInfo,
    f: Frost,
    bright: f32,
    cfg: crate::liquid::LiquidConfig,
    dark: bool,
) {
    unsafe {
        let [sw, sh] = info.screen_size_px.map(|v| v as i32);
        if sw <= 0 || sh <= 0 {
            return;
        }
        if g.size != [sw, sh] {
            g.size = [sw, sh];
            gl.bind_texture(glow::TEXTURE_2D, Some(g.src_tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, sw, sh, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            gl.bind_texture(glow::TEXTURE_2D, Some(g.pyr_tex));
            for i in 0..LEVELS {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    i as i32,
                    glow::RGBA8 as i32,
                    (sw >> (i + 1)).max(1),
                    (sh >> (i + 1)).max(1),
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
            }
        }

        let vp = info.viewport_in_pixels();
        if vp.width_px <= 0 || vp.height_px <= 0 {
            return;
        }
        let ppp = info.pixels_per_point.max(0.5);
        let min_side_pt = (vp.width_px.min(vp.height_px) as f32) / ppp;
        let resolved = cfg.resolve(min_side_pt, dark);
        let m = resolved.material;
        let presence = f.opacity.clamp(0.0, 1.0);

        let min_half_px = (vp.width_px.min(vp.height_px) as f32) * 0.5;
        let depth_px = (m.depth * ppp).min(min_half_px).max(1.0);
        let frost_sigma_px = m.frost * 0.5 * ppp * presence;
        let reach_px = (depth_px * 1.2 * m.refraction + 8.0 * frost_sigma_px + 16.0).ceil() as i32;

        // Capture a padded region around the panel so refraction & pyramid taps never hit unblitted pixels.
        let snap = 1 << LEVELS;
        let x0 = ((vp.left_px - reach_px).max(0) / snap) * snap;
        let y0 = ((vp.from_bottom_px - reach_px).max(0) / snap) * snap;
        let x1 = (((vp.left_px + vp.width_px + reach_px).min(sw) + snap - 1) / snap * snap).min(sw);
        let y1 = (((vp.from_bottom_px + vp.height_px + reach_px).min(sh) + snap - 1) / snap * snap).min(sh);
        if x1 <= x0 || y1 <= y0 {
            return;
        }

        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::BLEND);
        gl.bind_vertex_array(Some(g.vao));
        gl.active_texture(glow::TEXTURE0);

        // 1. Blit live framebuffer region into full-res `src_tex`.
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(g.fbo));
        gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.src_tex), 0);
        gl.blit_framebuffer(x0, y0, x1, y1, x0, y0, x1, y1, glow::COLOR_BUFFER_BIT, glow::NEAREST);

        // 2. Build Jimenez 13-tap downsample pyramid into `pyr_tex` mips 0..LEVELS.
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(g.fbo));
        gl.use_program(Some(g.down.program));
        gl.uniform_1_i32(g.down.tex.as_ref(), 0);

        let mip_rect = |lvl: usize| {
            let a = x0 >> (lvl + 1);
            let b = y0 >> (lvl + 1);
            let c = (x1 >> (lvl + 1)).max(a + 1);
            let d = (y1 >> (lvl + 1)).max(b + 1);
            (a, b, c, d)
        };
        let mip_size = |lvl: usize| ((sw >> (lvl + 1)).max(1) as f32, (sh >> (lvl + 1)).max(1) as f32);

        // Level 0: downsample from full-res `src_tex` with `u_first = 1`.
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.pyr_tex), 0);
        let (a, b, c, d) = mip_rect(0);
        gl.viewport(a, b, c - a, d - b);
        gl.bind_texture(glow::TEXTURE_2D, Some(g.src_tex));
        let src_uv = [x0 as f32 / sw as f32, y0 as f32 / sh as f32, x1 as f32 / sw as f32, y1 as f32 / sh as f32];
        gl.uniform_4_f32(g.down.src.as_ref(), src_uv[0], src_uv[1], src_uv[2], src_uv[3]);
        gl.uniform_2_f32(g.down.step.as_ref(), 1.0 / sw as f32, 1.0 / sh as f32);
        gl.uniform_1_i32(g.down.first.as_ref(), 1);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);

        // Levels 1..LEVELS: downsample each mip from the previous mip.
        gl.bind_texture(glow::TEXTURE_2D, Some(g.pyr_tex));
        gl.uniform_1_i32(g.down.first.as_ref(), 0);
        for i in 1..LEVELS {
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_BASE_LEVEL, (i - 1) as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, (i - 1) as i32);
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.pyr_tex), i as i32);
            let (pa, pb, pc, pd) = mip_rect(i - 1);
            let (pw, ph) = mip_size(i - 1);
            let (da, db, dc, dd) = mip_rect(i);
            gl.viewport(da, db, dc - da, dd - db);
            gl.uniform_4_f32(g.down.src.as_ref(), pa as f32 / pw, pb as f32 / ph, pc as f32 / pw, pd as f32 / ph);
            gl.uniform_2_f32(g.down.step.as_ref(), 1.0 / pw, 1.0 / ph);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_BASE_LEVEL, 0);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, (LEVELS - 1) as i32);

        // 3. Draw Liquid Glass onto the main framebuffer.
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.enable(glow::BLEND);
        gl.enable(glow::SCISSOR_TEST);
        let clip = info.clip_rect_in_pixels();
        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);

        gl.use_program(Some(g.liquid.program));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(g.src_tex));
        gl.uniform_1_i32(g.liquid.src.as_ref(), 0);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(g.pyr_tex));
        gl.uniform_1_i32(g.liquid.pyr.as_ref(), 1);
        gl.active_texture(glow::TEXTURE0);

        let radius_px = (f.radius * ppp).min(min_half_px).max(0.0);
        let (eff_r_pt, corner_exp) = if f.radius > 0.5 {
            liquid_rust::smooth_corner(f.radius.min(min_side_pt * 0.5), min_side_pt, liquid_rust::IOS_SMOOTHING)
        } else {
            (0.0, 2.0)
        };
        let eff_r_px = (eff_r_pt * ppp).min(min_half_px).max(radius_px);

        let tone_a = |t: liquid_rust::Tone| [t.lift * presence, t.luminance, t.luminance_mix * presence, t.lighten * presence];
        let tone_b = |t: liquid_rust::Tone| [t.darken_to, t.darken * presence, 0.0, 0.0];
        let la = tone_a(m.light_tone);
        let lb = tone_b(m.light_tone);
        let da = tone_a(m.dark_tone);
        let db = tone_b(m.dark_tone);
        let tint = m.tint.map_or([0.0; 4], |c| {
            let lab = c.to_oklab();
            [lab[0], lab[1], lab[2], c.a * 0.85 * presence]
        });
        let ldir = cfg.light_dir();

        gl.uniform_4_f32(g.liquid.src_bounds.as_ref(), src_uv[0], src_uv[1], src_uv[2], src_uv[3]);
        gl.uniform_4_f32(g.liquid.rect_px.as_ref(), vp.left_px as f32, vp.from_bottom_px as f32, vp.width_px as f32, vp.height_px as f32);
        gl.uniform_4_f32(g.liquid.screen_pt.as_ref(), sw as f32, sh as f32, ppp, LEVELS as f32);
        gl.uniform_4_f32(g.liquid.shape.as_ref(), eff_r_px, corner_exp, depth_px, f.fade * ppp);
        gl.uniform_4_f32(g.liquid.misc.as_ref(), presence, if dark { 0.0 } else { 1.0 }, bright, 0.0);
        gl.uniform_2_f32(g.liquid.light_dir.as_ref(), ldir[0], ldir[1]);
        gl.uniform_4_f32(g.liquid.optics.as_ref(), m.refraction * presence, resolved.adapt, m.dispersion * presence, frost_sigma_px);
        gl.uniform_4_f32(g.liquid.lighting.as_ref(), m.splay, m.specular * presence, m.rim * presence, m.rim_shade * presence);
        gl.uniform_4_f32(g.liquid.edge.as_ref(), m.hairline * presence, m.edge * presence, resolved.contrast * presence, m.dim * presence);
        gl.uniform_4_f32(g.liquid.light_a.as_ref(), la[0], la[1], la[2], la[3]);
        gl.uniform_4_f32(g.liquid.light_b.as_ref(), lb[0], lb[1], lb[2], lb[3]);
        gl.uniform_4_f32(g.liquid.dark_a.as_ref(), da[0], da[1], da[2], da[3]);
        gl.uniform_4_f32(g.liquid.dark_b.as_ref(), db[0], db[1], db[2], db[3]);
        gl.uniform_4_f32(g.liquid.tint.as_ref(), tint[0], tint[1], tint[2], tint[3]);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }
}
