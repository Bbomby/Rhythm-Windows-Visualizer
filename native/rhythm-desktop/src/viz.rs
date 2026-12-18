//! Rhythm's visualizer, embedded (the optional visualizer add-on; feature "viz"). Fed from the output thread, so it
//! works in exclusive mode too.

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::jni_api::guard;


static VIZ: Mutex<Option<rhythm_viz::desktop::VizHandle>> = Mutex::new(None);

/// Show Rhythm's visualizer window (started on first use). `presetsDir` holds the .milk files.
#[no_mangle]
pub extern "system" fn Java_chromahub_rhythm_desktop_viz_NativeViz_vizShow(mut env: JNIEnv, _c: JClass, presets_dir: JString) -> jboolean {
    let dir: String = env.get_string(&presets_dir).map(|s| s.into()).unwrap_or_default();
    let ok = guard(false, || {
        let mut v = VIZ.lock().unwrap();
        if v.is_none() {
            let opts = rhythm_viz::desktop::Opts { secs: 30.0, windowed: true, allow_unsafe: true, ..rhythm_viz::desktop::Opts::new(PathBuf::from(dir)) };
            match rhythm_viz::desktop::spawn_embedded(opts) {
                Ok(h) => *v = Some(h),
                Err(e) => {
                    crate::set_error(e);
                    return false;
                }
            }
        }
        crate::output::VIZ_TAP.store(true, std::sync::atomic::Ordering::Relaxed);
        v.as_ref().map(|h| h.send(rhythm_viz::desktop::Cmd::Show)).unwrap_or(false)
    });
    if ok {
        JNI_TRUE
    } else {
        JNI_FALSE
    }
}

#[no_mangle]
pub extern "system" fn Java_chromahub_rhythm_desktop_viz_NativeViz_vizHide(_env: JNIEnv, _c: JClass) {
    crate::output::VIZ_TAP.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(h) = VIZ.lock().ok().and_then(|v| v.as_ref().map(|h| h.send(rhythm_viz::desktop::Cmd::Hide))) {
        let _ = h;
    }
}

