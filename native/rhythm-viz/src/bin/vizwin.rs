//! rhythm-viz-win: Rhythm's MilkDrop visualizer as a Windows window, fed by WASAPI loopback,
//! so it reacts to whatever this PC is playing (the phone's music through scrcpy, the player, etc.).
//!
//!   rhythm-viz-win [--presets DIR] [--secs N] [--windowed]
//!
//! Keys: Space / Right = next preset, Left = previous, F or F11 = full screen on/off, Esc = quit.
#![windows_subsystem = "windows"]

fn main() {
    rhythm_viz::desktop::run_standalone(rhythm_viz::desktop::parse_opts());
}
