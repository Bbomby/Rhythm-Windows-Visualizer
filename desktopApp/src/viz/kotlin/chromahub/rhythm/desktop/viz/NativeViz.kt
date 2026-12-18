// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop.viz

import chromahub.rhythm.desktop.audio.NativeAudio

/** The embedded visualizer window in rhythm_desktop.dll (built with its "viz" feature). */
object NativeViz {
    init { check(NativeAudio.loaded) { "native library not loaded" } }
    /** Shows Rhythm's visualizer window (started on first use); [presetsDir] holds the .milk files. */
    @JvmStatic external fun vizShow(presetsDir: String): Boolean
    @JvmStatic external fun vizHide()
}
