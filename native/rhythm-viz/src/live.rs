//! The scene Rhythm for Windows is showing, shared with every visualizer window through
//! `%APPDATA%\Rhythm\visualizer\live.txt` (feature `desktop`). Rhythm writes it; the embedded
//! window and rhythm-viz-win (the one the stream captures) both follow it.
//!
//! Plain text, one item per line, fields separated by tabs (paths and preset names cannot hold tabs):
//!
//! ```text
//! rhythm-viz-live	1
//! updated	<unix ms>            Rhythm rewrites the file at least every few seconds while it runs
//! secs	30                   base preset auto-change time (0 = never)
//! chroma	0.5                  chromatic aberration (0 = off)
//! bpm	140                      song tempo for synced mappings (0 = unknown)
//! locked	1                    1 = keep the base preset (a saved scene), 0 = rotate through the pool
//! base	<path>                   base preset (optional)
//! basemap	fx	detail	sync	speed	twist	depth
//! pool	<path>                   base presets to rotate through (repeatable; empty = every preset)
//! layer	kind	style	blend	opacity	band	bandAmount	visible	fx	detail	sync	speed	twist	depth	<path>
//! beat	<unix ms>                a moment a beat of the song fell on (with `bpm`: the beat grid)
//! safety	0                    flash limiter off: honoured only by Rhythm's own window, never
//!                              by rhythm-viz-win (the stream window keeps it on)
//! ```

use std::path::PathBuf;

use crate::stack::{LayerParams, Mapping};

/// A Rhythm setting is ignored once it is older than this (Rhythm closed): the window goes back
/// to rotating presets on its own.
pub const STALE_MS: i64 = 20_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveLayer {
    pub path: Option<PathBuf>,
    pub p: LayerParams,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub updated: i64,
    pub secs: f64,
    pub chroma: f32,
    pub bpm: f32,
    pub locked: bool,
    pub base: Option<PathBuf>,
    pub base_map: Mapping,
    pub pool: Vec<PathBuf>,
    pub layers: Vec<LiveLayer>,
    /// unix ms of a beat (0 = no beat grid)
    pub beat: i64,
    /// false only when the user turned flash safety off in Rhythm
    pub safety: bool,
    /// the song's cover art: raw RGBA file, width, height (written by Rhythm, see `read_art`)
    pub art: Option<(PathBuf, i32, i32)>,
    /// rotation walks only presets that react to the music (see `reactive_table`); Rhythm can turn it off
    pub reactive: bool,
    /// datamosh strength on hard bass, 0..1 (default 1)
    pub mosh: f32,
    /// a picture layered on top (Rhythm's image layer): raw RGBA file, width, height, and how it is mixed
    pub image: Option<(PathBuf, i32, i32)>,
    pub image_p: LayerParams,
    /// the mix's blend effects right now: echo 0..1, echo repeat time (s), reverb 0..1
    pub blend_fx: [f32; 3],
}

impl Live {
    /// Beats since the grid's beat at unix time `now` (ms), when Rhythm gave a beat grid.
    pub fn beats_at(&self, now: i64) -> Option<f64> {
        (self.beat > 0 && self.bpm > 0.0).then(|| (now - self.beat) as f64 / 60_000.0 * self.bpm as f64)
    }
}

pub fn appdata() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Rhythm"))
}

pub fn live_file() -> Option<PathBuf> {
    appdata().map(|d| d.join("visualizer").join("live.txt"))
}

/// Preset folders besides the built-in set: the phone's copy and the desktop's own.
pub fn user_preset_dirs() -> Vec<PathBuf> {
    appdata().map(|d| vec![d.join("visualizer-phone").join("presets"), d.join("visualizer").join("presets")]).unwrap_or_default()
}

fn f(v: Option<&&str>, d: f32) -> f32 {
    v.and_then(|x| x.trim().parse().ok()).unwrap_or(d)
}

fn i(v: Option<&&str>, d: i32) -> i32 {
    v.and_then(|x| x.trim().parse().ok()).unwrap_or(d)
}

fn mapping(c: &[&str]) -> Mapping {
    Mapping {
        fx: i(c.first(), 0),
        detail: i(c.get(1), 4),
        sync: i(c.get(2), 1) != 0,
        speed: f(c.get(3), 1.0),
        twist: f(c.get(4), 0.0),
        depth: f(c.get(5), 1.0),
    }
}

fn path(s: Option<&&str>) -> Option<PathBuf> {
    s.map(|x| x.trim()).filter(|x| !x.is_empty()).map(PathBuf::from)
}

pub fn parse(text: &str) -> Option<Live> {
    let mut lines = text.lines();
    if !lines.next()?.starts_with("rhythm-viz-live") {
        return None;
    }
    let mut l = Live { secs: 30.0, base_map: Mapping::default(), safety: true, reactive: true, mosh: 1.0, ..Default::default() };
    for line in lines {
        let c: Vec<&str> = line.split('\t').collect();
        let rest = &c[1..];
        match c[0] {
            "updated" => l.updated = rest.first().and_then(|x| x.trim().parse().ok()).unwrap_or(0),
            "secs" => l.secs = f(rest.first(), 30.0) as f64,
            "chroma" => l.chroma = f(rest.first(), 0.0),
            "bpm" => l.bpm = f(rest.first(), 0.0),
            "locked" => l.locked = i(rest.first(), 0) != 0,
            "beat" => l.beat = rest.first().and_then(|x| x.trim().parse().ok()).unwrap_or(0),
            "safety" => l.safety = i(rest.first(), 1) != 0,
            "reactive" => l.reactive = i(rest.first(), 1) != 0,
            "mosh" => l.mosh = f(rest.first(), 1.0).clamp(0.0, 1.0),
            "blendfx" => {
                l.blend_fx = [f(rest.first(), 0.0).clamp(0.0, 1.0), (f(rest.get(1), 375.0) / 1000.0).clamp(0.06, 1.0), f(rest.get(2), 0.0).clamp(0.0, 1.0)]
            }
            // image <w> <h> <blend> <opacity> <map fx> <detail> <sync> <path>
            "image" if rest.len() >= 8 => {
                let (w, h) = (i(rest.first(), 0), i(rest.get(1), 0));
                if (1..=4096).contains(&w) && (1..=4096).contains(&h) {
                    l.image = path(rest.get(7)).map(|p| (p, w, h));
                    l.image_p = LayerParams {
                        kind: 2,
                        style: 0,
                        blend: i(rest.get(2), crate::render::mixer::BLEND_SCREEN),
                        opacity: f(rest.get(3), 0.45).clamp(0.0, 1.0),
                        band: 0,
                        band_amount: 1.0,
                        visible: true,
                        map: Mapping { fx: i(rest.get(4), 0), detail: i(rest.get(5), 2), sync: i(rest.get(6), 1) != 0, speed: 1.0, twist: 0.0, depth: 1.0 },
                    };
                }
            }
            "art" if rest.len() >= 3 => {
                let (w, h) = (i(rest.first(), 0), i(rest.get(1), 0));
                if (1..=2048).contains(&w) && (1..=2048).contains(&h) {
                    l.art = path(rest.get(2)).map(|p| (p, w, h));
                }
            }
            "base" => l.base = path(rest.first()),
            "basemap" => l.base_map = mapping(rest),
            "pool" => l.pool.extend(path(rest.first())),
            "layer" if rest.len() >= 13 => l.layers.push(LiveLayer {
                path: path(rest.get(13)),
                p: LayerParams {
                    kind: i(rest.first(), 0),
                    style: i(rest.get(1), 0),
                    blend: i(rest.get(2), crate::render::mixer::BLEND_KEY),
                    opacity: f(rest.get(3), 0.9),
                    band: i(rest.get(4), 0),
                    band_amount: f(rest.get(5), 0.0),
                    visible: i(rest.get(6), 1) != 0,
                    map: mapping(&rest[7..13]),
                },
            }),
            _ => {}
        }
    }
    l.layers.truncate(crate::stack::MAX_LAYERS - 1);
    Some(l)
}

/// Whether a preset's descriptor (motion, react, busy, bright, hue, sat; the phone's `describe`) makes it usable in
/// rotation: it reacts to the music, isn't near-black, and neither stands still nor smears. Same rule as Rhythm's.
pub fn reactive_ok(d: &[f32]) -> bool {
    d.len() >= 4 && d[0] >= 0.0 && d[1] >= 0.4 && d[3] >= 0.2 && (0.04..=0.8).contains(&d[0])
}

/// Preset file names (lower case) described on the phone, true when `reactive_ok`. Presets not in the table
/// (e.g. the built-ins) are not judged.
pub fn reactive_table() -> std::collections::HashMap<String, bool> {
    let mut m = std::collections::HashMap::new();
    let Some(root) = appdata().map(|d| d.join("visualizer-phone")) else { return m };
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("presets").join("packs"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path().join(".descriptors.tsv")).collect())
        .unwrap_or_default();
    files.push(root.join("descriptors.tsv"));
    for f in files {
        let Ok(t) = std::fs::read_to_string(&f) else { continue };
        for line in t.lines() {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 7 || p[0].starts_with('#') {
                continue;
            }
            let v: Vec<f32> = p[1..7].iter().filter_map(|x| x.trim().parse().ok()).collect();
            if v.len() == 6 {
                m.insert(p[0].to_lowercase(), reactive_ok(&v));
            }
        }
    }
    m
}

/// The cover art Rhythm wrote: exactly width * height * 4 bytes of RGBA, top row first.
pub fn read_art(a: &(PathBuf, i32, i32)) -> Option<Vec<u8>> {
    let b = std::fs::read(&a.0).ok()?;
    (b.len() == a.1 as usize * a.2 as usize * 4).then_some(b)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_scene() {
        let t = "rhythm-viz-live\t1\nupdated\t123\nsecs\t20\nchroma\t0.5\nbpm\t140\nlocked\t1\nbase\tC:\\p\\a.milk\nbasemap\t5\t4\t1\t1\t0.5\t1\npool\tC:\\p\\b.milk\nlayer\t0\t0\t6\t0.8\t1\t0.7\t0\t2\t3\t0\t1.5\t0\t1\tC:\\p\\c.milk\nlayer\t1\t7\t2\t0.5\t0\t0\t1\t0\t4\t1\t1\t0\t1\t\n";
        let l = parse(t).unwrap();
        assert_eq!(l.updated, 123);
        assert!(l.locked);
        assert_eq!(l.base_map.fx, 5);
        assert_eq!(l.base_map.twist, 0.5);
        assert_eq!(l.pool.len(), 1);
        assert_eq!(l.layers.len(), 2);
        assert_eq!(l.layers[0].p.blend, 6);
        assert!(!l.layers[0].p.visible);
        assert_eq!(l.layers[0].p.map.fx, 2);
        assert!(!l.layers[0].p.map.sync);
        assert_eq!(l.layers[1].p.kind, 1);
        assert_eq!(l.layers[1].p.style, 7);
        assert!(l.layers[1].path.is_none());
        assert!(l.safety);
        assert_eq!(l.beats_at(1000), None);
        let g = parse("rhythm-viz-live\t1\nbpm\t120\nbeat\t1000\nsafety\t0\n").unwrap();
        assert!(!g.safety);
        assert_eq!(g.beats_at(4000), Some(6.0));
        assert!(g.art.is_none());
    }

    #[test]
    fn judges_reactive_presets() {
        assert!(reactive_ok(&[0.2, 0.6, 0.5, 0.4, 0.0, 0.0]));
        assert!(!reactive_ok(&[0.2, 0.1, 0.5, 0.4, 0.0, 0.0])); // barely reacts
        assert!(!reactive_ok(&[0.2, 0.6, 0.5, 0.05, 0.0, 0.0])); // near black
        assert!(!reactive_ok(&[0.01, 0.6, 0.5, 0.4, 0.0, 0.0])); // stands still
        assert!(!reactive_ok(&[-1.0, -1.0, -1.0, -1.0, 0.0, 0.0])); // couldn't be described
        assert!(parse("rhythm-viz-live\t1\n").unwrap().reactive);
        assert!(!parse("rhythm-viz-live\t1\nreactive\t0\n").unwrap().reactive);
    }

    #[test]
    fn reads_cover_art() {
        let f = std::env::temp_dir().join("rhythm-viz-art-test.rgba");
        std::fs::write(&f, vec![7u8; 2 * 3 * 4]).unwrap();
        let l = parse(&format!("rhythm-viz-live\t1\nart\t2\t3\t{}\n", f.display())).unwrap();
        let a = l.art.clone().unwrap();
        assert_eq!((a.1, a.2), (2, 3));
        assert_eq!(read_art(&a).map(|b| b.len()), Some(24));
        // wrong size: not used
        assert!(read_art(&(f.clone(), 4, 4)).is_none());
        assert!(parse("rhythm-viz-live\t1\nart\t0\t3\tx\n").unwrap().art.is_none());
        let _ = std::fs::remove_file(f);
    }
}
