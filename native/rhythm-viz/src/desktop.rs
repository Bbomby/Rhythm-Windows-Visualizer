//! Desktop visualizer window (feature `desktop`): winit + glutin OpenGL ES 3, the phone's layer
//! stack ([crate::stack]) following the scene Rhythm for Windows shows ([crate::live]).
//!
//! * standalone (`rhythm-viz-win`): audio from WASAPI loopback of the default output device.
//! * embedded (`spawn_embedded`, used by Rhythm for Windows): the host pushes the PCM it plays
//!   into `audio::ring()`, so it also works in exclusive mode where loopback hears nothing.
//!   Closing the window only hides it; `VizHandle::show` brings it back.
//!
//! Keys: Space / Right = next preset, Left = previous, F or F11 = full screen on/off, Esc = close.

use std::ffi::CString;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, Version};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::audio;
use crate::live::Live;
use crate::stack::{Mapping, Stack};

pub struct Opts {
    pub presets: PathBuf,
    pub secs: f64,
    pub windowed: bool,
    /// window title until the first preset names it ("Rhythm Visualizer - <preset>")
    pub title: String,
    /// testing: read the scene from this file instead of %APPDATA%\\Rhythm\\visualizer\\live.txt
    pub live: Option<PathBuf>,
    /// testing: save the picture as a .bmp after `shot_secs` seconds, then quit
    pub shot: Option<PathBuf>,
    pub shot_secs: f32,
    /// Rhythm's own window only: live.txt may turn the flash limiter off. Never set for
    /// rhythm-viz-win, the window the stream captures: there it is always on.
    pub allow_unsafe: bool,
    /// testing: render `test_secs` at a fixed 60 fps, measure flashes before and after the
    /// limiter and write report.txt and strip.bmp into this folder, then quit
    pub flash_test: Option<PathBuf>,
    /// test picture instead of the presets: bw12, red10, quad15, checker12, pulse120 (or "")
    pub pattern: String,
    pub test_secs: f32,
    /// frame rate of the flash test: 0 = real time (needed for scenes that follow the music),
    /// else a simulated fixed rate
    pub test_fps: f32,
    /// testing: force a datamosh hit this many seconds in (0 = off), to see it without music
    pub mosh_test: f32,
}

impl Opts {
    pub fn new(presets: PathBuf) -> Opts {
        Opts {
            presets,
            secs: 30.0,
            windowed: false,
            title: "Rhythm Visualizer".into(),
            live: None,
            shot: None,
            shot_secs: 8.0,
            allow_unsafe: false,
            flash_test: None,
            pattern: String::new(),
            mosh_test: 0.0,
            test_secs: 5.0,
            test_fps: 0.0,
        }
    }
}

/// Options from the command line (standalone exe).
pub fn parse_opts() -> Opts {
    let mut o = Opts::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../app/src/main/assets/visualizer/presets"));
    // next to the exe wins over the source tree (for a copied build)
    if let Ok(exe) = std::env::current_exe() {
        let p = exe.with_file_name("presets");
        if p.is_dir() {
            o.presets = p;
        }
    }
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        match x.as_str() {
            "--presets" => o.presets = a.next().map(PathBuf::from).unwrap_or(o.presets),
            "--secs" => o.secs = a.next().and_then(|v| v.parse().ok()).unwrap_or(o.secs),
            "--windowed" => o.windowed = true,
            "--title" => o.title = a.next().unwrap_or(o.title),
            "--live" => o.live = a.next().map(PathBuf::from),
            "--shot" => o.shot = a.next().map(PathBuf::from),
            "--shot-secs" => o.shot_secs = a.next().and_then(|v| v.parse().ok()).unwrap_or(o.shot_secs),
            "--mosh-test" => o.mosh_test = a.next().and_then(|v| v.parse().ok()).unwrap_or(2.0),
            "--flash-test" => o.flash_test = a.next().map(PathBuf::from),
            "--pattern" => o.pattern = a.next().unwrap_or_default(),
            "--test-secs" => o.test_secs = a.next().and_then(|v| v.parse().ok()).unwrap_or(o.test_secs),
            "--test-fps" => o.test_fps = a.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).clamp(0.0, 240.0),
            _ => {}
        }
    }
    o
}

/// Every preset the visualizer can use: the built-in set, the packs copied from the phone
/// (`%APPDATA%\\Rhythm\\visualizer-phone\\presets`, packs included) and the desktop's own
/// `%APPDATA%\\Rhythm\\visualizer\\presets`. Paths only; a preset is read when it is shown.
pub fn preset_catalog(builtin: &PathBuf) -> Vec<PathBuf> {
    let mut v = Vec::new();
    collect_milk(builtin, &mut v, false);
    for d in crate::live::user_preset_dirs() {
        collect_milk(&d, &mut v, true);
    }
    v
}

fn collect_milk(dir: &std::path::Path, out: &mut Vec<PathBuf>, recurse: bool) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    items.sort();
    for p in items {
        if p.is_dir() {
            if recurse {
                collect_milk(&p, out, true);
            }
            continue;
        }
        let ok = p.extension().map(|x| x.eq_ignore_ascii_case("milk")).unwrap_or(false);
        let s = p.to_string_lossy();
        // Album Mosaic needs the cover art: kept in the catalog, walked only while Rhythm gives it (see step_preset)
        if ok && !s.contains("Template") {
            out.push(p);
        }
    }
}

/// Name and text of a preset file. MilkDrop presets are often Windows-1252: bytes that are not
/// valid UTF-8 are read as Latin-1, as the phone does.
pub fn read_preset(p: &std::path::Path) -> Option<(String, String)> {
    let b = std::fs::read(p).ok()?;
    let name = p.file_stem()?.to_string_lossy().into_owned();
    let text = match String::from_utf8(b) {
        Ok(t) => t,
        Err(e) => e.into_bytes().iter().map(|&c| c as char).collect(),
    };
    Some((name, text))
}

/// Loopback capture of the default output device into the visualizer's audio ring.
pub fn start_loopback() -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("no output device")?;
    let sup = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = sup.sample_format();
    let cfg: cpal::StreamConfig = sup.config();
    let ch = cfg.channels as usize;
    let sr = cfg.sample_rate;
    let err = |e| eprintln!("loopback error: {e}");
    let stream = match fmt {
        cpal::SampleFormat::F32 => dev.build_input_stream(
            cfg,
            move |d: &[f32], _: &cpal::InputCallbackInfo| {
                if let Ok(mut r) = audio::ring().lock() {
                    r.push_f32(d, ch, sr.into(), -1);
                }
            },
            err,
            None,
        ),
        cpal::SampleFormat::I16 => dev.build_input_stream(
            cfg,
            move |d: &[i16], _: &cpal::InputCallbackInfo| {
                if let Ok(mut r) = audio::ring().lock() {
                    r.push_i16(d, ch, sr.into(), -1);
                }
            },
            err,
            None,
        ),
        f => return Err(format!("unsupported sample format {f:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

struct Gfx {
    window: Window,
    surface: Surface<WindowSurface>,
    ctx: PossiblyCurrentContext,
    stack: Stack,
    gl: glow::Context,
}

/// Commands for an embedded visualizer window.
#[derive(Debug, Clone, Copy)]
pub enum Cmd {
    Show,
    Hide,
    NextPreset,
}

struct App {
    opts: Opts,
    embedded: bool,
    visible: bool,
    /// every preset (paths) and the shuffled order the window walks through
    catalog: Vec<PathBuf>,
    order: Vec<usize>,
    pos: usize,
    rng: u64,
    since_switch: f64,
    base: Option<PathBuf>,
    /// preset loaded in each extra layer (index 0 = layer 1)
    layer_paths: Vec<Option<PathBuf>>,
    /// Rhythm's scene (live.txt) while it is fresh
    live: Option<Live>,
    live_stamp: Option<std::time::SystemTime>,
    live_check: f32,
    elapsed: f32,
    gfx: Option<Gfx>,
    last: Instant,
    test: Option<FlashTest>,
    /// how long the flash limiter has been calming much of this base preset, and the presets
    /// skipped for flashing by themselves (not shown again while the window runs)
    flashy_secs: f32,
    skipped: std::collections::HashSet<PathBuf>,
    /// cover art from Rhythm (live.txt) is loaded: presets that show it may be walked to
    has_art: bool,
    /// preset file name (lower case) -> reacts to the music (live::reactive_table)
    reactive: std::collections::HashMap<String, bool>,
    _audio: Option<cpal::Stream>,
}

impl App {
    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn load_base(&mut self, p: PathBuf) {
        let Some(g) = self.gfx.as_mut() else { return };
        let Some((name, text)) = read_preset(&p) else { return };
        g.stack.preset_secs = self.opts.secs.max(1.0) as f32;
        for w in g.stack.load_preset(0, &name, &text) {
            eprintln!("{name}: {w}");
        }
        g.window.set_title(&format!("{} - {name}", self.opts.title));
        self.base = Some(p);
        self.since_switch = 0.0;
        self.flashy_secs = 0.0;
    }

    /// Next base preset: from Rhythm's pool for this song when it gives one, else the whole catalog.
    fn step_preset(&mut self, d: isize) {
        let pool: Vec<PathBuf> = self.live.as_ref().map(|l| l.pool.iter().filter(|p| !self.skipped.contains(*p)).cloned().collect()).unwrap_or_default();
        if !pool.is_empty() {
            let k = (self.rand() % pool.len() as u64) as usize;
            let p = if pool.len() > 1 && Some(&pool[k]) == self.base.as_ref() { pool[(k + 1) % pool.len()].clone() } else { pool[k].clone() };
            self.load_base(p);
            return;
        }
        let n = self.order.len();
        for _ in 0..n.min(64) {
            self.pos = ((self.pos as isize + d).rem_euclid(n as isize)) as usize;
            let p = self.catalog[self.order[self.pos]].clone();
            let reactive_on = self.live.as_ref().map(|l| l.reactive).unwrap_or(true);
            let dull = reactive_on
                && p.file_name().and_then(|n| self.reactive.get(&n.to_string_lossy().to_lowercase())).map(|ok| !ok).unwrap_or(false);
            if !self.skipped.contains(&p) && !dull && (self.has_art || !p.to_string_lossy().contains("Album Mosaic")) {
                self.load_base(p);
                return;
            }
        }
    }

    /// Follow live.txt: re-read it when it changes; drop it when Rhythm stops refreshing it.
    fn poll_live(&mut self) {
        let Some(f) = self.opts.live.clone().or_else(crate::live::live_file) else { return };
        let stamp = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
        if stamp.is_some() && stamp != self.live_stamp {
            self.live_stamp = stamp;
            let parsed = std::fs::read_to_string(&f).ok().and_then(|t| crate::live::parse(&t));
            if let Some(l) = parsed {
                if crate::live::now_ms() - l.updated < crate::live::STALE_MS {
                    self.apply_live(l);
                    return;
                }
            }
        }
        if let Some(l) = self.live.as_ref() {
            if crate::live::now_ms() - l.updated >= crate::live::STALE_MS {
                self.drop_live();
            }
        }
    }

    fn drop_live(&mut self) {
        self.live = None;
        self.has_art = false;
        self.layer_paths.clear();
        if let Some(g) = self.gfx.as_mut() {
            g.stack.set_layer_count(1);
            g.stack.chroma = 0.0;
            g.stack.safety = true;
            g.stack.mosh_strength = 1.0;
            g.stack.blend_fx = [0.0, 0.375, 0.0];
            g.stack.set_grid(None);
            let mut p = g.stack.params(0).cloned().unwrap_or_default();
            p.map = Mapping::default();
            g.stack.set_params(0, p);
        }
    }

    fn apply_live(&mut self, l: Live) {
        if self.gfx.is_none() {
            self.live = Some(l);
            return;
        }
        let art_changed = self.live.as_ref().map(|o| o.art != l.art).unwrap_or(true) || (l.art.is_some() && !self.has_art);
        if art_changed {
            self.has_art = false;
            if let Some(a) = l.art.as_ref() {
                if let Some(rgba) = crate::live::read_art(a) {
                    self.gfx.as_mut().unwrap().stack.set_album_art(rgba, a.1, a.2);
                    self.has_art = true;
                }
            }
        }
        let same_scene = self.live.as_ref().map(|o| o.layers.iter().map(|x| &x.path).eq(l.layers.iter().map(|x| &x.path)) && o.base == l.base && o.pool == l.pool).unwrap_or(false);
        // Rhythm's picture goes on top of the scene's layers, as one more layer
        let has_image = cfg!(windows) && l.image.is_some() && l.layers.len() < crate::stack::MAX_LAYERS - 1;
        let n = l.layers.len() + usize::from(has_image);
        {
            let g = self.gfx.as_mut().unwrap();
            g.stack.set_layer_count(1 + n);
            g.stack.chroma = l.chroma.clamp(0.0, 2.0);
            g.stack.safety = l.safety || !self.opts.allow_unsafe;
            g.stack.mosh_strength = l.mosh;
            g.stack.blend_fx = l.blend_fx;
            if l.bpm > 0.0 {
                g.stack.set_tempo(l.bpm);
            }
            let mut p0 = g.stack.params(0).cloned().unwrap_or_default();
            p0.blend = crate::render::mixer::BLEND_NORMAL;
            p0.opacity = 1.0;
            p0.map = l.base_map;
            g.stack.set_params(0, p0);
        }
        self.layer_paths.resize(n, None);
        #[cfg(windows)]
        if has_image {
            let k = n - 1;
            let img = l.image.clone().unwrap();
            let g = self.gfx.as_mut().unwrap();
            g.stack.set_params(k + 1, l.image_p.clone());
            if self.layer_paths[k].as_ref() != Some(&img.0) {
                if let Some(rgba) = crate::live::read_art(&img) {
                    g.stack.load_image(k + 1, &rgba, img.1, img.2);
                    self.layer_paths[k] = Some(img.0.clone());
                }
            }
        }
        for (k, ll) in l.layers.iter().enumerate() {
            let g = self.gfx.as_mut().unwrap();
            let want = if ll.p.kind == 0 { ll.path.clone() } else { None };
            if want.is_some() && (self.layer_paths[k] != want || !g.stack.has_preset(k + 1)) {
                if let Some((name, text)) = want.as_ref().and_then(|p| read_preset(p)) {
                    for w in g.stack.load_preset(k + 1, &name, &text) {
                        eprintln!("{name}: {w}");
                    }
                }
            }
            g.stack.set_params(k + 1, ll.p.clone());
            #[cfg(windows)]
            g.stack.load_video(k + 1, if ll.p.kind == 2 { ll.path.as_deref() } else { None });
            self.layer_paths[k] = want;
        }
        self.opts.secs = if l.locked { 0.0 } else if l.secs > 0.0 { l.secs } else { self.opts.secs };
        let base = l.base.clone();
        let l_locked = l.locked;
        let new_pool = !same_scene;
        self.live = Some(l);
        match base {
            Some(b) if l_locked || !self.skipped.contains(&b) => {
                if self.base.as_ref() != Some(&b) {
                    self.load_base(b);
                }
            }
            Some(_) if new_pool || self.base.is_none() => self.step_preset(1),
            None if new_pool => self.step_preset(1),
            _ => {}
        }
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let mut dt = now.duration_since(self.last).as_secs_f32().clamp(0.0005, 0.1);
        self.last = now;
        if self.test.is_some() && self.opts.test_fps > 0.0 {
            dt = 1.0 / self.opts.test_fps;
        }
        self.live_check += dt;
        if self.live_check >= 0.25 {
            self.live_check = 0.0;
            self.poll_live();
        }
        self.since_switch += dt as f64;
        if self.opts.secs > 0.0 && self.since_switch >= self.opts.secs {
            self.step_preset(1);
        }
        self.elapsed += dt;
        let Some(g) = self.gfx.as_mut() else { return };
        let grid = self.live.as_ref().and_then(|l| l.beats_at(crate::live::now_ms()));
        g.stack.set_grid(grid);
        if let Some(t) = self.test.as_mut() {
            let sz = g.window.inner_size();
            let (w, h) = (sz.width as i32, sz.height as i32);
            if self.opts.pattern.is_empty() {
                g.stack.draw_layers(dt, None, true);
            } else {
                draw_pattern(&g.gl, &self.opts.pattern, t.clock, w, h);
            }
            t.raw.push(grab(&g.gl, w, h));
            g.stack.apply_safety(dt);
            t.safe.push(grab(&g.gl, w, h));
            t.times.push(t.clock);
            t.clock += dt;
            t.frames += 1;
            for x in g.stack.log.drain(..) {
                eprintln!("{x}");
            }
            if t.clock >= self.opts.test_secs {
                let dir = self.opts.flash_test.clone().unwrap_or_default();
                let name = if self.opts.pattern.is_empty() { self.opts.live.as_ref().or(self.base.as_ref()).and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { self.opts.pattern.clone() };
                let code = finish_test(t, &dir, &name, (w, h));
                std::process::exit(code);
            }
            let _ = g.surface.swap_buffers(&g.ctx);
            g.window.request_redraw();
            return;
        }
        g.stack.render(dt, None, true);
        for x in g.stack.log.drain(..) {
            eprintln!("{x}");
        }
        // a base preset that keeps the limiter calming much of the picture flashes by itself:
        // move on (unless Rhythm keeps this preset for the song)
        let calm = g.stack.calm_share();
        self.flashy_secs = if calm > 0.35 { self.flashy_secs + dt } else { (self.flashy_secs - dt).max(0.0) };
        let locked = self.live.as_ref().map(|l| l.locked).unwrap_or(false);
        let skip = self.flashy_secs > 4.0 && !locked;
        if self.opts.mosh_test > 0.0 && self.elapsed >= self.opts.mosh_test {
            g.stack.mosh_force = true;
        }
        if let Some(path) = self.opts.shot.clone() {
            if self.elapsed >= self.opts.shot_secs {
                let sz = g.window.inner_size();
                if let Err(e) = save_bmp(&g.gl, sz.width as i32, sz.height as i32, &path) {
                    eprintln!("shot failed: {e}");
                }
                std::process::exit(0);
            }
        }
        if let Err(e) = g.surface.swap_buffers(&g.ctx) {
            eprintln!("swap failed: {e}");
        }
        if self.visible {
            g.window.request_redraw();
        }
        if skip {
            self.flashy_secs = 0.0;
            let name = self.base.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            eprintln!("flash safety: {name} flashes by itself ({:.0} % calmed), next preset", calm * 100.0);
            if let Some(b) = self.base.clone() {
                self.skipped.insert(b);
            }
            self.step_preset(1);
        }
    }

    fn close(&mut self, el: &ActiveEventLoop) {
        if !self.embedded {
            el.exit();
            return;
        }
        // embedded: winit allows one event loop per process, so keep it and just hide
        self.visible = false;
        if let Some(g) = self.gfx.as_ref() {
            g.window.set_fullscreen(None);
            g.window.set_visible(false);
        }
        el.set_control_flow(ControlFlow::Wait);
    }
}

impl ApplicationHandler<Cmd> for App {
    fn user_event(&mut self, el: &ActiveEventLoop, cmd: Cmd) {
        match cmd {
            Cmd::Show => {
                self.visible = true;
                el.set_control_flow(ControlFlow::Poll);
                if let Some(g) = self.gfx.as_ref() {
                    g.window.set_visible(true);
                    g.window.focus_window();
                    g.window.request_redraw();
                }
                self.last = Instant::now();
            }
            Cmd::Hide => self.close(el),
            Cmd::NextPreset => self.step_preset(1),
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let title = self.opts.title.clone();
        let mut attrs = Window::default_attributes().with_title(title).with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
        if self.opts.flash_test.is_some() {
            // a test window: small, and it does not take the focus
            attrs = attrs.with_inner_size(winit::dpi::PhysicalSize::new(960u32, 540u32)).with_active(false);
        }
        if !self.opts.windowed {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let template = ConfigTemplateBuilder::new().with_alpha_size(8);
        let (window, gl_config) = DisplayBuilder::new()
            .with_window_attributes(Some(attrs))
            .build(el, template, |cfgs| cfgs.reduce(|a, b| if b.num_samples() < a.num_samples() { b } else { a }).unwrap())
            .expect("no usable OpenGL config");
        let window = window.expect("window");
        let raw = window.window_handle().ok().map(|h| h.as_raw());
        let display = gl_config.display();
        // the renderer's shaders are GLSL ES 3.00: ask for an OpenGL ES 3 context (WGL ES profile)
        let ca = ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(Some(Version::new(3, 0)))).build(raw);
        let not_current = unsafe { display.create_context(&gl_config, &ca) }.expect("could not create an OpenGL ES 3.0 context");
        let sattrs = window.build_surface_attributes(Default::default()).expect("surface attributes");
        let surface = unsafe { display.create_window_surface(&gl_config, &sattrs) }.expect("window surface");
        let ctx = not_current.make_current(&surface).expect("make current");
        let _ = surface.set_swap_interval(&ctx, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));
        let d2 = display.clone();
        let loader: crate::stack::GlLoader = Box::new(move || unsafe {
            glow::Context::from_loader_function(|s| {
                let c = CString::new(s).unwrap();
                d2.get_proc_address(&c)
            })
        });
        let mut stack = Stack::new(loader, 2048);
        stack.preset_secs = self.opts.secs.max(1.0) as f32;
        let sz = window.inner_size();
        stack.resize(sz.width.max(1) as i32, sz.height.max(1) as i32);
        window.set_cursor_visible(self.opts.windowed);
        let gl = unsafe {
            glow::Context::from_loader_function(|s| {
                let c = CString::new(s).unwrap();
                display.get_proc_address(&c)
            })
        };
        self.gfx = Some(Gfx { window, surface, ctx, stack, gl });
        self.step_preset(0);
        if let Some(l) = self.live.take() {
            self.apply_live(l);
        }
        self.poll_live();
        self.last = Instant::now();
        self.gfx.as_ref().unwrap().window.request_redraw();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => self.close(el),
            WindowEvent::Resized(sz) => {
                if let Some(g) = self.gfx.as_mut() {
                    if let (Some(w), Some(h)) = (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height)) {
                        g.surface.resize(&g.ctx, w, h);
                        g.stack.resize(w.get() as i32, h.get() as i32);
                    }
                }
            }
            WindowEvent::KeyboardInput { event: KeyEvent { logical_key, state: ElementState::Pressed, .. }, .. } => match logical_key {
                Key::Named(NamedKey::Escape) => self.close(el),
                Key::Named(NamedKey::Space) | Key::Named(NamedKey::ArrowRight) => self.step_preset(1),
                Key::Named(NamedKey::ArrowLeft) => self.step_preset(-1),
                Key::Named(NamedKey::F11) => self.toggle_fullscreen(),
                Key::Character(c) if c.eq_ignore_ascii_case("f") => self.toggle_fullscreen(),
                _ => {}
            },
            WindowEvent::RedrawRequested if self.visible => self.draw(),
            _ => {}
        }
    }
}

impl App {
    fn toggle_fullscreen(&mut self) {
        if let Some(g) = self.gfx.as_ref() {
            let full = g.window.fullscreen().is_some();
            g.window.set_fullscreen(if full { None } else { Some(Fullscreen::Borderless(None)) });
            g.window.set_cursor_visible(full);
        }
    }
}

fn new_app(opts: Opts, embedded: bool, audio: Option<cpal::Stream>) -> App {
    let catalog = preset_catalog(&opts.presets);
    if catalog.is_empty() {
        eprintln!("no .milk presets found in {} or the phone packs", opts.presets.display());
    }
    let mut rng = (crate::live::now_ms() as u64) | 1;
    let mut order: Vec<usize> = (0..catalog.len()).collect();
    // Fisher-Yates: walk the whole collection in a random order
    for i in (1..order.len()).rev() {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        order.swap(i, (rng % (i as u64 + 1)) as usize);
    }
    App {
        opts,
        embedded,
        visible: true,
        catalog,
        order,
        pos: 0,
        rng,
        since_switch: 0.0,
        base: None,
        layer_paths: Vec::new(),
        live: None,
        live_stamp: None,
        live_check: 0.0,
        elapsed: 0.0,
        gfx: None,
        last: Instant::now(),
        test: None,
        flashy_secs: 0.0,
        skipped: Default::default(),
        has_art: false,
        reactive: crate::live::reactive_table(),
        _audio: audio,
    }
}

/// Testing: write the current back buffer as a 24-bit .bmp.
fn save_bmp(gl: &glow::Context, w: i32, h: i32, path: &std::path::Path) -> Result<(), String> {
    use glow::HasContext;
    let mut px = vec![0u8; (w * h * 4) as usize];
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.read_pixels(0, 0, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
    }
    let row = ((w * 3 + 3) / 4) * 4;
    let size = 54 + row * h;
    let mut b: Vec<u8> = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&(size as u32).to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&w.to_le_bytes());
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    for y in 0..h {
        let start = b.len();
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            b.extend_from_slice(&[px[i + 2], px[i + 1], px[i]]);
        }
        b.resize(start + row as usize, 0);
    }
    std::fs::write(path, b).map_err(|e| e.to_string())
}

/// Standalone window fed by WASAPI loopback; returns when the window closes.
pub fn run_standalone(opts: Opts) {
    let audio = match start_loopback() {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("no audio capture ({e}); the visualizer will run silent");
            None
        }
    };
    let el = EventLoop::<Cmd>::with_user_event().build().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let test = opts.flash_test.is_some();
    let mut app = new_app(opts, false, audio);
    if test {
        app.test = Some(FlashTest::default());
    }
    if let Err(e) = el.run_app(&mut app) {
        eprintln!("event loop: {e}");
    }
}

/// Handle to a visualizer window running on its own thread inside a host process.
pub struct VizHandle {
    proxy: EventLoopProxy<Cmd>,
}

impl VizHandle {
    pub fn send(&self, c: Cmd) -> bool {
        self.proxy.send_event(c).is_ok()
    }
}

/// Start the visualizer window on a new thread (fed by the host through `audio::ring()`).
pub fn spawn_embedded(opts: Opts) -> Result<VizHandle, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("rhythm-viz".into())
        .spawn(move || {
            #[cfg(windows)]
            use winit::platform::windows::EventLoopBuilderExtWindows;
            let mut b = EventLoop::<Cmd>::with_user_event();
            #[cfg(windows)]
            b.with_any_thread(true);
            let el = match b.build() {
                Ok(el) => el,
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    return;
                }
            };
            el.set_control_flow(ControlFlow::Poll);
            let _ = tx.send(Ok(el.create_proxy()));
            let mut app = new_app(opts, true, None);
            if let Err(e) = el.run_app(&mut app) {
                eprintln!("visualizer event loop: {e}");
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(std::time::Duration::from_secs(10)) {
        Ok(Ok(proxy)) => Ok(VizHandle { proxy }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("visualizer thread did not start".into()),
    }
}

// ------------------------------------------------------------------------------------------
// Flash test (testing only; `--flash-test <dir>`): the same frames measured before and after
// the limiter.

/// Analysis grid: a 160 x 90 block average of each frame.
const TEST_BW: usize = 160;
const TEST_BH: usize = 90;

#[derive(Default)]
struct FlashTest {
    raw: Vec<crate::safety::Frame>,
    safe: Vec<crate::safety::Frame>,
    times: Vec<f32>,
    clock: f32,
    frames: usize,
}

fn grab(gl: &glow::Context, w: i32, h: i32) -> crate::safety::Frame {
    use glow::HasContext;
    let mut px = vec![0u8; (w * h * 4) as usize];
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.read_pixels(0, 0, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut px)));
    }
    crate::safety::downsample(&px, w as usize, h as usize, TEST_BW, TEST_BH)
}

/// Worst cases for the flash test, drawn straight into the default framebuffer.
fn draw_pattern(gl: &glow::Context, name: &str, t: f32, w: i32, h: i32) {
    use glow::HasContext;
    let on = |hz: f32| ((t * hz * 2.0).floor() as i64) % 2 == 0;
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.viewport(0, 0, w, h);
        gl.disable(glow::SCISSOR_TEST);
        let clear = |r: f32, g: f32, b: f32| {
            gl.clear_color(r, g, b, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        };
        match name {
            "bw12" => {
                let v = if on(12.0) { 1.0 } else { 0.0 };
                clear(v, v, v);
            }
            "red10" => {
                if on(10.0) {
                    clear(1.0, 0.0, 0.0)
                } else {
                    clear(0.0, 0.0, 0.0)
                }
            }
            "quad15" => {
                clear(0.25, 0.25, 0.3);
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(0, h / 2, w / 2, h - h / 2);
                let v = if on(15.0) { 1.0 } else { 0.0 };
                clear(v, v, v);
                gl.disable(glow::SCISSOR_TEST);
            }
            "checker12" => {
                clear(0.0, 0.0, 0.0);
                gl.enable(glow::SCISSOR_TEST);
                let flip = on(12.0) as i32;
                for j in 0..4 {
                    for i in 0..6 {
                        if (i + j + flip) % 2 == 0 {
                            gl.scissor(i * w / 6, j * h / 4, (i + 1) * w / 6 - i * w / 6, (j + 1) * h / 4 - j * h / 4);
                            clear(1.0, 1.0, 1.0);
                        }
                    }
                }
                gl.disable(glow::SCISSOR_TEST);
            }
            "pulse120" => {
                // a kick on every beat at 120 BPM: what music-synced pulses look like
                let ph = (t * 2.0).fract() / 2.0;
                let v = 0.2 + 0.6 * (-ph / 0.08).exp();
                clear(v * 0.7, v * 0.4, v);
            }
            _ => clear(0.0, 0.0, 0.0),
        }
    }
}

fn srgb8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Analyse, write report.txt and strip.bmp; exit code 0 when the limited frames pass.
fn finish_test(t: &FlashTest, dir: &std::path::Path, name: &str, size: (i32, i32)) -> i32 {
    use crate::safety::{analyse, Report};
    let _ = std::fs::create_dir_all(dir);
    // RV_SKIP_SECS: leave out the start (testing the steady state)
    let from = std::env::var("RV_SKIP_SECS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let skip = t.times.iter().position(|&x| x >= from).unwrap_or(0);
    let before = analyse(&t.raw[skip..], &t.times[skip..], TEST_BW, TEST_BH);
    let after = analyse(&t.safe[skip..], &t.times[skip..], TEST_BW, TEST_BH);
    let fps = t.frames as f32 / t.clock.max(0.001);
    let row = |label: &str, a: f32, b: f32, unit: &str| format!("  {label:<34}{a:>8.1}{unit:<4}{b:>8.1}{unit}\n");
    let mut out = format!("flash test: {name}\n  {} frames at {:.0} fps ({}), {}x{}, analysed on a {TEST_BW}x{TEST_BH} grid\n", t.frames, fps, if std::env::args().any(|a| a == "--test-fps") { "fixed" } else { "real time" }, size.0, size.1);
    out += &format!("  {:<34}{:>12}{:>12}\n", "", "before", "after");
    let rep = |r: &Report| r.clone();
    let (b, a) = (rep(&before), rep(&after));
    out += &row("whole picture, general flashes/s", b.frame.0, a.frame.0, "");
    out += &row("whole picture, red flashes/s", b.frame.1, a.frame.1, "");
    out += &row("worst 1/6-screen block, general/s", b.region.0, a.region.0, "");
    out += &row("worst 1/6-screen block, red/s", b.region.1, a.region.1, "");
    out += &row("worst 10-degree field (25 % together)/s", b.area, a.area, "");
    out += &format!("  limit: 3 flashes/s in each\n  result: before {}, after {}\n", if b.fails() { "FAILS" } else { "passes" }, if a.fails() { "FAILS" } else { "passes" });
    print!("{out}");
    let _ = std::fs::write(dir.join(format!("{name}.txt")), &out);
    // strip: 10 frames before (top) and after (bottom), then the
    // whole-picture luminance of every frame (orange before, cyan after)
    let (tw, th, gap) = (TEST_BW, TEST_BH, 4usize);
    let n = 10usize;
    let width = n * (tw + gap) + gap;
    let plot_h = 140usize;
    let height = 2 * (th + gap) + gap + plot_h + gap;
    let mut img = vec![[24u8, 24, 28]; width * height];
    // from 1 s in, one frame every 1/30 s
    let step = ((fps / 30.0).round() as usize).max(1);
    let start = (t.times.iter().position(|&x| x >= 1.0).unwrap_or(0)).min(t.raw.len().saturating_sub(step * n));
    for (r, frames) in [&t.raw, &t.safe].iter().enumerate() {
        for k in 0..n {
            let Some(f) = frames.get(start + step * k) else { continue };
            for y in 0..th {
                for x in 0..tw {
                    let c = f.rgb[(th - 1 - y) * tw + x];
                    let (px, py) = (gap + k * (tw + gap) + x, gap + r * (th + gap) + y);
                    img[py * width + px] = [srgb8(c[0]), srgb8(c[1]), srgb8(c[2])];
                }
            }
        }
    }
    let top = 2 * (th + gap) + gap;
    let lum = |f: &crate::safety::Frame| {
        let s: f32 = f.rgb.iter().map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).sum();
        s / f.rgb.len() as f32
    };
    for (frames, col) in [(&t.raw, [255u8, 150, 40]), (&t.safe, [60u8, 220, 255])] {
        let span = t.clock.max(0.001);
        let mut prev: Option<(usize, usize)> = None;
        for (i, f) in frames.iter().enumerate() {
            let x = gap + ((t.times[i] / span) * (width - 2 * gap - 1) as f32) as usize;
            let y = top + plot_h - 1 - ((lum(f).clamp(0.0, 1.0) * (plot_h - 1) as f32) as usize);
            if let Some((px, py)) = prev {
                let (y0, y1) = (py.min(y), py.max(y));
                for yy in y0..=y1 {
                    img[yy * width + px.max(x).min(width - 1)] = col;
                }
                for xx in px..=x {
                    img[y * width + xx.min(width - 1)] = col;
                }
            }
            prev = Some((x, y));
        }
    }
    let _ = write_bmp(&img, width, height, &dir.join(format!("{name}.bmp")));
    if a.fails() {
        1
    } else {
        0
    }
}

/// Top-down rows of RGB into a 24-bit .bmp.
fn write_bmp(img: &[[u8; 3]], w: usize, h: usize, path: &std::path::Path) -> std::io::Result<()> {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b: Vec<u8> = Vec::with_capacity(size);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&(size as u32).to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        let start = b.len();
        for x in 0..w {
            let c = img[y * w + x];
            b.extend_from_slice(&[c[2], c[1], c[0]]);
        }
        b.resize(start + row, 0);
    }
    std::fs::write(path, b)
}
