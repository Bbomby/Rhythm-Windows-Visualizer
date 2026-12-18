//! WASAPI output on its own thread, fed through a bounded sample queue.
//!
//! Exclusive mode is tried first so the device runs at the file's own rate and bit depth
//! (no Windows resampling or mixing). If the device refuses (in use, not allowed, format not
//! supported), shared mode with Windows' converter is used and `desc` says so.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Set while the embedded visualizer is showing: the output thread then copies what it plays
/// into the visualizer's audio ring.
pub static VIZ_TAP: AtomicBool = AtomicBool::new(false);

use wasapi::{
    calculate_period_100ns, initialize_mta, AudioClient, Device, DeviceEnumerator, Direction, SampleType, StreamMode, WasapiError,
    WaveFormat,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fmt {
    F32,
    I32,
    I24,
    I16,
}

impl Fmt {
    fn bytes(self) -> usize {
        match self {
            Fmt::F32 | Fmt::I32 => 4,
            Fmt::I24 => 3,
            Fmt::I16 => 2,
        }
    }
    fn wave(self, rate: u32, ch: usize) -> WaveFormat {
        match self {
            Fmt::F32 => WaveFormat::new(32, 32, SampleType::Float, rate as usize, ch, None),
            Fmt::I32 => WaveFormat::new(32, 24, SampleType::Int, rate as usize, ch, None),
            Fmt::I24 => WaveFormat::new(24, 24, SampleType::Int, rate as usize, ch, None),
            Fmt::I16 => WaveFormat::new(16, 16, SampleType::Int, rate as usize, ch, None),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Fmt::F32 => "32-bit float",
            Fmt::I32 => "24-bit (in 32)",
            Fmt::I24 => "24-bit",
            Fmt::I16 => "16-bit",
        }
    }
}

struct Shared {
    q: Mutex<VecDeque<f32>>,
    cv: Condvar,
    cap: usize,
    paused: AtomicBool,
    stop: AtomicBool,
    played: AtomicU64,
    underruns: AtomicU64,
    volume: AtomicU32,
}

pub struct Output {
    sh: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    pub desc: String,
    pub channels: usize,
    pub rate: u32,
    pub exclusive: bool,
}

impl Output {
    /// Open the default output device. `exclusive` asks for exclusive mode (falls back to shared).
    pub fn open(rate: u32, channels: usize, exclusive: bool, buffer_ms: u32) -> Result<Output, String> {
        let cap = (rate as usize * channels * buffer_ms.clamp(50, 2000) as usize) / 1000;
        let sh = Arc::new(Shared {
            q: Mutex::new(VecDeque::with_capacity(cap)),
            cv: Condvar::new(),
            cap,
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            played: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            volume: AtomicU32::new(1.0f32.to_bits()),
        });
        let (tx, rx) = mpsc::channel::<Result<(String, bool), String>>();
        let sh2 = sh.clone();
        let thread = std::thread::Builder::new()
            .name("rhythm-wasapi".into())
            .spawn(move || run(sh2, rate, channels, exclusive, tx))
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok((desc, excl))) => Ok(Output { sh, thread: Some(thread), desc, channels, rate, exclusive: excl }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("audio device did not answer".into()),
        }
    }

    /// Queue interleaved samples; blocks up to `timeout_ms` for room. Returns samples accepted.
    pub fn write(&self, data: &[f32], timeout_ms: u64) -> usize {
        let mut q = self.sh.q.lock().unwrap();
        let mut done = 0;
        let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms);
        while done < data.len() {
            let room = self.sh.cap.saturating_sub(q.len());
            if room == 0 {
                let now = std::time::Instant::now();
                if now >= deadline || self.sh.stop.load(Ordering::Relaxed) {
                    break;
                }
                q = self.sh.cv.wait_timeout(q, deadline - now).unwrap().0;
                continue;
            }
            let take = room.min(data.len() - done);
            // whole frames only
            let take = take - take % self.channels;
            if take == 0 {
                q = self.sh.cv.wait_timeout(q, Duration::from_millis(5)).unwrap().0;
                continue;
            }
            q.extend(&data[done..done + take]);
            done += take;
        }
        done
    }

    pub fn played_frames(&self) -> u64 {
        self.sh.played.load(Ordering::Relaxed)
    }
    pub fn buffered_frames(&self) -> usize {
        self.sh.q.lock().map(|q| q.len() / self.channels).unwrap_or(0)
    }
    pub fn underruns(&self) -> u64 {
        self.sh.underruns.load(Ordering::Relaxed)
    }
    pub fn set_paused(&self, p: bool) {
        self.sh.paused.store(p, Ordering::Relaxed);
    }
    pub fn set_volume(&self, v: f32) {
        self.sh.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    /// Drop everything queued (seek / skip). Position restarts at `frame`.
    pub fn flush(&self, frame: u64) {
        if let Ok(mut q) = self.sh.q.lock() {
            q.clear();
            self.sh.played.store(frame, Ordering::Relaxed);
        }
        self.sh.cv.notify_all();
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.sh.stop.store(true, Ordering::Relaxed);
        self.sh.cv.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn try_exclusive(device: &Device, rate: u32, ch: usize) -> Result<(AudioClient, Fmt, WaveFormat), String> {
    let mut last = String::from("no format accepted");
    for f in [Fmt::F32, Fmt::I32, Fmt::I24, Fmt::I16] {
        let client = device.get_iaudioclient().map_err(|e| e.to_string())?;
        let want = f.wave(rate, ch);
        let Ok(fmt) = client.is_supported_exclusive_with_quirks(&want) else { continue };
        let (def, _min) = client.get_device_period().map_err(|e| e.to_string())?;
        let period = client.calculate_aligned_period_near(def, Some(128), &fmt).unwrap_or(def);
        let mut client = client;
        let mode = StreamMode::EventsExclusive { period_hns: period };
        match client.initialize_client(&fmt, Direction::Render, mode, None) {
            Ok(()) => return Ok((client, f, fmt)),
            Err(WasapiError::Windows(w)) if w.code() == windows::Win32::Media::Audio::AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
                let frames = client.get_buffer_size().map_err(|e| e.to_string())?;
                let aligned = calculate_period_100ns(frames as i64, rate as i64);
                let mut c2 = device.get_iaudioclient().map_err(|e| e.to_string())?;
                let mode = StreamMode::EventsExclusive { period_hns: aligned };
                match c2.initialize_client(&fmt, Direction::Render, mode, None) {
                    Ok(()) => return Ok((c2, f, fmt)),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

fn open_client(rate: u32, ch: usize, exclusive: bool) -> Result<(AudioClient, Fmt, WaveFormat, String, bool), String> {
    let en = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let device = en.get_default_device(Direction::Render).map_err(|e| e.to_string())?;
    let name = device.get_friendlyname().unwrap_or_else(|_| "default device".into());
    let mut why = String::new();
    if exclusive {
        match try_exclusive(&device, rate, ch) {
            Ok((c, f, w)) => return Ok((c, f, w, format!("{name}: exclusive, {} Hz, {}", rate, f.name()), true)),
            Err(e) => why = format!(" (exclusive refused: {e})"),
        }
    }
    let mut client = device.get_iaudioclient().map_err(|e| e.to_string())?;
    let fmt = Fmt::F32.wave(rate, ch);
    let (def, _) = client.get_device_period().map_err(|e| e.to_string())?;
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: def * 4 };
    client.initialize_client(&fmt, Direction::Render, mode, None).map_err(|e| e.to_string())?;
    let mix = client.get_mixformat().map(|m| m.get_samplespersec()).unwrap_or(0);
    let note = if mix != 0 && mix != rate { format!(", Windows converts to {mix} Hz") } else { String::new() };
    Ok((client, Fmt::F32, fmt, format!("{name}: shared{note}{why}"), false))
}

fn run(sh: Arc<Shared>, rate: u32, ch: usize, exclusive: bool, tx: mpsc::Sender<Result<(String, bool), String>>) {
    if initialize_mta().is_err() {
        let _ = tx.send(Err("COM init failed".into()));
        return;
    }
    let (client, fmt, wf, desc, excl) = match open_client(rate, ch, exclusive) {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    let setup = (|| -> Result<_, WasapiError> {
        let ev = client.set_get_eventhandle()?;
        let render = client.get_audiorenderclient()?;
        Ok((ev, render))
    })();
    let (ev, render) = match setup {
        Ok(v) => v,
        Err(e) => {
            let _ = tx.send(Err(e.to_string()));
            return;
        }
    };
    let block = wf.get_blockalign() as usize;
    let mut bytes: Vec<u8> = Vec::new();
    // prime with silence so the first event comes immediately
    if let Ok(n) = client.get_available_space_in_frames() {
        bytes.resize(n as usize * block, 0);
        let _ = render.write_to_device(&bytes, None);
    }
    if let Err(e) = client.start_stream() {
        let _ = tx.send(Err(e.to_string()));
        return;
    }
    let _ = tx.send(Ok((desc, excl)));
    let bps = fmt.bytes();
    let mut tap: Vec<f32> = Vec::new();
    while !sh.stop.load(Ordering::Relaxed) {
        if ev.wait_for_event(500).is_err() {
            continue;
        }
        let Ok(frames) = client.get_available_space_in_frames() else { continue };
        let frames = frames as usize;
        if frames == 0 {
            continue;
        }
        bytes.clear();
        bytes.resize(frames * block, 0);
        if !sh.paused.load(Ordering::Relaxed) {
            let vol = f32::from_bits(sh.volume.load(Ordering::Relaxed));
            let mut q = sh.q.lock().unwrap();
            let avail = q.len() / ch;
            let n = avail.min(frames);
            if n < frames && n > 0 {
                sh.underruns.fetch_add(1, Ordering::Relaxed);
            }
            let tapping = VIZ_TAP.load(Ordering::Relaxed);
            tap.clear();
            for i in 0..n * ch {
                let raw = q.pop_front().unwrap_or(0.0);
                if tapping {
                    tap.push(raw);
                }
                let x = raw * vol;
                let o = i * bps;
                match fmt {
                    Fmt::F32 => bytes[o..o + 4].copy_from_slice(&x.to_le_bytes()),
                    Fmt::I32 => {
                        let v = (x.clamp(-1.0, 1.0) as f64 * 2147483647.0) as i32;
                        bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
                    }
                    Fmt::I24 => {
                        let v = (x.clamp(-1.0, 1.0) as f64 * 8388607.0) as i32;
                        bytes[o..o + 3].copy_from_slice(&v.to_le_bytes()[..3]);
                    }
                    Fmt::I16 => {
                        let v = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
                        bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            drop(q);
            // viz-addon:begin
            #[cfg(feature = "viz")]
            if tapping && !tap.is_empty() {
                if let Ok(mut r) = rhythm_viz::audio::ring().lock() {
                    r.push_f32(&tap, ch, rate, -1);
                }
            }
            // viz-addon:end
            sh.played.fetch_add(n as u64, Ordering::Relaxed);
            sh.cv.notify_all();
        }
        let _ = render.write_to_device(&bytes, None);
    }
    let _ = client.stop_stream();
}
