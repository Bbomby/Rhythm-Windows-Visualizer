// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop.viz

import androidx.compose.runtime.Composable
import chromahub.rhythm.desktop.AppModel
import chromahub.rhythm.desktop.addon.VisualizerAddon
import chromahub.rhythm.desktop.ui.LayersScreen
import java.io.File

/** The visualizer add-on as Rhythm's core sees it (found by name; see VisualizerAddon.load). */
class VisualizerAddonImpl(private val app: AppModel) : VisualizerAddon {
    val model = VizModel(app)
    override fun start() = model.start()
    @Composable override fun LayersPage() = LayersScreen(app, model)
    override fun openWindow() {
        val dir = listOfNotNull(System.getProperty("rhythm.native.dir"), System.getProperty("compose.application.resources.dir"))
            .map { File(it, "presets") }.firstOrNull { it.isDirectory } ?: return
        if (!NativeViz.vizShow(dir.absolutePath)) System.err.println("E/Rhythm: visualizer: " + chromahub.rhythm.desktop.audio.NativeAudio.lastError())
    }
}
