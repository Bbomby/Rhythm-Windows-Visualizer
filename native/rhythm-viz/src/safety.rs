//! Flash safety for the desktop visualizer (feature `desktop`): a final pass over the finished
//! frame that keeps it within the WCAG 2.3.1 / ITU-R BT.1702 limits for general and red flashes
//! (no more than three flashes in any one second), whatever the presets, classic styles, layers,
//! blends and effects above it draw, at any frame rate.
//!
//! Definitions (WCAG 2.2): a *general flash* is a pair of opposing changes in relative luminance
//! of 10 % or more of the maximum where the darker image is below 0.80; a *red flash* is a pair
//! of opposing transitions involving a saturated red, where (R - G - B) changes by more than
//! 20 / 320 = 0.0625 (linear R, G, B). Flashes only count over an area: a quarter of a 10 degree
//! field, about a sixth by a sixth of the screen. So the limiter decides per *area* and corrects
//! per *cell* (96 cells across, about 20 px at 1080p), every frame, with the real `dt`:
//!
//! 1. *Area detector.* Around every cell (a sixth of the screen each way) it counts transitions
//!    of the area's average light, and moments when a fifth of the area's pixels change the same
//!    way at once (strobes behind detail, inverting patterns, shimmering textures). Pixels that
//!    change at different moments (moving lines, ordinary motion) do not count.
//! 2. *Strobe calming.* Where an area flashes more than ~2.5 times a second, its cells head for
//!    their recent average (0.2 s) and may only drift (0.5 per second in luminance, 0.3 in red,
//!    so a counted change takes at least 0.2 s): a strobe becomes the steady level the eye would
//!    average it to, not a slower strobe. Pixels there that strobe on their own are calmed the
//!    same way against the frame shown before.
//! 3. *Transition budget.* In an area that flashes at all, a cell may make a transition (0.08 in
//!    luminance, below the 0.10 of the definition; 0.05 in red) at most five times in any one
//!    second and never within 0.12 s of the last; while the budget is spent its level is held
//!    within 0.07 (red 0.045) of its last extreme: at most 2.5 flashes a second per cell.
//!
//! The pixels of a cell are mapped so that the cell's average becomes the level allowed: darker
//! by a gain, lighter by a lift towards white, both exact for the average and unable to clip,
//! so detail and motion inside a cell pass. After a reset (start, resize, turned back on) the
//! detectors start as if the picture strobed, so the first half second eases in. Musical pulses
//! up to two a second pass unchanged ([crate::stack] puts band pulses on every 2nd / 4th beat
//! at faster tempos). What the limiter cannot fix is fine flicker smaller than a fifth of an
//! area: by the definition that is not a flash.
//!
//! The analysis half of this module ([analyse]) measures frames the way the definition does, for
//! the flash test (`rhythm-viz-win --flash-test <dir>`).

use glow::HasContext;

/// Cells across the screen (rows follow the aspect ratio).
pub const GRID_W: i32 = 96;

const VS: &str = r#"#version 300 es
out vec2 uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const HEAD: &str = r#"#version 300 es
precision highp float;
precision highp int;
in vec2 uv;
uniform float u_dt;
uniform int u_reset;
vec3 lin(vec3 c) { return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(0.04045, c)); }
vec3 srgb(vec3 l) { l = clamp(l, 0.0, 1.0); return mix(l * 12.92, 1.055 * pow(l, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, l)); }
float lum(vec3 l) { return dot(l, vec3(0.2126, 0.7152, 0.0722)); }
float redq(vec3 l) { return max(0.0, l.r - l.g - l.b); }
// what the strobe detectors follow: luminance, plus red weighted to the same threshold
float sig(vec3 l) { return lum(l) + 1.6 * redq(l); }
float dtc() { return clamp(u_dt, 0.0, 0.25); }
// smoothing towards the recent average (0.25 s)
float ema() { return 1.0 - exp(-dtc() / 0.2); }
// 8-bit fallback: light square-root coded, ages over 0..4 s, rates over 0..16, signals over 0..3
#if FLOATTEX
vec3 decL(vec4 v) { return v.rgb; }
vec3 encL(vec3 v) { return v; }
float encU(float v) { return v; }
float decU(float v) { return v; }
float encA(float v) { return v; }
float decA(float v) { return v; }
float encR(float v) { return v; }
float decR(float v) { return v; }
float encV(float v) { return v; }
float decV(float v) { return v; }
#else
vec3 decL(vec4 v) { return v.rgb * v.rgb; }
vec3 encL(vec3 v) { return sqrt(clamp(v, 0.0, 1.0)); }
float encU(float v) { return sqrt(clamp(v, 0.0, 1.0)); }
float decU(float v) { return v * v; }
float encA(float v) { return clamp(v / 4.0, 0.0, 1.0); }
float decA(float v) { return v * 4.0; }
float encR(float v) { return clamp(v / 16.0, 0.0, 1.0); }
float decR(float v) { return v * 16.0; }
float encV(float v) { return clamp(v / 3.0, 0.0, 1.0); }
float decV(float v) { return v * 3.0; }
#endif
// transitions of a signal: returns 1 when one happened (ext and dir updated)
float track(float v, float th, inout float ext, inout float dir) {
    if (dir > 0.5) {
        if (v >= ext) ext = v; else if (ext - v >= th) { dir = 0.0; ext = v; return 1.0; }
    } else {
        if (v <= ext) ext = v; else if (v - ext >= th) { dir = 1.0; ext = v; return 1.0; }
    }
    return 0.0;
}
// after a reset the detectors start as if the picture strobed, so the first half second eases
// in instead of letting a strobe through while they learn
const float START_RATE = 7.0;
// strobing: from ~5 transitions a second (leaky count over 1 s)
float calmOf(float rate) { return smoothstep(4.0, 5.5, rate); }
"#;

/// Per-pixel transitions of the picture as drawn: ext, dir, age of the last transition, rate.
const PIX_FS: &str = r#"
uniform sampler2D u_raw;
uniform sampler2D u_p;
out vec4 o;
void main() {
    ivec2 c = ivec2(gl_FragCoord.xy);
    float v = sig(lin(texelFetch(u_raw, c, 0).rgb));
    if (u_reset != 0) {
        o = vec4(encV(v), 1.0, encA(9.0), encR(START_RATE));
        return;
    }
    vec4 st = texelFetch(u_p, c, 0);
    float ext = decV(st.x), dir = st.y, age = min(decA(st.z) + dtc(), 9.0), rate = decR(st.w) * exp(-dtc());
    if (track(v, 0.1, ext, dir) > 0.5) { age = 0.0; rate += 1.0; }
    o = vec4(encV(ext), dir, encA(age), encR(rate));
}
"#;

/// Average linear light of each cell (8 x 8 taps over its footprint), and the share of its
/// pixels that just got brighter / darker (a transition in the last 1/15 s).
const MEAN_FS: &str = r#"
uniform sampler2D u_raw;
uniform sampler2D u_pix;
uniform vec2 u_grid;
layout(location = 0) out vec4 o;
layout(location = 1) out vec4 o2;
void main() {
    vec2 cell = floor(gl_FragCoord.xy);
    vec3 acc = vec3(0.0);
    float up = 0.0, dn = 0.0;
    ivec2 psz = textureSize(u_pix, 0);
    for (int j = 0; j < 8; j++) {
        for (int i = 0; i < 8; i++) {
            vec2 f = (cell + (vec2(float(i), float(j)) + 0.5) / 8.0) / u_grid;
            acc += lin(texture(u_raw, f).rgb);
            vec4 p = texelFetch(u_pix, clamp(ivec2(f * vec2(psz)), ivec2(0), psz - 1), 0);
            if (decA(p.z) < 0.067) { if (p.y > 0.5) up += 1.0; else dn += 1.0; }
        }
    }
    o = vec4(encL(acc / 64.0), 1.0);
    o2 = vec4(up / 64.0, dn / 64.0, 0.0, 1.0);
}
"#;

/// Area flash detector, per cell, over the area around it (a sixth of the screen each way,
/// a quarter of a 10 degree field). An area flashes when its average light changes (a large
/// patch) or when a fifth of its pixels change the same way at the same moment (a pattern,
/// a strobe behind detail, a shimmering texture). Pixels that change at different moments
/// (moving lines, ordinary motion) do not add up to a flash and are left alone.
const DET_FS: &str = r#"
uniform sampler2D u_mean;
uniform sampler2D u_share; // share of pixels that just got brighter, darker
uniform sampler2D u_d1;   // average (linear rgb), -
uniform sampler2D u_d2;   // cell ext, dirs (cell + 2 area + 4 together), area ext, area rate
uniform sampler2D u_d3;   // together-rate, calm, budget on
layout(location = 0) out vec4 o1;
layout(location = 1) out vec4 o2;
layout(location = 2) out vec4 o3;
const float TOGETHER = 0.2;   // share of the area's pixels changing the same way at once
void main() {
    ivec2 c = ivec2(gl_FragCoord.xy);
    ivec2 gsz = textureSize(u_mean, 0);
    vec3 m = decL(texelFetch(u_mean, c, 0));
    float v = sig(m);
    ivec2 r = max(gsz / 12, ivec2(1));
    vec3 acc = vec3(0.0);
    float n = 0.0, up = 0.0, dn = 0.0;
    for (int j = -r.y; j <= r.y; j++) {
        for (int i = -r.x; i <= r.x; i++) {
            ivec2 q = clamp(c + ivec2(i, j), ivec2(0), gsz - 1);
            acc += decL(texelFetch(u_mean, q, 0));
            vec4 sh = texelFetch(u_share, q, 0);
            up += sh.x;
            dn += sh.y;
            n += 1.0;
        }
    }
    float va = sig(acc / n);
    if (u_reset != 0) {
        o1 = vec4(encL(m), 1.0);
        o2 = vec4(encV(v), 1.0, encV(va), encR(START_RATE));
        o3 = vec4(encR(START_RATE), 1.0, 1.0, 0.0);
        return;
    }
    vec4 d1 = texelFetch(u_d1, c, 0);
    vec4 d2 = texelFetch(u_d2, c, 0);
    vec4 d3 = texelFetch(u_d3, c, 0);
    vec3 avg = decL(d1);
    avg += (m - avg) * ema();
    float k = exp(-dtc());
    float dirs = floor(d2.y * 7.0 + 0.5);
    float dir = mod(dirs, 2.0), adir = mod(floor(dirs / 2.0), 2.0), tdir = floor(dirs / 4.0);
    float ext = decV(d2.x), aext = decV(d2.z), arate = decR(d2.w) * k, trate = decR(d3.x) * k;
    track(v, 0.1, ext, dir);
    arate += track(va, 0.1, aext, adir);
    if (tdir < 0.5 && up / n >= TOGETHER) { tdir = 1.0; trate += 1.0; }
    else if (tdir > 0.5 && dn / n >= TOGETHER) { tdir = 0.0; trate += 1.0; }
    float rate = max(arate, trate);
    o1 = vec4(encL(avg), 1.0);
    o2 = vec4(encV(ext), (dir + 2.0 * adir + 4.0 * tdir) / 7.0, encV(aext), encR(arate));
    // strobing area: calm; flashing at all (from ~1.25 a second): the transition budget applies
    o3 = vec4(encR(trate), calmOf(rate), step(2.5, rate), 0.0);
}
"#;

/// Cell limiter: the level shown, its extremes and the ages of its transitions.
const LIM_FS: &str = r#"
uniform sampler2D u_mean;
uniform sampler2D u_d1;
uniform sampler2D u_d3;   // together-rate, calm, transition budget on
uniform sampler2D u_s;    // shown level (linear rgb), pixel calming strength
uniform sampler2D u_e;    // ext luminance, dir (1 rising), ext red, dir red
uniform sampler2D u_a;    // ages of the last four transitions (newest first)
uniform sampler2D u_x;    // age of the fifth
layout(location = 0) out vec4 o_s;
layout(location = 1) out vec4 o_e;
layout(location = 2) out vec4 o_a;
layout(location = 3) out vec4 o_x;

const float TH = 0.08;     // counted luminance transition (the definition: 0.10)
const float HOLD = 0.07;   // how far a held level may move back
const float TQ = 0.05;     // counted red transition (the definition: 0.0625)
const float HOLDQ = 0.045;
const float BRIGHT = 0.8;  // both states above this: not a flash
const float MAX_N = 1.0;   // the fifth newest transition must be at least this old (s)
const float MIN_GAP = 0.12;
const float CALM_Y = 0.5;  // drift rates while the picture strobes (per second): a change of
const float CALM_Q = 0.3;  // 0.1 (red 0.0625) takes at least 0.2 s, at most 2.5 flashes a second

void main() {
    ivec2 c = ivec2(gl_FragCoord.xy);
    vec3 m = decL(texelFetch(u_mean, c, 0));
    if (u_reset != 0) {
        o_s = vec4(encL(m), 1.0);
        o_e = vec4(encU(lum(m)), 1.0, encU(redq(m)), 1.0);
        o_a = vec4(encA(9.0));
        o_x = vec4(encA(9.0), 0.0, 0.0, 0.0);
        return;
    }
    vec4 d1 = texelFetch(u_d1, c, 0);
    vec4 d3 = texelFetch(u_d3, c, 0);
    float calm = d3.y;
    // a strobing cell heads for its recent average instead of following the strobe
    vec3 tc = mix(m, decL(d1), calm);
    vec3 s = decL(texelFetch(u_s, c, 0));
    vec4 e = texelFetch(u_e, c, 0);
    float extY = decU(e.x), dirY = e.y, extQ = decU(e.z), dirQ = e.w;
    vec4 ar = texelFetch(u_a, c, 0);
    float dt = dtc();
    vec4 ages = min(vec4(decA(ar.x), decA(ar.y), decA(ar.z), decA(ar.w)) + dt, vec4(9.0));
    float a5 = min(decA(texelFetch(u_x, c, 0).x) + dt, 9.0);
    bool locked = d3.z > 0.5 && (a5 < MAX_N || ages.x < MIN_GAP);

    // luminance: allowed range for the new level
    float ys = lum(s), ym = lum(tc);
    float yLo = -1.0e9, yHi = 1.0e9;
    if (locked) {
        if (dirY > 0.5) yLo = min(extY - HOLD, BRIGHT);
        else if (extY < BRIGHT) yHi = extY + HOLD;
    }
    yLo = min(yLo, ys);
    yHi = max(yHi, ys);
    if (calm > 0.0) {
        float st = CALM_Y * dt / calm;
        yLo = max(yLo, ys - st);
        yHi = min(yHi, ys + st);
    }
    float yt = clamp(ym, yLo, yHi);
    float tY = abs(ym - ys) < 1.0e-6 ? 1.0 : clamp((yt - ys) / (ym - ys), 0.0, 1.0);

    // red: the same on max(0, R - G - B)
    float ds = s.r - s.g - s.b, dm = tc.r - tc.g - tc.b;
    float qs = max(ds, 0.0), qm = max(dm, 0.0);
    float qLo = -1.0e9, qHi = 1.0e9;
    if (locked) {
        if (dirQ > 0.5) qLo = extQ - HOLDQ; else qHi = extQ + HOLDQ;
    }
    qLo = min(qLo, qs);
    qHi = max(qHi, qs);
    if (calm > 0.0) {
        float st = CALM_Q * dt / calm;
        qLo = max(qLo, qs - st);
        qHi = min(qHi, qs + st);
    }
    float qt = clamp(qm, qLo, qHi);
    float tQ = (abs(qm - qs) < 1.0e-6 || abs(dm - ds) < 1.0e-6) ? 1.0 : clamp((max(qt, 0.0) - ds) / (dm - ds), 0.0, 1.0);

    vec3 sn = s + min(tY, tQ) * (tc - s);

    // count the transitions of the shown level
    float yn = lum(sn), qn = redq(sn);
    bool tr = false;
    if (dirY > 0.5) {
        if (yn >= extY) extY = yn; else if (extY - yn >= TH && yn < BRIGHT) { tr = true; dirY = 0.0; extY = yn; }
    } else {
        if (yn <= extY) extY = yn; else if (yn - extY >= TH && extY < BRIGHT) { tr = true; dirY = 1.0; extY = yn; }
    }
    if (track(qn, TQ, extQ, dirQ) > 0.5) tr = true;
    if (tr) {
        a5 = ages.w;
        ages = vec4(0.0, ages.x, ages.y, ages.z);
    }
    o_s = vec4(encL(sn), calm);
    o_e = vec4(encU(extY), dirY, encU(extQ), dirQ);
    o_a = vec4(encA(ages.x), encA(ages.y), encA(ages.z), encA(ages.w));
    o_x = vec4(encA(a5), 0.0, 0.0, 0.0);
}
"#;

/// The frame: each cell's average mapped to its held level, strobing pixels calmed.
const OUT_FS: &str = r#"
uniform sampler2D u_raw;
uniform sampler2D u_mean;
uniform sampler2D u_s;
uniform sampler2D u_pix;
uniform sampler2D u_prev;
uniform sampler2D u_pavg;
layout(location = 0) out vec4 o;
layout(location = 1) out vec4 o_avg;
const float CALM_PIX_Y = 0.5;
const float CALM_PIX_Q = 0.3;
void main() {
    ivec2 c = ivec2(gl_FragCoord.xy);
    vec3 p = lin(texelFetch(u_raw, c, 0).rgb);
    vec3 m = decL(texture(u_mean, uv));
    vec4 sa = texture(u_s, uv);
    vec3 s = decL(sa);
    vec3 dn = p * (s / max(m, vec3(1.0e-5)));
    vec3 up = 1.0 - (1.0 - p) * ((1.0 - s) / max(1.0 - m, vec3(1.0e-5)));
    vec3 r = clamp(mix(up, dn, step(s, m)), 0.0, 1.0);
    if (u_reset != 0) {
        o = vec4(srgb(r), 1.0);
        o_avg = vec4(encL(r), 1.0);
        return;
    }
    vec3 avg = decL(texelFetch(u_pavg, c, 0));
    avg += (r - avg) * ema();
    // pixel calming: pixels that strobe, in an area that flashes, drift towards their recent average
    float w = sa.a * calmOf(decR(texelFetch(u_pix, c, 0).w));
    if (w > 0.001) {
        vec3 q = lin(texelFetch(u_prev, c, 0).rgb);
        vec3 tp = mix(r, avg, w);
        float dt = dtc();
        float stY = CALM_PIX_Y * dt / w;
        float dy = abs(lum(tp) - lum(q));
        float tY = dy <= stY ? 1.0 : stY / dy;
        float stQ = CALM_PIX_Q * dt / w;
        float dd = abs((tp.r - tp.g - tp.b) - (q.r - q.g - q.b));
        float tQ = dd <= stQ ? 1.0 : stQ / dd;
        r = q + min(tY, tQ) * (tp - q);
    }
    o = vec4(srgb(r), 1.0);
    o_avg = vec4(encL(avg), 1.0);
}
"#;

/// A texture with its own framebuffer, or several textures on one framebuffer.
#[derive(Clone, Copy)]
struct Target {
    tex: [Option<glow::NativeTexture>; 4],
    fbo: glow::NativeFramebuffer,
}

impl Target {
    fn t(&self, i: usize) -> glow::NativeTexture {
        self.tex[i].expect("limiter texture")
    }
}

pub struct Limiter {
    gl: glow::Context,
    vao: glow::NativeVertexArray,
    p_pix: glow::NativeProgram,
    p_mean: glow::NativeProgram,
    p_det: glow::NativeProgram,
    p_lim: glow::NativeProgram,
    p_out: glow::NativeProgram,
    float: bool,
    size: (i32, i32),
    grid: (i32, i32),
    raw: Option<Target>,
    mean: Option<Target>,
    /// ping-pong pairs: pixel transitions, the frame shown (+ pixel average), area detector, cell limiter
    pix: [Option<Target>; 2],
    out: [Option<Target>; 2],
    det: [Option<Target>; 2],
    lim: [Option<Target>; 2],
    cur: usize,
    reset: bool,
    /// share of the picture being calmed, read back every half second
    calm: f32,
    calm_clock: f32,
}

fn bytemuck_f32(v: &mut [f32]) -> &mut [u8] {
    // f32 has no padding and any bit pattern is a valid u8
    unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, std::mem::size_of_val(v)) }
}

unsafe fn program(gl: &glow::Context, fs: &str) -> Result<glow::NativeProgram, String> {
    let v = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(v, VS);
    gl.compile_shader(v);
    if !gl.get_shader_compile_status(v) {
        return Err(gl.get_shader_info_log(v));
    }
    let f = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(f, fs);
    gl.compile_shader(f);
    if !gl.get_shader_compile_status(f) {
        return Err(format!("flash limiter shader: {}", gl.get_shader_info_log(f)));
    }
    let p = gl.create_program()?;
    gl.attach_shader(p, v);
    gl.attach_shader(p, f);
    gl.link_program(p);
    if !gl.get_program_link_status(p) {
        return Err(gl.get_program_info_log(p));
    }
    gl.delete_shader(v);
    gl.delete_shader(f);
    Ok(p)
}

/// Texture kinds: 8-bit colour, or state (half-float when the GPU can render to it).
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Color,
    State,
}

impl Limiter {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: glow::Context) -> Result<Limiter, String> {
        let float = gl.supported_extensions().iter().any(|e| e.contains("color_buffer_float") || e.contains("color_buffer_half_float"));
        let head = HEAD.replace("#if FLOATTEX", if float { "#if 1" } else { "#if 0" });
        let p_pix = program(&gl, &format!("{head}{PIX_FS}"))?;
        let p_mean = program(&gl, &format!("{head}{MEAN_FS}"))?;
        let p_det = program(&gl, &format!("{head}{DET_FS}"))?;
        let p_lim = program(&gl, &format!("{head}{LIM_FS}"))?;
        let p_out = program(&gl, &format!("{head}{OUT_FS}"))?;
        let vao = gl.create_vertex_array()?;
        Ok(Limiter {
            gl,
            vao,
            p_pix,
            p_mean,
            p_det,
            p_lim,
            p_out,
            float,
            size: (0, 0),
            grid: (0, 0),
            raw: None,
            mean: None,
            pix: [None, None],
            out: [None, None],
            det: [None, None],
            lim: [None, None],
            cur: 0,
            reset: true,
            calm: 0.0,
            calm_clock: 0.0,
        })
    }

    /// Start over (the next frame is taken as it is): after a gap, or when the limiter is turned on.
    pub fn reset(&mut self) {
        self.reset = true;
    }

    pub fn uses_float(&self) -> bool {
        self.float
    }

    /// How much of the picture the limiter is calming (0..1, updated twice a second): a preset
    /// that keeps it high flashes by itself.
    pub fn calm_share(&self) -> f32 {
        self.calm
    }

    unsafe fn read_calm(&mut self, det: Target) {
        let gl = &self.gl;
        let (gw, gh) = self.grid;
        let n = (gw * gh) as usize;
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(det.fbo));
        gl.read_buffer(glow::COLOR_ATTACHMENT2);
        let sum: f32 = if self.float {
            let mut px = vec![0f32; n * 4];
            gl.read_pixels(0, 0, gw, gh, glow::RGBA, glow::FLOAT, glow::PixelPackData::Slice(Some(bytemuck_f32(&mut px))));
            px.chunks(4).map(|c| c[1]).sum()
        } else {
            let mut px = vec![0u8; n * 4];
            gl.read_pixels(0, 0, gw, gh, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
            px.chunks(4).map(|c| c[1] as f32 / 255.0).sum()
        };
        gl.read_buffer(glow::COLOR_ATTACHMENT0);
        self.calm = (sum / n as f32).clamp(0.0, 1.0);
    }

    unsafe fn free(&self, t: Option<Target>) {
        if let Some(t) = t {
            for x in t.tex.iter().flatten() {
                self.gl.delete_texture(*x);
            }
            self.gl.delete_framebuffer(t.fbo);
        }
    }

    /// A framebuffer with one texture per kind given (attachments 0, 1, ...).
    unsafe fn target(&self, w: i32, h: i32, kinds: &[Kind]) -> Result<Target, String> {
        let gl = &self.gl;
        let fbo = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        let mut tex = [None; 4];
        let mut bufs = Vec::new();
        for (i, k) in kinds.iter().enumerate() {
            let t = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            if *k == Kind::State && self.float {
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA16F as i32, w, h, 0, glow::RGBA, glow::HALF_FLOAT, glow::PixelUnpackData::Slice(None));
            } else {
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            }
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0 + i as u32, glow::TEXTURE_2D, Some(t), 0);
            tex[i] = Some(t);
            bufs.push(glow::COLOR_ATTACHMENT0 + i as u32);
        }
        gl.draw_buffers(&bufs);
        let st = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        let out = Target { tex, fbo };
        if st != glow::FRAMEBUFFER_COMPLETE {
            self.free(Some(out));
            return Err(format!("flash limiter target incomplete ({st:#x})"));
        }
        Ok(out)
    }

    unsafe fn ensure(&mut self, w: i32, h: i32) -> Result<(), String> {
        use Kind::*;
        if self.size != (w, h) {
            for t in [self.raw.take(), self.pix[0].take(), self.pix[1].take(), self.out[0].take(), self.out[1].take()] {
                self.free(t);
            }
            self.raw = Some(self.target(w, h, &[Color])?);
            for k in 0..2 {
                self.pix[k] = Some(self.target(w, h, &[State])?);
                self.out[k] = Some(self.target(w, h, &[Color, State])?);
            }
            self.size = (w, h);
            self.reset = true;
        }
        let gw = GRID_W;
        let gh = ((GRID_W as f32 * h as f32 / w.max(1) as f32).round() as i32).clamp(8, 160);
        if self.grid != (gw, gh) {
            for t in [self.mean.take(), self.det[0].take(), self.det[1].take(), self.lim[0].take(), self.lim[1].take()] {
                self.free(t);
            }
            self.mean = Some(self.target(gw, gh, &[State, State])?);
            for k in 0..2 {
                self.det[k] = Some(self.target(gw, gh, &[State, State, State])?);
                self.lim[k] = Some(self.target(gw, gh, &[State, State, State, State])?);
            }
            self.grid = (gw, gh);
            self.reset = true;
        }
        Ok(())
    }

    unsafe fn bind(&self, prog: glow::NativeProgram, unit: u32, name: &str, tex: glow::NativeTexture) {
        self.gl.active_texture(glow::TEXTURE0 + unit);
        self.gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        let l = self.gl.get_uniform_location(prog, name);
        self.gl.uniform_1_i32(l.as_ref(), unit as i32);
    }

    /// Run `prog` into `dst` (`w` x `h`) with the given textures and the frame's dt / reset.
    unsafe fn pass(&self, prog: glow::NativeProgram, dst: glow::NativeFramebuffer, w: i32, h: i32, texs: &[(&str, glow::NativeTexture)], dt: f32) {
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst));
        gl.viewport(0, 0, w, h);
        gl.use_program(Some(prog));
        for (i, (n, t)) in texs.iter().enumerate() {
            self.bind(prog, i as u32, n, *t);
        }
        let l = gl.get_uniform_location(prog, "u_dt");
        gl.uniform_1_f32(l.as_ref(), dt);
        let l = gl.get_uniform_location(prog, "u_reset");
        gl.uniform_1_i32(l.as_ref(), self.reset as i32);
        let l = gl.get_uniform_location(prog, "u_grid");
        gl.uniform_2_f32(l.as_ref(), self.grid.0 as f32, self.grid.1 as f32);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }

    /// Limit the frame in the default framebuffer (`w` x `h`) in place. `dt` is the real time
    /// since the last frame. Returns an error when the GPU could not run the pass: the caller
    /// must then not show the frame as it is.
    pub fn apply(&mut self, dt: f32, w: i32, h: i32) -> Result<(), String> {
        if w < 16 || h < 16 {
            return Ok(());
        }
        unsafe {
            self.ensure(w, h)?;
            let gl = &self.gl;
            let raw = self.raw.unwrap();
            let mean = self.mean.unwrap();
            let (c, n) = (self.cur, 1 - self.cur);
            let (pix0, pix1) = (self.pix[c].unwrap(), self.pix[n].unwrap());
            let (out0, out1) = (self.out[c].unwrap(), self.out[n].unwrap());
            let (det0, det1) = (self.det[c].unwrap(), self.det[n].unwrap());
            let (lim0, lim1) = (self.lim[c].unwrap(), self.lim[n].unwrap());
            let (gw, gh) = self.grid;
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::STENCIL_TEST);
            gl.disable(glow::CULL_FACE);
            gl.color_mask(true, true, true, true);
            // 1. the frame as drawn
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(raw.fbo));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_vertex_array(Some(self.vao));
            // 2. pixel transitions
            self.pass(self.p_pix, pix1.fbo, w, h, &[("u_raw", raw.t(0)), ("u_p", pix0.t(0))], dt);
            // 3. cell averages and their share of pixels changing now
            self.pass(self.p_mean, mean.fbo, gw, gh, &[("u_raw", raw.t(0)), ("u_pix", pix1.t(0))], dt);
            // 4. area flash detector
            self.pass(self.p_det, det1.fbo, gw, gh, &[("u_mean", mean.t(0)), ("u_share", mean.t(1)), ("u_d1", det0.t(0)), ("u_d2", det0.t(1)), ("u_d3", det0.t(2))], dt);
            // 5. cell limiter
            let lim_in = [("u_mean", mean.t(0)), ("u_d1", det1.t(0)), ("u_d3", det1.t(2)), ("u_s", lim0.t(0)), ("u_e", lim0.t(1)), ("u_a", lim0.t(2)), ("u_x", lim0.t(3))];
            self.pass(self.p_lim, lim1.fbo, gw, gh, &lim_in, dt);
            // 6. the limited frame (kept for the next frame's pixel calming), then on screen
            let out_in = [("u_raw", raw.t(0)), ("u_mean", mean.t(0)), ("u_s", lim1.t(0)), ("u_pix", pix1.t(0)), ("u_prev", out0.t(0)), ("u_pavg", out0.t(1))];
            self.pass(self.p_out, out1.fbo, w, h, &out_in, dt);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(out1.fbo));
            gl.read_buffer(glow::COLOR_ATTACHMENT0);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.bind_vertex_array(None);
            gl.active_texture(glow::TEXTURE0);
            gl.viewport(0, 0, w, h);
            self.cur = n;
            self.reset = false;
            self.calm_clock += dt;
            let err = gl.get_error();
            if err != glow::NO_ERROR {
                self.reset = true;
                return Err(format!("flash limiter GL error {err:#x}"));
            }
            if self.calm_clock >= 0.5 {
                self.calm_clock = 0.0;
                self.read_calm(det1);
                self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            }
        }
        Ok(())
    }
}

impl Drop for Limiter {
    fn drop(&mut self) {
        unsafe {
            for p in [self.p_pix, self.p_mean, self.p_det, self.p_lim, self.p_out] {
                self.gl.delete_program(p);
            }
            self.gl.delete_vertex_array(self.vao);
            let all = [self.raw, self.mean, self.pix[0], self.pix[1], self.out[0], self.out[1], self.det[0], self.det[1], self.lim[0], self.lim[1]];
            for t in all {
                self.free(t);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Flash analysis (CPU), used by the flash test to measure frames before and after the limiter.

/// One analysed frame: linear R, G, B averaged over blocks of a `bw` x `bh` grid.
pub struct Frame {
    pub rgb: Vec<[f32; 3]>,
}

fn lin(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Average RGBA8 pixels (bottom-up rows, `w` x `h`) into a `bw` x `bh` grid of linear light.
pub fn downsample(px: &[u8], w: usize, h: usize, bw: usize, bh: usize) -> Frame {
    let lut: Vec<f32> = (0..=255u8).map(lin).collect();
    let mut acc = vec![[0f32; 3]; bw * bh];
    let mut n = vec![0u32; bw * bh];
    for y in 0..h {
        let by = (y * bh / h).min(bh - 1);
        for x in 0..w {
            let bx = (x * bw / w).min(bw - 1);
            let i = (y * w + x) * 4;
            let k = by * bw + bx;
            acc[k][0] += lut[px[i] as usize];
            acc[k][1] += lut[px[i + 1] as usize];
            acc[k][2] += lut[px[i + 2] as usize];
            n[k] += 1;
        }
    }
    for (a, c) in acc.iter_mut().zip(n) {
        let c = c.max(1) as f32;
        a[0] /= c;
        a[1] /= c;
        a[2] /= c;
    }
    Frame { rgb: acc }
}

/// Transition times (seconds) of a signal by the WCAG definitions: luminance changes of
/// `th` (0.10) where the darker state is below 0.8, or red changes of 0.0625 in max(0, R-G-B)
/// with one state a saturated red (R / (R + G + B) >= 0.8).
pub fn transitions(series: &[[f32; 3]], times: &[f32], red: bool) -> Vec<f32> {
    events(series, red).iter().map(|e| times[e.0]).collect()
}

/// Transitions as (frame index, +1 brighter / -1 darker).
pub fn events(series: &[[f32; 3]], red: bool) -> Vec<(usize, i32)> {
    let mut out = Vec::new();
    let Some(first) = series.first() else { return out };
    let val = |c: &[f32; 3]| if red { (c[0] - c[1] - c[2]).max(0.0) } else { 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] };
    let sat = |c: &[f32; 3]| {
        let s = c[0] + c[1] + c[2];
        s > 1e-4 && c[0] / s >= 0.8
    };
    let (mut ext, mut ext_c, mut dir) = (val(first), *first, 0i32);
    for (i, c) in series.iter().enumerate().skip(1) {
        let v = val(c);
        let counts = |a: f32, b: f32| if red { (a - b).abs() > 0.0625 && (sat(c) || sat(&ext_c)) } else { (a - b).abs() >= 0.1 && a.min(b) < 0.8 };
        match dir {
            0 => {
                if counts(v, ext) {
                    dir = if v > ext { 1 } else { -1 };
                    out.push((i, dir));
                    ext = v;
                    ext_c = *c;
                }
            }
            1 => {
                if v >= ext {
                    ext = v;
                    ext_c = *c;
                } else if counts(v, ext) {
                    dir = -1;
                    out.push((i, dir));
                    ext = v;
                    ext_c = *c;
                }
            }
            _ => {
                if v <= ext {
                    ext = v;
                    ext_c = *c;
                } else if counts(v, ext) {
                    dir = 1;
                    out.push((i, dir));
                    ext = v;
                    ext_c = *c;
                }
            }
        }
    }
    out
}

/// Most flashes (pairs of opposing transitions) in any one-second window.
pub fn max_flashes(times: &[f32]) -> f32 {
    let mut best = 0usize;
    let mut j = 0;
    for i in 0..times.len() {
        while times[i] - times[j] >= 1.0 {
            j += 1;
        }
        best = best.max(i - j + 1);
    }
    best as f32 / 2.0
}

/// Flash measurements of a run of frames.
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// whole picture: flashes per second (general, red)
    pub frame: (f32, f32),
    /// worst block of a sixth by a sixth of the screen (a quarter of a 10 degree field)
    pub region: (f32, f32),
    /// worst 10 degree field (a third by a third of the screen): flashes per second, counting a
    /// transition when at least a quarter of the field changes the same way at the same time
    /// (within 1/15 s). Scattered changes (moving lines, fine motion) do not add up to a flash.
    pub area: f32,
}

impl Report {
    pub fn fails(&self) -> bool {
        self.frame.0 > 3.0 || self.frame.1 > 3.0 || self.region.0 > 3.0 || self.region.1 > 3.0 || self.area > 3.0
    }
}

/// `times`: when each frame was shown (seconds).
pub fn analyse(frames: &[Frame], times: &[f32], bw: usize, bh: usize) -> Report {
    let mut r = Report::default();
    if frames.is_empty() {
        return r;
    }
    let mean = |x0: usize, y0: usize, x1: usize, y1: usize| -> Vec<[f32; 3]> {
        frames
            .iter()
            .map(|f| {
                let mut a = [0f32; 3];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let c = f.rgb[y * bw + x];
                        a[0] += c[0];
                        a[1] += c[1];
                        a[2] += c[2];
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)).max(1) as f32;
                [a[0] / n, a[1] / n, a[2] / n]
            })
            .collect()
    };
    let whole = mean(0, 0, bw, bh);
    r.frame = (max_flashes(&transitions(&whole, times, false)), max_flashes(&transitions(&whole, times, true)));
    // regions: a sixth of the screen each way, stepped by a twelfth
    let (rw, rh) = ((bw / 6).max(1), (bh / 6).max(1));
    let (sx, sy) = ((bw / 12).max(1), (bh / 12).max(1));
    let mut y = 0;
    while y + rh <= bh {
        let mut x = 0;
        while x + rw <= bw {
            let s = mean(x, y, x + rw, y + rh);
            r.region.0 = r.region.0.max(max_flashes(&transitions(&s, times, false)));
            r.region.1 = r.region.1.max(max_flashes(&transitions(&s, times, true)));
            x += sx;
        }
        y += sy;
    }
    // area: concurrent changes over a quarter of a 10-degree field
    for red in [false, true] {
        let ev: Vec<Vec<(usize, i32)>> = (0..bw * bh)
            .map(|k| {
                let s: Vec<[f32; 3]> = frames.iter().map(|f| f.rgb[k]).collect();
                events(&s, red)
            })
            .collect();
        let (ww, wh) = ((bw / 3).max(1), (bh / 3).max(1));
        let nf = frames.len();
        let mut y0 = 0;
        while y0 + wh <= bh {
            let mut x0 = 0;
            while x0 + ww <= bw {
                let mut up = vec![0f32; nf];
                let mut dn = vec![0f32; nf];
                for y in y0..y0 + wh {
                    for x in x0..x0 + ww {
                        for &(f, d) in &ev[y * bw + x] {
                            if d > 0 {
                                up[f] += 1.0;
                            } else {
                                dn[f] += 1.0;
                            }
                        }
                    }
                }
                let cells = (ww * wh) as f32;
                // changes that started within the last 1/15 s, and after the field's last transition
                let mut out = Vec::new();
                let (mut j, mut since, mut last) = (0usize, 0usize, 0i32);
                for i in 0..nf {
                    while times[i] - times[j] > 1.0 / 15.0 {
                        j += 1;
                    }
                    let from = j.max(since);
                    let su: f32 = up[from..=i].iter().sum();
                    let sd: f32 = dn[from..=i].iter().sum();
                    if su / cells >= 0.25 && last != 1 {
                        last = 1;
                        since = i + 1;
                        out.push(times[i]);
                    } else if sd / cells >= 0.25 && last != -1 {
                        last = -1;
                        since = i + 1;
                        out.push(times[i]);
                    }
                }
                r.area = r.area.max(max_flashes(&out));
                x0 += (bw / 12).max(1);
            }
            y0 += (bh / 12).max(1);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_a_strobe() {
        // 12 Hz black / white for 2 s at 60 fps: 24 flashes a second
        let s: Vec<[f32; 3]> = (0..120).map(|i| if (i as f32 / 60.0 * 24.0) as i32 % 2 == 0 { [1.0; 3] } else { [0.0; 3] }).collect();
        let t: Vec<f32> = (0..240).map(|i| i as f32 / 60.0).collect();
        let f = max_flashes(&transitions(&s, &t, false));
        assert!(f >= 11.0, "{f}");
        // a slow pulse (1 Hz) is one flash a second
        let p: Vec<[f32; 3]> = (0..240).map(|i| [0.5 + 0.3 * (i as f32 / 60.0 * std::f32::consts::TAU).sin(); 3]).collect();
        assert!(max_flashes(&transitions(&p, &t, false)) <= 1.5);
        // bright changes above 0.8 are not flashes
        let b: Vec<[f32; 3]> = (0..120).map(|i| if i % 2 == 0 { [1.0; 3] } else { [0.85; 3] }).collect();
        assert_eq!(max_flashes(&transitions(&b, &t, false)), 0.0);
        // saturated red against black is a red flash
        let r: Vec<[f32; 3]> = (0..120).map(|i| if (i / 3) % 2 == 0 { [1.0, 0.0, 0.0] } else { [0.0; 3] }).collect();
        assert!(max_flashes(&transitions(&r, &t, true)) >= 9.0);
    }
}
