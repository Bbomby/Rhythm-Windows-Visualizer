// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import androidx.compose.ui.window.rememberWindowState
import chromahub.rhythm.desktop.audio.NativeAudio
import chromahub.rhythm.desktop.ui.LoginScreen
import chromahub.rhythm.desktop.ui.MainScreen
import chromahub.rhythm.desktop.ui.RhythmTheme
import chromahub.rhythm.desktop.ui.audioChromatic
import java.io.File

fun main(args: Array<String>) {
    chromahub.rhythm.desktop.platform.AppLog.start()
    if (!NativeAudio.loaded) System.err.println("E/Rhythm: native audio library missing; playback is unavailable")
    val model = AppModel()
    // --visualizer: open the visualizer window too (when the add-on is in this build)
    if ("--visualizer" in args) model.viz?.openWindow()
    // --section Settings: open on that page (for checks and shortcuts)
    args.indexOf("--section").takeIf { it >= 0 && it + 1 < args.size }?.let { i -> Section.entries.firstOrNull { it.name.equals(args[i + 1], true) }?.let(model::open) }
    args.indexOf("--play").takeIf { it >= 0 && it + 1 < args.size }?.let { model.playPath(File(args[it + 1])) }
    application {
        Window(
            onCloseRequest = { model.saveSession(); model.player.stop(); exitApplication() },
            title = "Rhythm",
            icon = androidx.compose.ui.res.painterResource("rhythm.png"),
            state = rememberWindowState(size = DpSize(1360.dp, 860.dp)),
        ) {
            // media keys and the Windows media flyout
            androidx.compose.runtime.LaunchedEffect(Unit) {
                if (!NativeAudio.loaded || !NativeAudio.smtcInit(window.windowHandle)) {
                    System.err.println("W/Rhythm: media controls unavailable: " + runCatching { NativeAudio.lastError() }.getOrDefault(""))
                    return@LaunchedEffect
                }
                var shown = ""
                while (true) {
                    when (NativeAudio.smtcPoll()) {
                        0 -> model.player.setPaused(false)
                        1, 2 -> model.player.setPaused(true)
                        6 -> model.player.next()
                        7 -> model.player.previous()
                        -1 -> {
                            val st = model.player.state.value
                            val t = if (st.current?.source is chromahub.rhythm.desktop.data.Track.Source.Mix) model.mixSong ?: st.current else st.current
                            val key = "${t?.title}|${t?.artist}|${st.playing}"
                            if (t != null && key != shown) { shown = key; NativeAudio.smtcUpdate(t.title, t.artist, t.album, st.playing) }
                            kotlinx.coroutines.delay(150)
                        }
                    }
                }
            }
            RhythmTheme {
                Surface(
                    color = MaterialTheme.colorScheme.background,
                    modifier = Modifier.audioChromatic(model.chromaticOn, model.chromaticIntensity) { model.player.heardBehind() }.onKeyEvent { e ->
                        if (e.type == KeyEventType.KeyUp && e.key == Key.Spacebar) { model.playPause(); true } else false
                    },
                ) {
                    if (model.ready) MainScreen(model, onVisualizer = model.viz?.let { v -> { v.openWindow() } }) else LoginScreen(model)
                }
            }
        }
    }
}
