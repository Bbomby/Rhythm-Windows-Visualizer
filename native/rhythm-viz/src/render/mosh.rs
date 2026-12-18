//! Datamosh on hard bass hits: a frozen copy of the picture is pushed along the motion of what is
//! playing (block motion vectors, as a broken video stream would), then eased back to the live picture.
//! Works on the finished frame in the default framebuffer; the flash limiter runs after it.

use glow::HasContext;

const VS: &str = r#"#version 300 es
layout(location=0) in vec2 a_pos;
out vec2 v_uv;
void main() { v_uv = a_pos * 0.5 + 0.5; gl_Position = vec4(a_pos, 0.0, 1.0); }
"#;

/// Block motion (Lucas-Kanade over a 4x4 grid of the block), one texel per block, encoded v/32 + 0.5.
const FS_MV: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_cur;
uniform sampler2D u_prev;
uniform vec2 u_px;      // one screen pixel in uv
uniform float u_block;  // block size in pixels
out vec4 o;
float luma(sampler2D t, vec2 uv) { return dot(texture(t, uv).rgb, vec3(0.299, 0.587, 0.114)); }
void main() {
    vec2 c = v_uv;
    float a = 0.0, b = 0.0, d = 0.0, ex = 0.0, ey = 0.0;
    for (int j = 0; j < 4; j++) for (int i = 0; i < 4; i++) {
        vec2 p = c + (vec2(float(i), float(j)) - 1.5) * u_px * u_block * 0.25;
        float ix = (luma(u_cur, p + vec2(u_px.x * 2.0, 0.0)) - luma(u_cur, p - vec2(u_px.x * 2.0, 0.0))) * 0.25;
        float iy = (luma(u_cur, p + vec2(0.0, u_px.y * 2.0)) - luma(u_cur, p - vec2(0.0, u_px.y * 2.0))) * 0.25;
        float it = luma(u_cur, p) - luma(u_prev, p);
        a += ix * ix; b += ix * iy; d += iy * iy; ex -= ix * it; ey -= iy * it;
    }
    float det = a * d - b * b;
    vec2 v = abs(det) > 1e-6 ? vec2(d * ex - b * ey, a * ey - b * ex) / det : vec2(0.0);
    v = clamp(v, vec2(-15.0), vec2(15.0));
    o = vec4(v / 32.0 + 0.5, 0.0, 1.0);
}
"#;

/// The moshed picture: the held picture moved along the block motion, with a trace of the live one bleeding in.
const FS_MOSH: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_held;
uniform sampler2D u_cur;
uniform sampler2D u_mv;
uniform vec2 u_px;
uniform float u_gain;
uniform float u_bleed;
out vec4 o;
void main() {
    // whole-pixel moves of a nearest-sampled picture: blocks slide and tear but never blur toward grey
    vec2 v = floor((texture(u_mv, v_uv).xy - 0.5) * 32.0 * u_gain + 0.5);
    vec2 uv = v_uv - v * u_px;
    vec3 held = texture(u_held, uv).rgb;
    o = vec4(mix(held, texture(u_cur, v_uv).rgb, u_bleed), 1.0);
}
"#;

const FS_MIX: &str = r#"#version 300 es
precision mediump float;
in vec2 v_uv;
uniform sampler2D u_a;
uniform sampler2D u_b;
uniform float u_t;
out vec4 o;
void main() { o = vec4(mix(texture(u_a, v_uv).rgb, texture(u_b, v_uv).rgb, u_t), 1.0); }
"#;

#[derive(Clone, Copy)]
struct Target {
    tex: glow::NativeTexture,
    fbo: glow::NativeFramebuffer,
    w: i32,
    h: i32,
}

pub const BLOCK: i32 = 16;

pub struct Mosh {
    gl: glow::Context,
    vao: glow::NativeVertexArray,
    p_mv: glow::NativeProgram,
    p_mosh: glow::NativeProgram,
    p_mix: glow::NativeProgram,
    cur: Option<Target>,
    prev: Option<Target>,
    held: [Option<Target>; 2],
    mv: Option<Target>,
    ping: usize,
    have_prev: bool,
    active: bool,
}

unsafe fn program(gl: &glow::Context, fs: &str) -> Result<glow::NativeProgram, String> {
    let compile = |kind: u32, src: &str| -> Result<glow::NativeShader, String> {
        let s = gl.create_shader(kind)?;
        gl.shader_source(s, src);
        gl.compile_shader(s);
        if !gl.get_shader_compile_status(s) {
            return Err(gl.get_shader_info_log(s));
        }
        Ok(s)
    };
    let (v, f) = (compile(glow::VERTEX_SHADER, VS)?, compile(glow::FRAGMENT_SHADER, fs)?);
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

unsafe fn target(gl: &glow::Context, old: Option<Target>, w: i32, h: i32, nearest: bool) -> Option<Target> {
    if let Some(t) = old {
        if t.w == w && t.h == h {
            return Some(t);
        }
        gl.delete_framebuffer(t.fbo);
        gl.delete_texture(t.tex);
    }
    let tex = gl.create_texture().ok()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
    let f = if nearest { glow::NEAREST } else { glow::LINEAR } as i32;
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, f);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, f);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    let fbo = gl.create_framebuffer().ok()?;
    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
    Some(Target { tex, fbo, w, h })
}

impl Mosh {
    /// # Safety
    /// GL context current.
    pub unsafe fn new(gl: glow::Context) -> Result<Mosh, String> {
        let p_mv = program(&gl, FS_MV)?;
        let p_mosh = program(&gl, FS_MOSH)?;
        let p_mix = program(&gl, FS_MIX)?;
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let quad: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, std::slice::from_raw_parts(quad.as_ptr() as *const u8, 32), glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
        gl.bind_vertex_array(None);
        Ok(Mosh { gl, vao, p_mv, p_mosh, p_mix, cur: None, prev: None, held: [None, None], mv: None, ping: 0, have_prev: false, active: false })
    }

    fn bind(&self, unit: u32, p: glow::NativeProgram, name: &str, t: Target) {
        unsafe {
            self.gl.active_texture(glow::TEXTURE0 + unit);
            self.gl.bind_sampler(unit, None);
            self.gl.bind_texture(glow::TEXTURE_2D, Some(t.tex));
            self.gl.uniform_1_i32(self.gl.get_uniform_location(p, name).as_ref(), unit as i32);
        }
    }

    fn draw(&self, dst: Option<glow::NativeFramebuffer>, w: i32, h: i32) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, dst);
            self.gl.viewport(0, 0, w, h);
            self.gl.bind_vertex_array(Some(self.vao));
            self.gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            self.gl.bind_vertex_array(None);
        }
    }

    /// Mosh the frame in the default framebuffer by `amount` (0 = untouched). Call every frame, so
    /// the previous frame is known when a hit comes.
    pub fn apply(&mut self, amount: f32, w: i32, h: i32) -> Result<(), String> {
        let gl = &self.gl;
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            self.cur = target(gl, self.cur, w, h, false);
            self.prev = target(gl, self.prev, w, h, false);
            let (Some(cur), Some(prev)) = (self.cur, self.prev) else { return Err("datamosh: no render targets".into()) };
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(cur.fbo));
            gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);

            if amount > 0.002 && self.have_prev {
                self.held[0] = target(gl, self.held[0], w, h, true);
                self.held[1] = target(gl, self.held[1], w, h, true);
                self.mv = target(gl, self.mv, (w / BLOCK).max(1), (h / BLOCK).max(1), true);
                let (Some(h0), Some(h1), Some(mv)) = (self.held[self.ping], self.held[1 - self.ping], self.mv) else {
                    return Err("datamosh: no render targets".into());
                };
                if !self.active {
                    // the hit: freeze the picture as it is now
                    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(cur.fbo));
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(h0.fbo));
                    gl.blit_framebuffer(0, 0, w, h, 0, 0, w, h, glow::COLOR_BUFFER_BIT, glow::NEAREST);
                    self.active = true;
                }
                let px = [1.0 / w as f32, 1.0 / h as f32];
                // block motion of the live picture
                gl.use_program(Some(self.p_mv));
                self.bind(0, self.p_mv, "u_cur", cur);
                self.bind(1, self.p_mv, "u_prev", prev);
                gl.uniform_2_f32(gl.get_uniform_location(self.p_mv, "u_px").as_ref(), px[0], px[1]);
                gl.uniform_1_f32(gl.get_uniform_location(self.p_mv, "u_block").as_ref(), BLOCK as f32);
                self.draw(Some(mv.fbo), mv.w, mv.h);
                // push the held picture along it
                gl.use_program(Some(self.p_mosh));
                self.bind(0, self.p_mosh, "u_held", h0);
                self.bind(1, self.p_mosh, "u_cur", cur);
                self.bind(2, self.p_mosh, "u_mv", mv);
                gl.uniform_2_f32(gl.get_uniform_location(self.p_mosh, "u_px").as_ref(), px[0], px[1]);
                gl.uniform_1_f32(gl.get_uniform_location(self.p_mosh, "u_gain").as_ref(), 1.0);
                gl.uniform_1_f32(gl.get_uniform_location(self.p_mosh, "u_bleed").as_ref(), 0.08);
                self.draw(Some(h1.fbo), w, h);
                // onto the screen, eased by amount
                gl.use_program(Some(self.p_mix));
                self.bind(0, self.p_mix, "u_a", cur);
                self.bind(1, self.p_mix, "u_b", h1);
                gl.uniform_1_f32(gl.get_uniform_location(self.p_mix, "u_t").as_ref(), amount.clamp(0.0, 1.0));
                self.draw(None, w, h);
                self.ping = 1 - self.ping;
            } else {
                self.active = false;
            }
            // this frame is the next one's previous
            self.cur = Some(prev);
            self.prev = Some(cur);
            self.have_prev = true;
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Ok(())
    }
}

/// When to mosh: a really hard bass hit (bass at least twice its average and 1.5x its recent level), at most
/// every 8 beats; holds for half a beat, then eases back over three quarters of a beat.
#[derive(Default)]
pub struct MoshTrigger {
    pub amount: f32,
    since: f32,
    slow_bass: f32,
    hold: f32,
    was_pulse: f32,
}

impl MoshTrigger {
    /// `bass_rel`: bass against its running average (MilkDrop's bass_att style, about 1 = average).
    /// `beat` is Some(beat envelope 0..1) when hits must land on the beat grid (flash safety).
    pub fn step(&mut self, dt: f32, bass_rel: f32, bpm: f32, beat: Option<f32>, strength: f32) -> f32 {
        let dt = dt.clamp(0.0, 0.1);
        let beat_s = 60.0 / bpm.clamp(60.0, 200.0);
        self.since += dt;
        self.slow_bass += (bass_rel - self.slow_bass) * (1.0 - (-dt / 4.0).exp());
        let hard = bass_rel > 2.0 && bass_rel > self.slow_bass * 1.5;
        let on_beat = match beat {
            Some(p) => {
                let rising = p > 0.85 && self.was_pulse <= 0.85;
                self.was_pulse = p;
                rising
            }
            None => true,
        };
        if strength > 0.0 && hard && on_beat && self.since > beat_s * 8.0 {
            self.since = 0.0;
            self.hold = beat_s * 0.5;
            self.amount = 1.0;
        } else if self.hold > 0.0 {
            self.hold -= dt;
        } else {
            self.amount = (self.amount - dt / (beat_s * 0.75)).max(0.0);
        }
        self.amount * strength.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fires_on_hard_bass_only_and_not_every_beat() {
        let mut t = MoshTrigger::default();
        let dt = 1.0 / 60.0;
        // settle on ordinary bass
        for _ in 0..600 {
            assert_eq!(t.step(dt, 1.0, 140.0, None, 1.0), 0.0);
        }
        // a hard hit fires
        assert!(t.step(dt, 2.2, 140.0, None, 1.0) > 0.99);
        // and a second hard hit right after does not re-fire (cooldown); it decays to 0 within a second (hold a beat, ease a beat)
        let mut last = 1.0;
        for _ in 0..60 {
            last = t.step(dt, 1.0, 140.0, None, 1.0);
        }
        assert_eq!(last, 0.0);
        assert_eq!(t.step(dt, 2.2, 140.0, None, 1.0), 0.0);
        // strength 0 = off
        let mut off = MoshTrigger::default();
        for _ in 0..600 {
            off.step(dt, 1.0, 140.0, None, 0.0);
        }
        assert_eq!(off.step(dt, 2.5, 140.0, None, 0.0), 0.0);
    }

    #[test]
    fn waits_for_the_beat_under_flash_safety() {
        let mut t = MoshTrigger::default();
        let dt = 1.0 / 60.0;
        for _ in 0..600 {
            t.step(dt, 1.0, 140.0, Some(0.0), 1.0);
        }
        assert_eq!(t.step(dt, 2.2, 140.0, Some(0.2), 1.0), 0.0); // hard, but between beats
        assert!(t.step(dt, 2.2, 140.0, Some(0.95), 1.0) > 0.99); // on the beat
    }
}
