//! Draws a `Sim` with two GL programs: tapered capsules for everything loose, a strip for the drift.

use crate::settings::Settings;
use crate::sim::{Ball, COL, Sim};
use glow::HasContext;

/// A capsule from `a` to `b` with a radius at each end; a circle when they coincide.
#[repr(C)]
#[derive(Clone, Copy)]
struct Shape {
    a: [f32; 2],
    b: [f32; 2],
    ra: f32,
    rb: f32,
    /// Width of the soft edge.
    soft: f32,
    /// Rotation of the snow texture, or -100 for a flat colour.
    rot: f32,
    color: [f32; 4],
}

const FLAT: f32 = -100.0;
const COAL: [f32; 4] = [0.10, 0.10, 0.13, 1.0];
const CARROT: [f32; 4] = [0.93, 0.47, 0.13, 1.0];
const TWIG: [f32; 4] = [0.33, 0.22, 0.14, 1.0];
const SCARF: [f32; 4] = [0.78, 0.13, 0.17, 1.0];
const SCARF_DARK: [f32; 4] = [0.60, 0.08, 0.12, 1.0];

fn line(a: [f32; 2], b: [f32; 2], ra: f32, rb: f32, color: [f32; 4]) -> Shape {
    Shape { a, b, ra, rb, soft: 0.7, rot: FLAT, color }
}

fn flake(x: f32, y: f32, r: f32, soft: f32, alpha: f32) -> Shape {
    Shape { a: [x, y], b: [x, y], ra: r, rb: r, soft, rot: FLAT, color: [0.97, 0.98, 1.0, alpha] }
}

fn balls(sim: &Sim) -> Vec<Shape> {
    let snow = |b: &Ball| Shape { rot: b.rot.rem_euclid(std::f32::consts::TAU), ..flake(b.x, b.y, b.r, 0.7, 1.0) };
    // The hat goes behind its ball, which leaves a crescent of it in sight.
    let hat = |b: &Ball| {
        let (y, r) = b.hat_circle();
        Shape { rot: 0.0, ..flake(b.x, y, r, 0.7, 1.0) }
    };
    let mut out: Vec<Shape> = sim.balls.iter().flat_map(|b| [hat(b), snow(b)]).collect();
    for (body, head) in sim.snowmen() {
        let (x, y, r) = (body.x, body.y, body.r);
        for side in [-1.0, 1.0] {
            let at = |dx: f32, dy: f32| [x + side * r * dx, y - r * dy];
            out.push(line(at(0.85, 0.25), at(1.9, 0.95), r * 0.07, r * 0.04, TWIG));
            out.push(line(at(1.55, 0.72), at(1.62, 1.12), r * 0.04, r * 0.025, TWIG));
            out.push(line(at(1.55, 0.72), at(1.98, 0.68), r * 0.04, r * 0.025, TWIG));
        }
        // The head goes over the arms, its scarf over the seam between head and body.
        out.push(snow(head));
        let (x, y, r) = (head.x, head.y, head.r);
        let at = |dx: f32, dy: f32| [x + r * dx, y + r * dy];
        out.push(line(at(0.5, 0.85), at(0.62, 1.7), r * 0.17, r * 0.2, SCARF_DARK));
        out.push(line(at(-0.68, 0.8), at(0.0, 0.93), r * 0.17, r * 0.19, SCARF));
        out.push(line(at(0.0, 0.93), at(0.68, 0.8), r * 0.19, r * 0.17, SCARF));
        for side in [-1.0, 1.0] {
            let eye = at(side * 0.33, -0.22);
            out.push(line(eye, eye, r * 0.1, r * 0.1, COAL));
        }
        out.push(line(at(0.02, 0.08), at(0.85, 0.2), r * 0.14, r * 0.02, CARROT));
    }
    out
}

fn loose(sim: &Sim) -> Vec<Shape> {
    let chunks = sim.chunks.iter().map(|c| Shape { rot: 0.0, ..flake(c.x, c.y, c.r, 0.8, 1.0) });
    let flakes = sim.flakes.iter().map(|f| flake(f.x, f.y, f.r * 0.8, f.r * 0.7 + 0.4, (0.35 + 0.18 * f.r).min(0.92)));
    // A short streak along the flight in a faint puff reads as blown powder.
    let Settings { spray_mist, spray_mist_size, spray_grains, spray_streak, .. } = sim.settings;
    let spray = sim.spray.iter().flat_map(|c| {
        let (x, y) = (c.x - c.vx * spray_streak, c.y - c.vy * spray_streak);
        let grain = Shape { a: [x, y], ra: c.r * 0.3, ..flake(c.x, c.y, c.r * 0.8, c.r * 0.6 + 0.5, spray_grains) };
        [flake(c.x, c.y, 2.0, spray_mist_size, spray_mist), grain]
    });
    chunks.chain(flakes).chain(spray).collect()
}

const HEADER: &str = "#version 300 es
precision highp float;
uniform vec2 view;
float hash(vec2 p) { p = fract(p * vec2(0.1031, 0.1030)); p += dot(p, p.yx + 33.33); return fract((p.x + p.y) * p.x); }
float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p); f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
vec4 place(vec2 p) { return vec4(p.x / view.x * 2.0 - 1.0, 1.0 - p.y / view.y * 2.0, 0, 1); }
const vec3 SHADE = vec3(0.60, 0.70, 0.86);
const vec3 LIGHT = vec3(0.97, 0.98, 1.0);
";

const SHAPE_VS: &str = "
layout(location = 0) in vec4 ab;
layout(location = 1) in vec4 dims;
layout(location = 2) in vec4 color;
out vec2 p; flat out vec4 v_ab, v_dims, v_color;
void main() {
    vec2 d = ab.zw - ab.xy;
    float len = length(d);
    vec2 u = len > 0.0 ? d / len : vec2(1, 0);
    float r = max(dims.x, dims.y) + dims.z;
    vec2 c = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    p = ab.xy + u * mix(-r, len + r, c.x) + vec2(-u.y, u.x) * mix(-r, r, c.y);
    v_ab = ab; v_dims = dims; v_color = color;
    gl_Position = place(p);
}";

const SHAPE_FS: &str = "
in vec2 p; flat in vec4 v_ab, v_dims, v_color;
out vec4 frag;
void main() {
    vec2 d = v_ab.zw - v_ab.xy, q = p - v_ab.xy;
    float h = clamp(dot(q, d) / max(dot(d, d), 1e-4), 0.0, 1.0);
    float dist = length(q - d * h) - mix(v_dims.x, v_dims.y, h);
    float a = v_color.a * (1.0 - smoothstep(-v_dims.z, v_dims.z, dist));
    vec3 c = v_color.rgb;
    if (v_dims.w >= 0.0) {
        vec2 n = q / v_dims.x;
        vec3 normal = vec3(n, sqrt(max(0.0, 1.0 - dot(n, n))));
        float s = sin(v_dims.w), k = cos(v_dims.w);
        vec2 t = vec2(k * q.x + s * q.y, k * q.y - s * q.x) + 200.0;
        float bumps = noise(t * 0.16) * 0.6 + noise(t * 0.5) * 0.4 - 0.5;
        float light = dot(normal, normalize(vec3(-0.45, -0.75, 0.55))) + bumps * 0.45;
        c = mix(SHADE, LIGHT, smoothstep(-0.35, 0.75, light));
    }
    frag = vec4(c * a, a);
}";

const DRIFT_VS: &str = "
layout(location = 0) in vec4 v;
out vec2 p; out float depth, slope;
void main() { p = v.xy; depth = v.z; slope = v.w; gl_Position = place(v.xy); }";

const DRIFT_FS: &str = "
in vec2 p; in float depth, slope;
out vec4 frag;
void main() {
    float a = smoothstep(0.0, 1.5, depth);
    float lumps = noise(p * vec2(0.012, 0.03)) * 0.6 + noise(p * 0.09) * 0.25 + noise(p * 0.45) * 0.15;
    float light = 0.92 + slope * 0.4 * exp(-depth / 22.0) - smoothstep(0.0, 110.0, depth) * 0.55 + (lumps - 0.5) * 0.35;
    vec3 c = mix(SHADE, LIGHT, clamp(light, 0.0, 1.0));
    c += step(0.996, hash(floor(p * 0.7))) * 0.06;
    frag = vec4(min(c, 1.0) * a, a);
}";

pub struct Renderer {
    gl: glow::Context,
    shapes: glow::Program,
    drift: glow::Program,
}

impl Renderer {
    /// The GL context must be current, here and in `draw`.
    pub fn new(gl: glow::Context) -> Self {
        let program = |vs: &str, fs: &str| unsafe {
            let program = gl.create_program().unwrap();
            for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
                let shader = gl.create_shader(kind).unwrap();
                gl.shader_source(shader, &format!("{HEADER}{src}"));
                gl.compile_shader(shader);
                assert!(gl.get_shader_compile_status(shader), "{}", gl.get_shader_info_log(shader));
                gl.attach_shader(program, shader);
            }
            gl.link_program(program);
            assert!(gl.get_program_link_status(program), "{}", gl.get_program_info_log(program));
            program
        };
        let (shapes, drift) = (program(SHAPE_VS, SHAPE_FS), program(DRIFT_VS, DRIFT_FS));
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(gl.create_buffer().unwrap()));
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        }
        Renderer { gl, shapes, drift }
    }

    pub fn draw(&self, sim: &Sim, width: i32, height: i32) {
        unsafe {
            self.gl.viewport(0, 0, width, height);
            self.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        // Balls first, so that the drift hides the part sunk into it.
        self.draw_shapes(sim, &balls(sim));
        self.draw_drift(sim);
        self.draw_shapes(sim, &loose(sim));
    }

    fn start(&self, program: glow::Program, sim: &Sim, data: &[u8], attribs: u32, divisor: u32) {
        let gl = &self.gl;
        unsafe {
            gl.use_program(Some(program));
            gl.uniform_2_f32(gl.get_uniform_location(program, "view").as_ref(), sim.w, sim.h);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, data, glow::STREAM_DRAW);
            for i in 0..3 {
                if i < attribs {
                    gl.enable_vertex_attrib_array(i);
                    gl.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, attribs as i32 * 16, i as i32 * 16);
                    gl.vertex_attrib_divisor(i, divisor);
                } else {
                    gl.disable_vertex_attrib_array(i);
                }
            }
        }
    }

    fn draw_shapes(&self, sim: &Sim, shapes: &[Shape]) {
        // SAFETY: Shape is repr(C) and made of f32 only.
        let data = unsafe { std::slice::from_raw_parts(shapes.as_ptr().cast(), size_of_val(shapes)) };
        self.start(self.shapes, sim, data, 3, 1);
        unsafe { self.gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, shapes.len() as i32) };
    }

    fn draw_drift(&self, sim: &Sim) {
        let d = &sim.drift;
        let mut data = Vec::with_capacity(d.len() * 32);
        for (i, h) in d.iter().enumerate() {
            let (left, right) = (d[i.saturating_sub(3)], d[(i + 3).min(d.len() - 1)]);
            let (x, slope) = (i as f32 * COL, (right - left) / (6.0 * COL));
            for v in [x, sim.h - h, 0.0, slope, x, sim.h, *h, slope] {
                data.extend_from_slice(&v.to_ne_bytes());
            }
        }
        self.start(self.drift, sim, &data, 1, 0);
        unsafe { self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, d.len() as i32 * 2) };
    }
}
