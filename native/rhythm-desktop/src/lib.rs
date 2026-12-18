//! Native side of Rhythm for Windows, called over JNI from
//! `chromahub.rhythm.desktop.audio.NativeAudio` (desktopApp).
//!
//! * decoder: symphonia, native rate and bit depth, interleaved f32 out (no resampling)
//! * output:  WASAPI. Exclusive mode first (bit-perfect at the file's own rate), shared mode as
//!            a fallback (Windows converts to the mix format there).
//! * dpapi:   CryptProtectData / CryptUnprotectData for stored secrets (current Windows user)
//!
//! Speed/pitch (Sonic), ViPER and the DJ renderer stay in Kotlin, between decoder and output.

mod decoder;
mod dpapi;
mod jni_api;
mod output;
mod smtc;
#[cfg(feature = "viz")] // viz-addon
mod viz; // viz-addon

pub use decoder::Decoder;
pub use output::Output;

use std::sync::Mutex;

static LAST_ERROR: Mutex<String> = Mutex::new(String::new());

pub(crate) fn set_error(e: impl std::fmt::Display) {
    if let Ok(mut s) = LAST_ERROR.lock() {
        *s = e.to_string();
    }
}

pub fn last_error() -> String {
    LAST_ERROR.lock().map(|s| s.clone()).unwrap_or_default()
}
