// SPDX-License-Identifier: GPL-3.0-or-later
// Desktop versions of the few visualizer types SceneSeeder.kt (shared unchanged) needs from files
// that are not shared: PresetLibrary.kt, VisualDescriptors.kt and VideoLibrary.kt use Android storage,
// MediaCodec and the document picker. Fields and keys are the phone's.
package chromahub.rhythm.app.visualizer

import java.io.File

/** As in PresetLibrary.kt. */
data class PresetRef(val id: String, val name: String, val builtIn: Boolean)

/** As in VisualDescriptors.kt: what a preset looks like (all 0..1 except hue 0..360). */
data class PresetDesc(val motion: Float, val react: Float, val busy: Float, val bright: Float, val hue: Float, val sat: Float) {
    /** false for presets that couldn't be described (stored as -1 so they aren't retried) */
    val valid: Boolean get() = motion >= 0f
}

/** As in VisualDescriptors.kt. Video layers are not on Windows yet, so none are described. */
data class VideoDesc(val bright: Float, val hue: Float, val sat: Float, val motion: Float, val tags: List<String>)

/** The phone's preset descriptors, read from the copy of the phone's visualizer folder. */
object DescriptorIndex {
    @Volatile private var cache: Map<String, PresetDesc>? = null

    fun keyOf(ref: PresetRef): String = ref.id.substringAfterLast('/').substringAfterLast(':')

    /** `.descriptors.tsv` in each pack folder under [phoneDir]`/presets/packs`, then [phoneDir]`/descriptors.tsv`. */
    fun load(phoneDir: File): Map<String, PresetDesc> {
        cache?.let { return it }
        val m = HashMap<String, PresetDesc>(65536)
        File(phoneDir, "presets/packs").listFiles()?.forEach { parseInto(File(it, ".descriptors.tsv"), m) }
        parseInto(File(phoneDir, "descriptors.tsv"), m)
        cache = m
        return m
    }

    private fun parseInto(f: File, out: MutableMap<String, PresetDesc>) {
        if (!f.exists()) return
        f.forEachLine { line ->
            if (line.startsWith("#name\t")) return@forEachLine
            val p = line.split('\t')
            if (p.size < 7) return@forEachLine
            val v = p.subList(1, 7).map { it.toFloatOrNull() ?: return@forEachLine }
            out[p[0]] = PresetDesc(v[0], v[1], v[2], v[3], v[4], v[5])
        }
    }
}

/** As in VideoLibrary.kt: a clip id is `video:<file name>` in a videos folder. */
object VideoLibrary {
    const val PREFIX = "video:"

    fun fileFor(dir: File, id: String): File = File(dir, id.removePrefix(PREFIX))
}

/** As in VisualDescriptors.kt: clip descriptors from the `<clip>.json` sidecars the phone wrote. */
object VideoDescriptors {
    private fun sidecar(f: File) = File(f.parentFile, f.name + ".json")

    fun wordsOf(name: String): List<String> =
        name.substringBeforeLast('.').lowercase().split(Regex("[^a-z]+")).filter { it.length >= 3 && it !in setOf("pixabay", "mp4", "webm", "video") }

    /** Clips auto scenes may use (the phone's "auto" flag), with descriptors. Clips the phone never measured are left out. */
    fun all(dir: File): List<Pair<String, VideoDesc>> =
        dir.listFiles { f -> f.isFile && !f.name.endsWith(".json") }.orEmpty().sortedBy { it.name }.mapNotNull { f ->
            val o = runCatching { org.json.JSONObject(sidecar(f).readText()) }.getOrNull() ?: return@mapNotNull null
            if (!o.optBoolean("auto", true) || !o.has("bright")) return@mapNotNull null
            val tags = o.optJSONArray("tags")?.let { a -> (0 until a.length()).map { a.getString(it).lowercase() } } ?: wordsOf(f.name)
            VideoLibrary.PREFIX + f.name to VideoDesc(o.getDouble("bright").toFloat(), o.getDouble("hue").toFloat(),
                o.getDouble("sat").toFloat(), o.getDouble("motion").toFloat(), tags)
        }
}
