//! Layer stack for the desktop visualizer (feature `desktop`): the phone's multi-layer mixer
//! (`jni_api.rs` `State` + `nativeRender`) without JNI, so Rhythm for Windows and rhythm-viz-win
//! draw the same scenes as the phone: a base preset plus up to 11 layers (MilkDrop presets or
//! classic styles), each with blend, opacity, band gate, entry fade and mapping, then chromatic
//! aberration over the mix.
//!
//! Every frame finishes with the flash limiter ([crate::safety]) unless [Stack::safety] is off,
//! and with it on, band-reactive pulses (layer gates, mapping and classic kick) land on the
//! beat grid, at most two pulses a second (every 2nd or 4th beat at fast tempos).
//!
//! Video layers (kind 2) are not drawn here: the phone decodes them with MediaCodec into an
//! external texture; the desktop has no decoder for them yet, so they are skipped.

use crate::audio::MilkAnalyzer;
use crate::engine::{Engine, EngineConfig};
use crate::preset;
use crate::render::classic::{self, ClassicAudio, ClassicRenderer};
use crate::render::mixer::{self, BlendVis, LayerMix, MapAudio, Mixer};
use crate::render::Renderer;
use crate::safety::Limiter;

pub const MAX_LAYERS: usize = 12;

/// Mapping of a layer (any kind): render::mapping id, 1..6 detail, tempo sync, speed, twist, depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub fx: i32,
    pub detail: i32,
    pub sync: bool,
    pub speed: f32,
    pub twist: f32,
    pub depth: f32,
}

impl Default for Mapping {
    fn default() -> Self {
        Mapping { fx: 0, detail: 4, sync: true, speed: 1.0, twist: 0.0, depth: 1.0 }
    }
}

/// Settings of one layer (mirrors the phone's `LayerSpec` minus the entry rule, which the app runs).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerParams {
    /// 0 MilkDrop preset, 1 classic style, 2 video (not drawn on desktop)
    pub kind: i32,
    pub style: i32,
    pub blend: i32,
    pub opacity: f32,
    /// 0 always, 1 bass, 2 mids, 3 treble
    pub band: i32,
    pub band_amount: f32,
    pub visible: bool,
    pub map: Mapping,
}

impl Default for LayerParams {
    fn default() -> Self {
        LayerParams { kind: 0, style: 0, blend: mixer::BLEND_KEY, opacity: 0.9, band: 0, band_amount: 0.0, visible: true, map: Mapping::default() }
    }
}

struct Layer {
    engine: Engine,
    renderer: Option<Renderer>,
    classic: Option<ClassicRenderer>,
    p: LayerParams,
    gate: f32,
    vis: f32,
    /// video layer (kind 2): the clip being decoded and the texture its frames go to
    #[cfg(windows)]
    clip: Option<crate::render::video_desk::Clip>,
    #[cfg(windows)]
    vtex: Option<crate::render::video_desk::VideoTex>,
}

impl Layer {
    fn new(mesh: (usize, usize)) -> Layer {
        Layer {
            engine: Engine::new(EngineConfig { mesh_w: mesh.0, mesh_h: mesh.1 }),
            renderer: None,
            classic: None,
            p: LayerParams::default(),
            gate: 1.0,
            vis: 0.0,
            #[cfg(windows)]
            clip: None,
            #[cfg(windows)]
            vtex: None,
        }
    }
}

pub type GlLoader = Box<dyn Fn() -> glow::Context>;

pub struct Stack {
    layers: Vec<Layer>,
    pub master: MilkAnalyzer,
    mixer: Option<Mixer>,
    gl: GlLoader,
    mesh: (usize, usize),
    max_tex: i32,
    pub fade_secs: f32,
    pub preset_secs: f32,
    screen: (i32, i32),
    resize_pending: bool,
    pub fps: f32,
    scene_scale: f32,
    scene_check: u32,
    pub log: Vec<String>,
    /// chromatic aberration intensity (0 = off) and the smoothed per-channel amounts
    pub chroma: f32,
    chroma_amp: [f32; 3],
    time: f32,
    classic_audio: ClassicAudio,
    pub palette: [[f32; 3]; 2],
    beat_env: f32,
    bpm: f32,
    beat_clock: f32,
    /// Flash limiter on the finished frame (on unless the host turns it off).
    pub safety: bool,
    limiter: Option<Limiter>,
    limiter_failed: bool,
    safety_was: bool,
    /// beat position from the song's beat grid (Rhythm's live.txt), when known
    grid_beats: Option<f64>,
    /// beat-grid pulse envelope and the per-band level it is scaled by
    pulse: f32,
    pulse_amp: [f32; 3],
    band_slow: [f32; 3],
    bass_was_up: bool,
    onset_quiet: f32,
    /// the song's cover art, given to every MilkDrop layer made later too
    art: Option<(Vec<u8>, i32, i32)>,
    /// datamosh on hard bass hits, 0 = off .. 1 = full (before the flash limiter)
    pub mosh_strength: f32,
    mosh: Option<crate::render::mosh::Mosh>,
    mosh_failed: bool,
    mosh_trigger: crate::render::mosh::MoshTrigger,
    /// testing (rhythm-viz-win --mosh-test): mosh fully, whatever the music does
    pub mosh_force: bool,
    /// the phone's blend effects mirror: echo 0..1, echo repeat time (s), reverb 0..1 (set from live.txt)
    pub blend_fx: [f32; 3],
    blend_now: [f32; 2],
    echo_clock: f32,
}

impl Stack {
    /// `gl` makes a fresh glow context for the current GL context (each renderer owns one).
    pub fn new(gl: GlLoader, max_tex: i32) -> Stack {
        let mesh = (48, 36);
        let mut base = Layer::new(mesh);
        base.p.blend = mixer::BLEND_NORMAL;
        base.p.opacity = 1.0;
        Stack {
            layers: vec![base],
            master: MilkAnalyzer::new(),
            mixer: None,
            gl,
            mesh,
            max_tex: max_tex.clamp(256, 2048),
            fade_secs: 2.0,
            preset_secs: 30.0,
            screen: (0, 0),
            resize_pending: false,
            fps: 60.0,
            scene_scale: 1.0,
            scene_check: 0,
            log: Vec::new(),
            chroma: 0.0,
            chroma_amp: [0.0; 3],
            time: 0.0,
            classic_audio: ClassicAudio::new(),
            palette: [[0.55, 0.65, 1.0], [1.0, 0.45, 0.8]],
            beat_env: 0.0,
            bpm: 120.0,
            beat_clock: 0.0,
            safety: true,
            limiter: None,
            limiter_failed: false,
            safety_was: false,
            grid_beats: None,
            pulse: 0.0,
            pulse_amp: [0.0; 3],
            band_slow: [0.0; 3],
            bass_was_up: false,
            onset_quiet: 0.0,
            art: None,
            mosh_strength: 1.0,
            mosh: None,
            mosh_failed: false,
            mosh_trigger: Default::default(),
            mosh_force: false,
            blend_fx: [0.0, 0.375, 0.0],
            blend_now: [0.0; 2],
            echo_clock: 0.0,
        }
    }

    pub fn len(&self) -> usize {
        self.layers.len()
    }

    /// Per-layer feedback resolution: the quality budget is shared between layers.
    fn layer_tex(&self) -> i32 {
        let n = self.layers.len().max(1) as f32;
        ((self.max_tex as f32 / n.sqrt()).round() as i32).clamp(320, 2048)
    }

    /// Grow / shrink the stack (1..=12). The GL context must be current (dropped layers free GL objects).
    pub fn set_layer_count(&mut self, n: usize) {
        let n = n.clamp(1, MAX_LAYERS);
        self.layers.truncate(n);
        while self.layers.len() < n {
            let l = Layer::new(self.mesh);
            self.layers.push(l);
        }
        let tex = self.layer_tex();
        for l in self.layers.iter_mut() {
            if let Some(r) = l.renderer.as_mut() {
                r.max_tex = tex;
            }
        }
        self.resize_pending = true;
    }

    pub fn params(&self, i: usize) -> Option<&LayerParams> {
        self.layers.get(i).map(|l| &l.p)
    }

    pub fn set_params(&mut self, i: usize, p: LayerParams) {
        if let Some(l) = self.layers.get_mut(i) {
            let mut p = p;
            p.kind = p.kind.clamp(0, 2);
            p.style = p.style.clamp(0, classic::STYLE_COUNT - 1);
            p.opacity = p.opacity.clamp(0.0, 1.0);
            p.band = p.band.clamp(0, 3);
            p.band_amount = p.band_amount.clamp(0.0, 1.0);
            p.map.fx = p.map.fx.clamp(0, crate::render::mapping::MAP_COUNT - 1);
            p.map.detail = p.map.detail.clamp(1, 6);
            p.map.speed = p.map.speed.clamp(0.0, 4.0);
            p.map.twist = p.map.twist.clamp(-1.0, 1.0);
            p.map.depth = p.map.depth.clamp(0.5, 2.0);
            l.p = p;
        }
    }

    pub fn set_visible(&mut self, i: usize, v: bool) {
        if let Some(l) = self.layers.get_mut(i) {
            l.p.visible = v;
        }
    }

    /// Play a video clip in layer `i` (kind 2), or none. A clip Windows can't decode leaves the layer empty
    /// and is reported once through the log.
    #[cfg(windows)]
    pub fn load_video(&mut self, i: usize, path: Option<&std::path::Path>) {
        let Some(l) = self.layers.get_mut(i) else { return };
        if l.clip.as_ref().map(|c| Some(c.path.as_path()) == path).unwrap_or(path.is_none()) {
            return;
        }
        l.clip = path.map(crate::render::video_desk::Clip::open);
        if let Some(v) = l.vtex.as_mut() {
            v.has_frame = false;
        }
    }

    /// Show a still picture in layer `i` (kind 2, drawn like a video frame), fading in. `rgba` is top row first.
    #[cfg(windows)]
    pub fn load_image(&mut self, i: usize, rgba: &[u8], w: i32, h: i32) {
        self.ensure_renderer(i);
        let Some(l) = self.layers.get_mut(i) else { return };
        l.clip = None;
        let mut data = rgba.to_vec();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2); // the video shader reads BGRA
        }
        if let Some(v) = l.vtex.as_mut() {
            v.upload(&crate::render::video_desk::Frame { data, w, h, pts: 0.0 });
        }
        l.vis = 0.0;
    }

    /// Load a MilkDrop preset into layer `i`; returns the engine's warnings.
    pub fn load_preset(&mut self, i: usize, name: &str, text: &str) -> Vec<String> {
        let secs = self.preset_secs as f64;
        let Some(l) = self.layers.get_mut(i) else { return vec!["no such layer".into()] };
        l.engine.set_preset_duration(secs);
        l.engine.load(preset::parse(name, text))
    }

    pub fn has_preset(&self, i: usize) -> bool {
        self.layers.get(i).map(|l| l.engine.current.is_some()).unwrap_or(false)
    }

    pub fn set_tempo(&mut self, bpm: f32) {
        if (40.0..=250.0).contains(&bpm) {
            self.bpm = bpm;
        }
    }

    /// Where the song is on its beat grid (beats since a known beat), or None without a grid.
    pub fn set_grid(&mut self, beats: Option<f64>) {
        self.grid_beats = beats;
    }

    /// Pulses land on every n-th beat so that they come at most twice a second.
    fn pulse_every(&self) -> i64 {
        if self.bpm <= 125.0 {
            1
        } else if self.bpm <= 250.0 {
            2
        } else {
            4
        }
    }

    /// Cover art for presets that sample it (Album Mosaic and others), on every MilkDrop layer.
    pub fn set_album_art(&mut self, rgba: Vec<u8>, w: i32, h: i32) {
        for l in self.layers.iter_mut() {
            if let Some(r) = l.renderer.as_mut() {
                r.set_album_art(rgba.clone(), w, h);
            }
        }
        self.art = Some((rgba, w, h));
    }

    /// Create the GPU side of a layer (GL context current).
    fn ensure_renderer(&mut self, i: usize) {
        #[cfg(windows)]
        if self.layers[i].p.kind == 2 {
            if self.layers[i].vtex.is_none() {
                match unsafe { crate::render::video_desk::VideoTex::new((self.gl)()) } {
                    Ok(v) => self.layers[i].vtex = Some(v),
                    Err(e) => self.log.push(format!("video layer init failed: {e}")),
                }
            }
            return;
        }
        if self.layers[i].p.kind == 1 {
            if self.layers[i].classic.is_none() {
                match unsafe { ClassicRenderer::new((self.gl)()) } {
                    Ok(c) => self.layers[i].classic = Some(c),
                    Err(e) => self.log.push(format!("classic init failed: {e}")),
                }
            }
            return;
        }
        if self.layers[i].p.kind != 0 || self.layers[i].renderer.is_some() {
            return;
        }
        let tex = self.layer_tex();
        match unsafe { Renderer::new((self.gl)()) } {
            Ok(mut r) => {
                r.fade_secs = self.fade_secs;
                r.max_tex = tex;
                if let Some((d, w, h)) = self.art.clone() {
                    r.set_album_art(d, w, h);
                }
                if self.screen.0 > 0 {
                    let _ = r.resize(self.screen.0, self.screen.1);
                }
                self.layers[i].renderer = Some(r);
                self.layers[i].engine.out.generation = self.layers[i].engine.out.generation.wrapping_add(1);
            }
            Err(e) => self.log.push(format!("layer {i} renderer init failed: {e}")),
        }
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.screen = (w.max(1), h.max(1));
        let tex = self.layer_tex();
        for l in self.layers.iter_mut() {
            if let Some(r) = l.renderer.as_mut() {
                r.max_tex = tex;
                if let Err(e) = r.resize(w, h) {
                    self.log.push(format!("resize failed: {e}"));
                }
            }
        }
    }

    /// Draw one frame into the default framebuffer (GL context current), flash-limited unless
    /// [Stack::safety] is off.
    pub fn render(&mut self, dt: f32, at: Option<i64>, playing: bool) {
        self.draw_layers(dt, at, playing);
        self.apply_mosh(dt);
        if self.safety {
            self.apply_safety(dt);
        } else {
            self.safety_was = false;
        }
    }

    /// Datamosh on really hard bass (render/mosh.rs): on the beat grid while flash safety is on.
    fn apply_mosh(&mut self, dt: f32) {
        if self.mosh_strength <= 0.0 || self.mosh_failed {
            self.mosh_trigger.amount = 0.0;
            return;
        }
        let beat = if self.safety { Some(self.pulse) } else { None };
        let mut amount = self.mosh_trigger.step(dt, self.master.frame.imm_rel[0], self.bpm, beat, self.mosh_strength);
        if self.mosh_force {
            amount = 1.0;
        }
        if self.mosh.is_none() {
            match unsafe { crate::render::mosh::Mosh::new((self.gl)()) } {
                Ok(m) => self.mosh = Some(m),
                Err(e) => {
                    self.mosh_failed = true;
                    self.log.push(format!("datamosh unavailable: {e}"));
                    return;
                }
            }
        }
        let (sw, sh) = self.screen;
        if let Some(m) = self.mosh.as_mut() {
            if let Err(e) = m.apply(amount, sw, sh) {
                self.log.push(e);
                self.mosh_failed = true;
            }
        }
    }

    /// The flash limiter over what is in the default framebuffer. If it cannot run, the frame
    /// is replaced by black rather than shown unchecked.
    pub fn apply_safety(&mut self, dt: f32) {
        let (sw, sh) = self.screen;
        if self.limiter.is_none() && !self.limiter_failed {
            match unsafe { Limiter::new((self.gl)()) } {
                Ok(l) => {
                    self.log.push(format!("flash limiter on ({} cell state)", if l.uses_float() { "half-float" } else { "8-bit" }));
                    self.limiter = Some(l);
                }
                Err(e) => {
                    self.limiter_failed = true;
                    self.log.push(format!("flash limiter unavailable, showing black: {e}"));
                }
            }
        }
        let ok = match self.limiter.as_mut() {
            Some(l) => {
                if !self.safety_was {
                    l.reset();
                }
                match l.apply(dt, sw, sh) {
                    Ok(()) => true,
                    Err(e) => {
                        self.log.push(e);
                        false
                    }
                }
            }
            None => false,
        };
        self.safety_was = true;
        if !ok {
            let gl = (self.gl)();
            unsafe {
                use glow::HasContext;
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.disable(glow::SCISSOR_TEST);
                gl.clear_color(0.0, 0.0, 0.0, 1.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
        }
    }

    /// Share of the picture the flash limiter is calming (0 when it is off).
    pub fn calm_share(&self) -> f32 {
        if self.safety {
            self.limiter.as_ref().map(|l| l.calm_share()).unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// Advance the beat clock (phase-locked to the beat grid, else to bass onsets) and the
    /// beat-grid pulse.
    fn step_beats(&mut self, dt: f32, imm: [f32; 3]) {
        let dt = dt.clamp(0.0, 0.1);
        let old = self.beat_clock as f64 * 2.0;
        let mut beats = old + dt as f64 * self.bpm as f64 / 60.0;
        let wrap = |e: f64| e - e.round();
        if let Some(g) = self.grid_beats {
            let err = wrap(g - beats);
            beats += err * (dt as f64 * 4.0).min(1.0);
        } else {
            // no grid: nudge the phase towards bass onsets
            self.onset_quiet += dt;
            let up = imm[0] > 1.35;
            if up && !self.bass_was_up && self.onset_quiet > 0.2 {
                self.onset_quiet = 0.0;
                beats += wrap(beats.round() - beats) * 0.25;
            }
            self.bass_was_up = up;
        }
        for b in 0..3 {
            let g = ((imm[b] - 0.7) / 1.3).clamp(0.0, 1.0);
            self.band_slow[b] += (g - self.band_slow[b]) * (1.0 - (-dt / 0.25).exp());
        }
        let every = self.pulse_every();
        if beats.floor() > old.floor() && (beats.floor() as i64).rem_euclid(every) == 0 {
            self.pulse = 1.0;
            for b in 0..3 {
                self.pulse_amp[b] = (self.band_slow[b] * 1.6).clamp(0.0, 1.0);
            }
        }
        self.pulse *= (-dt / 0.14).exp();
        self.beat_clock = (beats / 2.0) as f32;
    }

    /// Draw the layers into the default framebuffer, without the flash limiter.
    pub fn draw_layers(&mut self, dt: f32, at: Option<i64>, playing: bool) {
        let inst = 1.0 / dt.max(0.001);
        self.fps = self.fps * 0.95 + inst * 0.05;
        if self.resize_pending {
            self.resize_pending = false;
            let (w, h) = self.screen;
            for l in self.layers.iter_mut() {
                if let Some(r) = l.renderer.as_mut() {
                    let _ = r.resize(w, h);
                }
            }
        }
        if self.mixer.is_none() {
            match unsafe { Mixer::new((self.gl)()) } {
                Ok(m) => self.mixer = Some(m),
                Err(e) => self.log.push(format!("mixer init failed: {e}")),
            }
        }
        for i in 0..self.layers.len() {
            self.ensure_renderer(i);
        }
        self.master.update(at, playing, self.fps);
        let frame = self.master.frame.clone();
        let n = self.layers.len();
        let (sw, sh) = self.screen;
        self.time += dt;
        let use_chroma = self.chroma > 0.001 && self.mixer.is_some();
        if use_chroma {
            let scale = self.chroma * (sw.max(sh) as f32 / 1000.0).max(1.0);
            let shape = |rel: f32, p: f32, base: f32, k: f32| (base + ((rel - 0.8) / 1.0).clamp(0.0, 1.5).powf(p) * k) * scale;
            let target = [shape(frame.imm_rel[0], 1.5, 1.0, 7.0), shape(frame.imm_rel[1], 1.4, 0.6, 4.0), shape(frame.imm_rel[2], 1.3, 0.8, 6.0)];
            for c in 0..3 {
                let per_frame: f32 = if target[c] > self.chroma_amp[c] { 0.55 } else { 0.12 };
                let k = 1.0 - (1.0 - per_frame).powf(dt.clamp(0.0, 0.1) * 60.0);
                self.chroma_amp[c] += (target[c] - self.chroma_amp[c]) * k;
            }
        }
        // echo trails and reverb smear follow the mix's blend effects, easing out when the blend ends (as on the phone)
        let ease = (dt.max(0.0) * 2.5).min(1.0);
        self.blend_now[0] += (self.blend_fx[0] - self.blend_now[0]) * ease;
        self.blend_now[1] += (self.blend_fx[2] - self.blend_now[1]) * ease;
        let mut blend_vis = BlendVis::default();
        if self.mixer.is_some() && (self.blend_now[0] > 0.002 || self.blend_now[1] > 0.002) {
            let period = self.blend_fx[1].clamp(0.06, 1.0);
            self.echo_clock += dt.max(0.0);
            let snap = self.blend_now[0] > 0.002 && self.echo_clock >= period;
            if snap {
                self.echo_clock = if self.echo_clock >= period * 2.0 { 0.0 } else { self.echo_clock - period };
            }
            blend_vis = BlendVis { echo: self.blend_now[0], snap, pulse: (1.0 - self.echo_clock / period).clamp(0.0, 1.0), reverb: self.blend_now[1] };
        }
        let use_blend_vis = blend_vis.echo > 0.002 || blend_vis.reverb > 0.002;
        let use_mixer = self.mixer.is_some() && (n > 1 || use_chroma || use_blend_vis || self.layers.first().map(|l| l.p.map.fx != 0).unwrap_or(false));
        let mut mix: Vec<LayerMix> = Vec::with_capacity(n);
        if self.layers.iter().any(|l| l.p.kind == 1 || l.p.map.fx != 0) {
            self.classic_audio.update(&frame, dt);
        }
        let safe = self.safety;
        if safe {
            self.step_beats(dt, frame.imm_rel);
            // the kick the mapping and classic styles pulse with: on the beat grid
            self.beat_env = self.pulse * self.pulse_amp[0].max(0.35 * self.band_slow[0]);
        } else {
            self.beat_clock += dt.clamp(0.0, 0.1) * self.bpm / 120.0;
            self.beat_env = (self.beat_env * (-dt.clamp(0.0, 0.1) / 0.18).exp()).max(((frame.imm_rel[0] - 1.25) / 0.75).clamp(0.0, 1.0));
        }
        let (pulse, pulse_amp, band_slow) = (self.pulse, self.pulse_amp, self.band_slow);
        #[cfg(windows)]
        let video_pulse = (self.beat_env * 0.8).clamp(0.0, 1.0);
        let beats = self.beat_clock * 2.0;
        self.classic_audio.sync[1] = beats.fract();
        self.classic_audio.sync[2] = self.beat_env;
        self.classic_audio.sync[3] = beats.floor() % 1024.0;
        let side_dims = {
            let k = (self.layer_tex() as f32 / sw.max(sh).max(1) as f32).min(1.0);
            (((sw as f32) * k).round().max(16.0) as i32, ((sh as f32) * k).round().max(16.0) as i32)
        };
        let heavy_on = use_mixer && self.layers.iter().any(|l| l.p.kind == 1 && l.vis > 0.004 && classic::is_heavy(l.p.style));
        if heavy_on {
            self.scene_check += 1;
            if self.scene_check >= 45 {
                self.scene_check = 0;
                if self.fps < 42.0 && self.scene_scale > 0.28 {
                    self.scene_scale = (self.scene_scale * (self.fps / 55.0).sqrt().clamp(0.6, 0.9)).max(0.28);
                }
            }
        }
        let scene_dims = {
            let q = |v: i32| (((v as f32 * self.scene_scale) / 8.0).round() as i32 * 8).max(16);
            (q(side_dims.0), q(side_dims.1))
        };
        let (time, beat_clock) = (self.time, self.beat_clock);
        for i in 0..n {
            let target = if use_mixer {
                let (tw, th) = if self.layers[i].p.kind == 0 {
                    self.layers[i].renderer.as_ref().map(|r| (r.tex_w.max(16), r.tex_h.max(16))).unwrap_or((16, 16))
                } else if self.layers[i].p.kind == 1 && classic::is_heavy(self.layers[i].p.style) {
                    scene_dims
                } else {
                    side_dims
                };
                self.mixer.as_mut().and_then(|m| m.target(i, tw, th).ok())
            } else {
                None
            };
            let l = &mut self.layers[i];
            let vt = if i == 0 || l.p.visible { 1.0 } else { 0.0 };
            l.vis += (vt - l.vis) * (1.0 - (-dt / 0.45).exp());
            if i == 0 {
                l.vis = 1.0;
            }
            if vt == 0.0 && l.vis < 0.004 {
                continue;
            }
            let rel = match l.p.band {
                1 => frame.imm_rel[0],
                2 => frame.imm_rel[1],
                3 => frame.imm_rel[2],
                _ => 1.0,
            };
            let g = if l.p.band == 0 {
                1.0
            } else if safe {
                // follows the band's level smoothly, jumps only on the beat grid
                let b = (l.p.band - 1) as usize;
                (0.7 * band_slow[b]).max(pulse * pulse_amp[b]).clamp(0.0, 1.0)
            } else {
                ((rel - 0.7) / 1.3).clamp(0.0, 1.0)
            };
            let target_gate = 1.0 - l.p.band_amount + l.p.band_amount * g;
            let per_frame: f32 = if target_gate > l.gate { 0.6 } else { 0.15 };
            l.gate += (target_gate - l.gate) * (1.0 - (1.0 - per_frame).powf(dt.clamp(0.0, 0.1) * 60.0));
            let m = l.p.map;
            let map_time = m.speed * if m.sync { beat_clock } else { time * (0.85 + 0.1 * (i % 4) as f32) + i as f32 * 3.7 };
            let (blend, opacity) = (l.p.blend, l.p.opacity * l.gate * l.vis);
            let lm = move |auto_exposure: bool| LayerMix {
                target: i,
                blend,
                opacity,
                auto_exposure,
                video: false,
                map: m.fx,
                detail: m.detail,
                map_time,
                twist: m.twist,
                depth: m.depth,
            };
            let out = target.as_ref().map(|t| (t.fbo, t.w, t.h));
            match l.p.kind {
                1 => {
                    let Some(c) = l.classic.as_mut() else { continue };
                    c.render(l.p.style, &self.classic_audio, self.palette, time, out, (sw, sh));
                    self.log.extend(c.log.drain(..));
                    if use_mixer {
                        mix.push(lm(false));
                    }
                }
                0 => {
                    let Some(r) = l.renderer.as_mut() else { continue };
                    let (tw, th) = (r.tex_w.max(16) as usize, r.tex_h.max(16) as usize);
                    l.engine.step_with(dt as f64, at, playing, tw, th, Some(&frame));
                    if l.engine.current.is_none() {
                        continue;
                    }
                    r.output = out;
                    r.render(&mut l.engine);
                    self.log.extend(r.log.drain(..));
                    if use_mixer {
                        mix.push(lm(true));
                    }
                }
                #[cfg(windows)]
                2 => {
                    let Some(v) = l.vtex.as_mut() else { continue };
                    // a clip, or a still picture already uploaded (load_image)
                    if let Some(c) = l.clip.as_mut() {
                        if let Some(f) = c.update(dt) {
                            v.upload(&f);
                        }
                        if let Some(e) = c.error.take() {
                            self.log.push(format!("video {}: {e}", c.path.display()));
                        }
                    }
                    if !v.has_frame {
                        continue;
                    }
                    // the phone's bass pulse (brightness and zoom); on the beat grid while flash safety is on
                    let vp = if safe { video_pulse } else { ((frame.imm_rel[0] - 0.8) / 1.4).clamp(0.0, 1.0) };
                    v.render(out, (sw, sh), vp);
                    if use_mixer {
                        let mut m = lm(true);
                        m.video = true;
                        mix.push(m);
                    }
                }
                _ => {}
            }
        }
        if use_mixer {
            let chroma = if use_chroma { Some([self.chroma_amp[0], self.chroma_amp[1], self.chroma_amp[2], self.time]) } else { None };
            if let Some(m) = self.mixer.as_mut() {
                m.parallax = [0.0, 0.0, 0.0];
                m.blend_vis = blend_vis;
                let lv = self.classic_audio.lvl;
                m.draw(&mix, sw, sh, chroma, MapAudio { bands: [lv[0], lv[1], lv[2]], beat: self.beat_env });
                if let Some(e) = m.last_error.take() {
                    self.log.push(e);
                }
            }
        }
    }
}
