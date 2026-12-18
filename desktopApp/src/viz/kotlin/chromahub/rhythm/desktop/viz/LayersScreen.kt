// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Save
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.background
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import chromahub.rhythm.app.visualizer.LayerMapping
import chromahub.rhythm.app.visualizer.LayerSpec
import chromahub.rhythm.desktop.AppModel
import chromahub.rhythm.desktop.viz.VizModel

/** The phone's Layers sheet on Windows: the scene of the song playing, edited live in every visualizer window. */
@Composable
fun LayersScreen(m: AppModel, v: chromahub.rhythm.desktop.viz.VizModel) {

    var picking by remember { mutableStateOf<((chromahub.rhythm.desktop.viz.PresetRef) -> Unit)?>(null) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Visualizer layers", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
            OutlinedButton(onClick = { v.nextBase() }) { Icon(Icons.Rounded.SkipNext, null); Text("Next preset") }
            Spacer(Modifier.width(8.dp))
            if (v.autoScenes && v.songKey != null && v.source?.locked != true) {
                OutlinedButton(onClick = { v.reroll() }) { Icon(Icons.Rounded.Refresh, null); Text("Reroll") }
                Spacer(Modifier.width(8.dp))
            }
            if (v.hasSavedHere() && !v.edited) {
                OutlinedButton(onClick = { v.deleteSaved() }) { Icon(Icons.Rounded.Delete, null); Text("Forget saved scene") }
                Spacer(Modifier.width(8.dp))
            }
            FilledTonalButton(onClick = { v.save() }, enabled = v.songKey != null && v.scene != null) { Icon(Icons.Rounded.Save, null); Text("Save for this song") }
        }
        Text(
            buildString {
                append(v.songTitle ?: "Nothing playing: the visualizer windows change presets on their own")
                v.source?.let { append("  ·  ").append(it.label) }
                if (v.edited) append("  ·  edited (not saved)")
            },
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        v.source?.why?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        Text("${v.presets.size} presets (built-in and the phone's packs)", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(8.dp))
        LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxSize()) {
            item { FlashSafetyCard(v) }
            item {
                Card {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Auto scenes", fontWeight = FontWeight.SemiBold)
                            Text(
                                "Songs with no scene get one made the phone's way, from their drops, tempo, genre words and cover colours. " +
                                    "Kept on this PC once the song is analysed; the phone's own scenes are used first.",
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(v.autoScenes, { v.changeAutoScenes(it) })
                    }
                }
            }
            item {
                Card {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Image layer", fontWeight = FontWeight.SemiBold)
                            Text(
                                (if (v.imageCount == 0) "Put pictures (PNG, JPG, WebP) in ${v.imagesDir.absolutePath} (subfolders too). "
                                else "${v.imageCount} pictures" + (if (v.imageFolders.isEmpty()) " in ${v.imagesDir.absolutePath}" else "") + (v.imageName?.let { ", showing $it" } ?: "") + ". ") +
                                    "A random one is layered over the scene with a random blend, opacity and motion, and changes every 2 to 6 phrases.",
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            v.imageFolders.forEach { d ->
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text("Also: ${d.absolutePath}", style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f, fill = false))
                                    TextButton(onClick = { v.removeImageFolder(d) }) { Text("Remove") }
                                }
                            }
                        }
                        OutlinedButton(onClick = {
                            val fc = javax.swing.JFileChooser(System.getProperty("user.home") + "\\Pictures").apply {
                                fileSelectionMode = javax.swing.JFileChooser.DIRECTORIES_ONLY
                                dialogTitle = "Add a picture folder for the image layer"
                            }
                            if (fc.showOpenDialog(null) == javax.swing.JFileChooser.APPROVE_OPTION) v.addImageFolder(fc.selectedFile)
                        }) { Text("Add folder") }
                        Spacer(Modifier.width(8.dp))
                        OutlinedButton(onClick = { v.nextImage() }, enabled = v.imagesOn) { Text("Next picture") }
                        Spacer(Modifier.width(8.dp))
                        Switch(v.imagesOn, { v.changeImagesOn(it) })
                    }
                }
            }
            item {
                Card {
                    Column {
                        Text("Datamosh on hard bass · ${(v.mosh * 100).toInt()}%", fontWeight = FontWeight.SemiBold)
                        Text(
                            "When the bass hits really hard, the picture freezes and smears along its own motion like a broken video stream, " +
                                "then eases back over a beat. At most every 4 beats, on the beat. 0% turns it off. The flash limiter still checks every frame.",
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Slider(v.mosh, { v.changeMosh(it) }, valueRange = 0f..1f, modifier = Modifier.widthIn(max = 420.dp))
                    }
                }
            }
            item {
                Card {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Reactive presets only", fontWeight = FontWeight.SemiBold)
                            Text(
                                "When presets change on their own, use only the ${v.reactive.size} of ${v.presets.size} that react to the music, " +
                                    "aren't near-black and keep moving (from the phone's preset descriptors). Song scenes keep their own presets. " +
                                    "The stream window follows this too.",
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(v.reactiveOnly, { v.changeReactiveOnly(it) })
                    }
                }
            }
            item {
                Card {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Base", fontWeight = FontWeight.SemiBold, modifier = Modifier.width(80.dp))
                        Text(v.basePreset?.name ?: "—", maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        TextButton(onClick = { picking = { p -> v.setBase(p) } }) { Text("Change") }
                    }
                    MappingRow(v.scene?.baseMap ?: LayerMapping()) { v.setBaseMap(it) }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Chromatic", modifier = Modifier.width(110.dp))
                        Slider(v.chroma, { v.changeChroma(it) }, valueRange = 0f..2f, modifier = Modifier.weight(1f))
                        Text("%.2f".format(v.chroma), modifier = Modifier.width(48.dp))
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Change preset", modifier = Modifier.width(110.dp))
                        Choice(listOf("TIMER" to "On a timer", "PHRASE" to "Every few phrases", "SECTION" to "On section changes"), v.changeMode) { v.changeChangeMode(it) }
                        Spacer(Modifier.width(12.dp))
                        if (v.changeMode == "TIMER") Stepper("${v.cycleSecs} s", { v.changeCycleSecs(v.cycleSecs - 5) }, { v.changeCycleSecs(v.cycleSecs + 5) })
                        else if (v.changeMode == "PHRASE") Stepper("every ${v.phrasesPerChange}", { v.changePhrasesPerChange(v.phrasesPerChange - 1) }, { v.changePhrasesPerChange(v.phrasesPerChange + 1) })
                    }
                    if (v.source?.locked == true) Text("A saved scene keeps its base preset.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            val layers = v.scene?.layers.orEmpty()
            itemsIndexed(layers) { i, l -> LayerCard(v, i, l, layers.size) { picking = it } }
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val full = layers.size >= VizModel.MAX_EXTRA
                    FilledTonalButton(onClick = { picking = { p -> v.addPresetLayer(p) } }, enabled = !full) { Icon(Icons.Rounded.Add, null); Text("Preset layer") }
                    Spacer(Modifier.width(8.dp))
                    var open by remember { mutableStateOf(false) }
                    Box {
                        OutlinedButton(onClick = { open = true }, enabled = !full) { Icon(Icons.Rounded.Add, null); Text("Classic layer") }
                        DropdownMenu(open, { open = false }) {
                            VizModel.CLASSIC_STYLES.forEachIndexed { k, s -> DropdownMenuItem({ Text(s) }, { open = false; v.addClassicLayer(k) }) }
                        }
                    }
                    if (full) Text("  11 layers is the most a scene holds", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(24.dp))
            }
        }
    }
    picking?.let { onPick -> PresetPicker(v, onDismiss = { picking = null }) { onPick(it); picking = null } }
}

@Composable
private fun Card(content: @Composable () -> Unit) {
    Surface(shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) { content() }
    }
}

@Composable
private fun LayerCard(v: VizModel, i: Int, l: LayerSpec, count: Int, pick: (((chromahub.rhythm.desktop.viz.PresetRef) -> Unit)) -> Unit) {
    Card {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val on = v.shown.getOrElse(i) { true }
            Box(Modifier.size(10.dp).clip(CircleShape).background(if (on) Color(0xFF6BD88B) else Color(0xFF5A5A66)))
            Spacer(Modifier.width(8.dp))
            val kind = when (l.kind) { LayerSpec.KIND_CLASSIC -> "Classic"; LayerSpec.KIND_VIDEO -> "Video"; else -> "Preset" }
            Column(Modifier.weight(1f)) {
                Text("${i + 1}. ${l.name.ifBlank { l.presetId }}", fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(kind + if (l.kind == LayerSpec.KIND_PRESET && v.resolve(l.presetId) == null) " · preset not on this PC" else "", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (l.kind == LayerSpec.KIND_PRESET) TextButton(onClick = { pick { p -> v.updateLayer(i, l.copy(presetId = p.id, name = p.name)) } }) { Text("Change") }
            IconButton(onClick = { v.moveLayer(i, -1) }, enabled = i > 0) { Icon(Icons.Rounded.ArrowUpward, "Up") }
            IconButton(onClick = { v.moveLayer(i, 1) }, enabled = i < count - 1) { Icon(Icons.Rounded.ArrowDownward, "Down") }
            IconButton(onClick = { v.removeLayer(i) }) { Icon(Icons.Rounded.Close, "Remove") }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Blend", modifier = Modifier.width(110.dp))
            Choice(LayerSpec.BLEND_ORDER.map { it to LayerSpec.BLEND_NAMES[it] }, l.blend) { v.updateLayer(i, l.copy(blend = it)) }
            Spacer(Modifier.width(12.dp))
            Text("Opacity")
            Slider(l.opacity, { v.updateLayer(i, l.copy(opacity = it)) }, valueRange = 0f..1f, modifier = Modifier.weight(1f))
            Text("${(l.opacity * 100).toInt()}%", modifier = Modifier.width(48.dp))
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Reacts to", modifier = Modifier.width(110.dp))
            Choice(LayerSpec.BAND_NAMES.mapIndexed { k, s -> k to s }, l.band) { v.updateLayer(i, l.copy(band = it)) }
            if (l.band != 0) {
                Spacer(Modifier.width(12.dp)); Text("Amount")
                Slider(l.bandAmount, { v.updateLayer(i, l.copy(bandAmount = it)) }, valueRange = 0f..1f, modifier = Modifier.weight(1f))
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Shown", modifier = Modifier.width(110.dp))
            Choice(LayerSpec.ENTRY_NAMES.mapIndexed { k, s -> k to s }, l.entry) { v.updateLayer(i, l.copy(entry = it)) }
            if (l.entry == LayerSpec.ENTRY_AFTER_PHRASES) {
                Spacer(Modifier.width(12.dp))
                Stepper("${l.entryPhrases} phrase${if (l.entryPhrases == 1) "" else "s"}",
                    { v.updateLayer(i, l.copy(entryPhrases = (l.entryPhrases - 1).coerceAtLeast(1))) },
                    { v.updateLayer(i, l.copy(entryPhrases = (l.entryPhrases + 1).coerceAtMost(64))) })
            }
        }
        if (l.kind == LayerSpec.KIND_CLASSIC) Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Style", modifier = Modifier.width(110.dp))
            Choice(VizModel.CLASSIC_STYLES.mapIndexed { k, s -> k to s }, l.style) { v.updateLayer(i, l.copy(style = it, name = VizModel.CLASSIC_STYLES[it])) }
        }
        MappingRow(l.mapping) { v.updateLayer(i, l.withMapping(it)) }
    }
}

/** Mapping picker (families then variants, as on the phone) with sync and the three shared controls. */
@Composable
private fun MappingRow(mp: LayerMapping, onChange: (LayerMapping) -> Unit) {
    val fam = LayerSpec.familyOf(mp.fx)
    val variant = fam.variantOf(mp)
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Mapping", modifier = Modifier.width(110.dp))
        Choice(LayerSpec.FAMILIES.map { it to it.name }, fam) { f -> val vv = f.variants[0]; onChange(mp.copy(fx = vv.fx, twist = vv.twist)) }
        if (fam.variants.size > 1) {
            Spacer(Modifier.width(8.dp))
            Choice(fam.variants.map { it to it.name }, variant) { vv -> onChange(mp.copy(fx = vv.fx, twist = vv.twist)) }
        }
        if (mp.fx != 0) {
            Spacer(Modifier.width(12.dp))
            Text("On the beat"); Switch(mp.sync, { onChange(mp.copy(sync = it)) })
            Spacer(Modifier.width(8.dp))
            Stepper("detail ${mp.detail}", { onChange(mp.copy(detail = (mp.detail - 1).coerceAtLeast(1))) }, { onChange(mp.copy(detail = (mp.detail + 1).coerceAtMost(6))) })
        }
    }
    if (mp.fx != 0) Row(verticalAlignment = Alignment.CenterVertically) {
        Spacer(Modifier.width(110.dp))
        Text("Speed"); Slider(mp.speed, { onChange(mp.copy(speed = it)) }, valueRange = 0f..4f, modifier = Modifier.weight(1f))
        Text("Twist"); Slider(mp.twist, { onChange(mp.copy(twist = it)) }, valueRange = -1f..1f, modifier = Modifier.weight(1f))
        Text("Depth"); Slider(mp.depth, { onChange(mp.copy(depth = it)) }, valueRange = 0.5f..2f, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun <T> Choice(options: List<Pair<T, String>>, selected: T, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }) { Text(options.firstOrNull { it.first == selected }?.second ?: "—", maxLines = 1) }
        DropdownMenu(open, { open = false }) {
            options.forEach { (k, s) -> DropdownMenuItem({ Text(s) }, { open = false; onPick(k) }) }
        }
    }
}

@Composable
private fun Stepper(label: String, minus: () -> Unit, plus: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = minus) { Text("−") }
        Text(label)
        TextButton(onClick = plus) { Text("+") }
    }
}

@Composable
private fun PresetPicker(v: VizModel, onDismiss: () -> Unit, onPick: (chromahub.rhythm.desktop.viz.PresetRef) -> Unit) {
    var q by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
        title = { Text("Pick a preset") },
        text = {
            Column(Modifier.width(560.dp)) {
                OutlinedTextField(q, { q = it }, singleLine = true, placeholder = { Text("Search ${v.presets.size} presets") }, leadingIcon = { Icon(Icons.Rounded.Search, null) }, modifier = Modifier.fillMaxWidth())
                val hits = remember(q, v.presets) { v.search(q) }
                LazyColumn(Modifier.heightIn(max = 420.dp).padding(top = 8.dp)) {
                    itemsIndexed(hits) { _, p ->
                        TextButton(onClick = { onPick(p) }, modifier = Modifier.fillMaxWidth()) {
                            Column(Modifier.fillMaxWidth()) {
                                Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(p.id.substringBeforeLast('/').removePrefix("file:").removePrefix("asset:").ifBlank { "built-in" }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            }
        },
    )
}

/**
 * Flash safety (photosensitive epilepsy): on by default. Off needs a confirmation, shows a
 * warning while off, and only affects Rhythm's own window, never the stream window.
 */
@Composable
private fun FlashSafetyCard(v: VizModel) {
    var asking by remember { mutableStateOf(false) }
    Card {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Flash safety", fontWeight = FontWeight.SemiBold)
                Text(
                    "Holds back strobing and flashing (no more than 3 flashes a second, red flashes included) and lands " +
                        "pulses on the beat. Presets that keep flashing are skipped. The stream window (rhythm-viz-win) always keeps it on.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Switch(v.flashSafety, { on -> if (on) v.changeFlashSafety(true) else asking = true })
        }
        if (!v.flashSafety) {
            Text(
                "Flash safety is OFF in this window: it can strobe and flash, which can trigger seizures in people with photosensitive epilepsy. " +
                    "Don't capture or share this window.",
                color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold,
            )
        }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            title = { Text("Turn flash safety off?") },
            text = {
                Text(
                    "Without it, presets and layers can strobe or flash faster than 3 times a second, which can trigger seizures in people " +
                        "with photosensitive epilepsy. This only affects the visualizer window inside Rhythm; the stream window " +
                        "(rhythm-viz-win) keeps flash safety on regardless."
                )
            },
            confirmButton = { TextButton(onClick = { asking = false; v.changeFlashSafety(false) }) { Text("Turn off", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { asking = false }) { Text("Keep it on") } },
        )
    }
}
