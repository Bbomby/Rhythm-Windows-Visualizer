//! Video layers on Windows: Media Foundation (part of Windows) decodes the clip on its own thread to
//! BGRA frames; the render thread uploads the frame due now into a texture and draws it cover-fitted
//! into the layer target with the same audio pulse as the phone's video layer (render/video.rs).
//! Clips loop. A clip Windows cannot decode leaves the layer empty and says why once.

use glow::HasContext;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const VS: &str = r#"#version 300 es
layout(location=0) in vec2 a_pos;
out vec2 v_uv;
void main() { v_uv = a_pos * 0.5 + 0.5; gl_Position = vec4(a_pos, 0.0, 1.0); }
"#;

const FS: &str = r#"#version 300 es
precision mediump float;
in vec2 v_uv;
uniform sampler2D u_tex;
uniform vec4 u_fx;     // x: brightness, y: zoom, zw: cover-fit uv scale
out vec4 o_color;
void main() {
    vec2 uv = (v_uv - 0.5) * u_fx.zw / u_fx.y + 0.5;
    uv.y = 1.0 - uv.y;  // frames are uploaded top row first
    o_color = vec4(texture(u_tex, uv).bgr * u_fx.x, 1.0);
}
"#;

/// One decoded frame: BGRA rows, top first, tightly packed.
pub struct Frame {
    pub data: Vec<u8>,
    pub w: i32,
    pub h: i32,
    /// presentation time, seconds
    pub pts: f64,
}

enum Msg {
    Frame(Frame),
    Error(String),
}

/// A clip being decoded in the background.
pub struct Clip {
    pub path: PathBuf,
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    next: Option<Frame>,
    clock: f64,
    last_pts: f64,
    started: bool,
    pub error: Option<String>,
}

impl Clip {
    pub fn open(path: &Path) -> Clip {
        let (tx, rx) = sync_channel::<Msg>(3);
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s) = (path.to_path_buf(), stop.clone());
        let _ = std::thread::Builder::new().name("rhythm-viz video".into()).spawn(move || {
            if let Err(e) = decode_loop(&p, &tx, &s) {
                let _ = tx.send(Msg::Error(e));
            }
        });
        Clip { path: path.to_path_buf(), rx, stop, next: None, clock: 0.0, last_pts: 0.0, started: false, error: None }
    }

    /// Advance the clip by `dt` and return the newest frame that is due, if a new one is.
    pub fn update(&mut self, dt: f32) -> Option<Frame> {
        self.clock += dt.clamp(0.0, 0.25) as f64;
        let mut due: Option<Frame> = None;
        loop {
            if self.next.is_none() {
                match self.rx.try_recv() {
                    Ok(Msg::Frame(f)) => self.next = Some(f),
                    Ok(Msg::Error(e)) => {
                        self.error = Some(e);
                        break;
                    }
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
            let f = self.next.as_ref().unwrap();
            if !self.started || f.pts + 0.5 < self.last_pts {
                // first frame, or the clip looped: restart the clock at this frame
                self.started = true;
                self.clock = f.pts;
            }
            if f.pts > self.clock {
                break;
            }
            self.last_pts = f.pts;
            due = self.next.take();
        }
        // a decoder slower than real time: don't let the clock run away from it
        if self.started && self.clock > self.last_pts + 0.25 && self.next.is_none() {
            self.clock = self.last_pts + 0.25;
        }
        due
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn decode_loop(path: &Path, tx: &std::sync::mpsc::SyncSender<Msg>, stop: &AtomicBool) -> Result<(), String> {
    use windows::core::{GUID, HSTRING};
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let e = |what: &str, x: windows::core::Error| format!("{what}: {}", x.message());
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|x| e("Media Foundation", x))?;
        let result = (|| -> Result<(), String> {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 2).map_err(|x| e("attributes", x))?;
            let attrs = attrs.ok_or("no attributes")?;
            // colour conversion to RGB32 inside the reader
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1).map_err(|x| e("attributes", x))?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)
                .map_err(|x| e("Windows can't open this clip", x))?;
            let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            reader.SetStreamSelection(vs, true).map_err(|x| e("no video stream", x))?;
            let mt = MFCreateMediaType().map_err(|x| e("media type", x))?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|x| e("media type", x))?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(|x| e("media type", x))?;
            reader.SetCurrentMediaType(vs, None, &mt).map_err(|x| e("Windows can't decode this clip to RGB (codec missing?)", x))?;
            let size = |reader: &IMFSourceReader| -> Result<(i32, i32, i32), String> {
                let cur = reader.GetCurrentMediaType(vs).map_err(|x| e("media type", x))?;
                let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|x| e("frame size", x))?;
                let (w, h) = ((fs >> 32) as i32, (fs & 0xffff_ffff) as i32);
                let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(w * 4);
                Ok((w, h, stride))
            };
            let (mut w, mut h, mut stride) = size(&reader)?;
            // position 0 in 100 ns units (VT_I8), for looping
            let mut start = PROPVARIANT::default();
            (*start.Anonymous.Anonymous).vt = windows::Win32::System::Variant::VT_I8;
            (*start.Anonymous.Anonymous).Anonymous.hVal = 0;
            let mut frames = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                reader.ReadSample(vs, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                    .map_err(|x| e("decoding", x))?;
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    (w, h, stride) = size(&reader)?;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    if frames == 0 {
                        return Err("the clip has no frames".into());
                    }
                    reader.SetCurrentPosition(&GUID::zeroed(), &start).map_err(|x| e("looping", x))?;
                    continue;
                }
                let Some(sample) = sample else { continue };
                let buf = sample.ConvertToContiguousBuffer().map_err(|x| e("frame", x))?;
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut len = 0u32;
                buf.Lock(&mut ptr, None, Some(&mut len)).map_err(|x| e("frame", x))?;
                let row = (w * 4) as usize;
                let mut data = vec![0u8; row * h as usize];
                let src = std::slice::from_raw_parts(ptr, len as usize);
                let pitch = stride.unsigned_abs() as usize;
                for y in 0..h as usize {
                    // a negative stride means the rows are stored bottom up
                    let sy = if stride < 0 { h as usize - 1 - y } else { y };
                    let o = sy * pitch;
                    if o + row <= src.len() {
                        data[y * row..(y + 1) * row].copy_from_slice(&src[o..o + row]);
                    }
                }
                let _ = buf.Unlock();
                frames += 1;
                if tx.send(Msg::Frame(Frame { data, w, h, pts: ts as f64 / 1e7 })).is_err() {
                    break;
                }
            }
            Ok(())
        })();
        let _ = MFShutdown();
        CoUninitialize();
        result
    }
}

/// The GPU side: a texture holding the current frame, drawn cover-fitted into a layer target.
pub struct VideoTex {
    gl: glow::Context,
    tex: glow::NativeTexture,
    prog: glow::NativeProgram,
    vao: glow::NativeVertexArray,
    l_tex: Option<glow::NativeUniformLocation>,
    l_fx: Option<glow::NativeUniformLocation>,
    pub size: (i32, i32),
    pub has_frame: bool,
}

impl VideoTex {
    /// # Safety
    /// GL context current.
    pub unsafe fn new(gl: glow::Context) -> Result<VideoTex, String> {
        let compile = |kind: u32, src: &str| -> Result<glow::NativeShader, String> {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(gl.get_shader_info_log(s));
            }
            Ok(s)
        };
        let vs = compile(glow::VERTEX_SHADER, VS)?;
        let fs = compile(glow::FRAGMENT_SHADER, FS)?;
        let prog = gl.create_program()?;
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        if !gl.get_program_link_status(prog) {
            return Err(gl.get_program_info_log(prog));
        }
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        let tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let quad: [f32; 8] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, std::slice::from_raw_parts(quad.as_ptr() as *const u8, 32), glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
        gl.bind_vertex_array(None);
        Ok(VideoTex {
            l_tex: gl.get_uniform_location(prog, "u_tex"),
            l_fx: gl.get_uniform_location(prog, "u_fx"),
            gl,
            tex,
            prog,
            vao,
            size: (16, 9),
            has_frame: false,
        })
    }

    pub fn upload(&mut self, f: &Frame) {
        unsafe {
            let gl = &self.gl;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            if self.size != (f.w, f.h) || !self.has_frame {
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, f.w, f.h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&f.data)));
            } else {
                gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, f.w, f.h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&f.data)));
            }
        }
        self.size = (f.w, f.h);
        self.has_frame = true;
    }

    /// Draw the current frame into `target` (or the screen). `pulse` 0..1 drives brightness/zoom, as on the phone.
    pub fn render(&self, target: Option<(glow::NativeFramebuffer, i32, i32)>, screen: (i32, i32), pulse: f32) {
        if !self.has_frame {
            return;
        }
        let (w, h) = target.map(|t| (t.1, t.2)).unwrap_or(screen);
        let va = self.size.0.max(1) as f32 / self.size.1.max(1) as f32;
        let ta = w.max(1) as f32 / h.max(1) as f32;
        let (sx, sy) = if ta > va { (1.0, va / ta) } else { (ta / va, 1.0) };
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, target.map(|t| t.0));
            gl.viewport(0, 0, w, h);
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.prog));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_sampler(0, None);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            gl.uniform_1_i32(self.l_tex.as_ref(), 0);
            gl.uniform_4_f32(self.l_fx.as_ref(), 0.8 + 0.45 * pulse, 1.0 + 0.05 * pulse, sx, sy);
            gl.bind_vertex_array(Some(self.vao));
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.bind_vertex_array(None);
        }
    }
}

impl Drop for VideoTex {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_texture(self.tex);
            self.gl.delete_program(self.prog);
            self.gl.delete_vertex_array(self.vao);
        }
    }
}
