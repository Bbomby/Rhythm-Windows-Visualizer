// SPDX-License-Identifier: GPL-3.0-or-later
// The visualizer add-on's self-tests, run from SelfTest.kt when the add-on is built in.
package chromahub.rhythm.desktop.viz

import androidx.compose.ui.graphics.asSkiaBitmap
import java.io.File

/** Runs the visualizer check asked for by a system property; true when one ran (it may exit the JVM itself). */
fun vizSelfTest(): Boolean {
    System.getProperty("blendfx")?.let { path ->
        // where a saved mix echoes or reverbs, as the visualizer is told (-Pblendfx=<mix .json>)
        val m = chromahub.rhythm.desktop.data.SavedMixes.load(File(path))
        val sr = m.plan.sampleRate
        var spans = 0; var inSpan = false
        for (sec in 0 until (m.plan.length / sr).toInt()) {
            val t = sec.toLong() * sr
            var e = 0.0; var r = 0.0
            for (d in m.plan.decks) {
                d.lanes[chromahub.rhythm.app.djmix.DeckParam.ECHO_SEND]?.let { e = maxOf(e, chromahub.rhythm.desktop.viz.VizModel.sendAt(it.points, t)) }
                d.lanes[chromahub.rhythm.app.djmix.DeckParam.REVERB_SEND]?.let { r = maxOf(r, chromahub.rhythm.desktop.viz.VizModel.sendAt(it.points, t)) }
            }
            val on = e >= 0.02 || r >= 0.02
            if (on && !inSpan) { spans++; println("%d:%02d echo %.2f reverb %.2f".format(sec / 60, sec % 60, e, r)) }
            inSpan = on
        }
        println("${m.plan.decks.size} songs, $spans blends with echo or reverb")
        System.exit(if (spans > 0) 0 else 1)
    }
    System.getProperty("vizseed")?.let { n ->
        vizSeedTest(n.substringAfter("phone:").toIntOrNull() ?: 5, phoneOnly = n.startsWith("phone:"))
        return true
    }
    System.getProperty("vizscene")?.let { path ->
        vizSceneTest(File(path), File(System.getProperty("vizout") ?: "live-test.txt"))
        return true
    }
    if (System.getProperty("viz") != null) {
        val dir = File(System.getProperty("rhythm.native.dir"), "presets")
        val ok = NativeViz.vizShow(dir.absolutePath)
        println("visualizer window opens: " + (if (ok) "PASS" else "FAIL"))
        Thread.sleep(8000)
        NativeViz.vizHide()
        System.exit(if (ok) 0 else 1)
    }
    return false
}

/**
 * A phone scene (saved or auto) as the visualizer windows get it, no player needed:
 * -Pvizscene=<scene .json> -Pvizout=<file>. Writes a live.txt (fresh for 10 minutes) for
 * `rhythm-viz-win --live <file>` and prints which layers were found.
 */
private fun vizSceneTest(scene: File, out: File) {
    val cfg = chromahub.rhythm.desktop.platform.AppDirs.config
    val o = org.json.JSONObject(scene.readText())
    val sc = chromahub.rhythm.app.visualizer.Scene.parse((o.optJSONObject("scene") ?: o).toString()) ?: error("not a scene: $scene")
    val t0 = System.currentTimeMillis()
    val all = chromahub.rhythm.desktop.viz.VizModel.indexPresets(File(System.getProperty("rhythm.native.dir"), "presets"),
        listOf(File(cfg, "visualizer-phone/presets"), File(cfg, "visualizer/presets")))
    val byId = all.associateBy { it.id }
    val byName = all.associateBy { it.file.name.lowercase() }
    fun resolve(id: String): File? = if (id.startsWith("video:") || id == "classic") null
        else (byId[id] ?: byName[id.substringAfterLast('/').substringAfter(':').lowercase()])?.file
    println("presets: ${all.size} in ${System.currentTimeMillis() - t0} ms")
    println("base: ${sc.baseName} -> ${resolve(sc.basePresetId) ?: "MISSING"} | mapping ${sc.baseMap.fx}")
    sc.layers.forEachIndexed { i, l ->
        val where = when (l.kind) { 1 -> "classic style ${l.style}"; 2 -> "video (skipped on Windows)"; else -> resolve(l.presetId)?.path ?: "MISSING" }
        println("  layer ${i + 1}: ${l.name} | blend ${l.blend} opacity %.2f entry ${l.entry} fx ${l.fx} | $where".format(l.opacity))
    }
    val text = "rhythm-viz-live\t1\nupdated\t${System.currentTimeMillis() + 600_000}\nchroma\t1.0\n" +
        chromahub.rhythm.desktop.viz.VizModel.sceneText(sc, resolve(sc.basePresetId), 140f, emptyList(), { id -> chromahub.rhythm.app.visualizer.VideoLibrary.fileFor(File(cfg, "visualizer-phone/videos"), id).takeIf { it.isFile } }, ::resolve)
    out.writeText(text)
    println("wrote ${out.absolutePath}")
    System.exit(0)
}

/**
 * Auto scenes as the Layers page makes them, no window: -Pvizseed=<songs>. Takes analysed Navidrome songs,
 * reads their cover colours, runs the phone's SceneSeeder over the PC's presets and the phone's descriptors,
 * and checks every scene's presets are found here. Nothing is saved.
 */
private fun vizSeedTest(count: Int, phoneOnly: Boolean) = kotlinx.coroutines.runBlocking {
    val cfg = chromahub.rhythm.desktop.platform.AppDirs.config
    val phone = File(cfg, "visualizer-phone")
    val presets = chromahub.rhythm.desktop.viz.VizModel.indexPresets(null, listOf(File(phone, "presets"), File(cfg, "visualizer/presets")))
    val byId = presets.associateBy { it.id }
    val byName = presets.associateBy { it.file.name.lowercase() }
    val descs = chromahub.rhythm.app.visualizer.DescriptorIndex.load(phone)
    println("presets ${presets.size} | descriptors ${descs.size}")
    val lib = chromahub.rhythm.desktop.data.NavidromeLibrary()
    check(lib.isConnected()) { "not signed in to Navidrome" }
    val songs = lib.allSongs().filter { t ->
        (t.source as? chromahub.rhythm.desktop.data.Track.Source.Navidrome)?.let { chromahub.rhythm.desktop.autodj.Analysis.isCached(chromahub.rhythm.desktop.autodj.Analysis.songId(it.songId)) } == true
    }.filter { t ->
        // phone:<n> takes songs the phone made an auto scene for, to compare with it
        !phoneOnly || File(phone, "autoscenes/" + chromahub.rhythm.desktop.autodj.Analysis.songId((t.source as chromahub.rhythm.desktop.data.Track.Source.Navidrome).songId)
            .replace(Regex("[^A-Za-z0-9._-]"), "_") + ".json").isFile
    }.shuffled().take(count)
    var ok = songs.isNotEmpty()
    for (t in songs) {
        val key = chromahub.rhythm.desktop.autodj.Analysis.songId((t.source as chromahub.rhythm.desktop.data.Track.Source.Navidrome).songId)
        val bmp = t.artUrl?.let { chromahub.rhythm.desktop.ui.ArtCache.load(it) }?.let { img ->
            val sk = img.asSkiaBitmap()
            val info = org.jetbrains.skia.ImageInfo(sk.width, sk.height, org.jetbrains.skia.ColorType.RGBA_8888, org.jetbrains.skia.ColorAlphaType.UNPREMUL)
            sk.readPixels(info, sk.width * 4, 0, 0)?.let { android.graphics.Bitmap.fromRgba(it, sk.width, sk.height) }
        }
        val (hues, sat) = chromahub.rhythm.app.visualizer.SceneSeeder.artColours(bmp)
        val input = chromahub.rhythm.app.visualizer.SeedInput(key, t.title, t.artist, t.album, t.genre, t.durationMs / 1000f,
            chromahub.rhythm.desktop.autodj.Analysis.cached(key), hues, sat)
        val t0 = System.currentTimeMillis()
        val a = chromahub.rhythm.app.visualizer.SceneSeeder.generate(input, 0,
            presets.map { chromahub.rhythm.app.visualizer.PresetRef(it.id, it.name, false) }, descs, emptyList(),
            chromahub.rhythm.app.visualizer.SceneSeeder.Options(allowVideos = false))
        val ms = System.currentTimeMillis() - t0
        if (a == null) { println("FAIL ${t.artist} - ${t.title}: no scene"); ok = false; continue }
        fun found(id: String) = byId[id] ?: byName[id.substringAfterLast('/').substringAfter(':').lowercase()]
        val missing = (listOf(a.scene.basePresetId) + a.scene.layers.filter { it.kind == 0 }.map { it.presetId } + a.pool).filter { found(it) == null }
        println((if (missing.isEmpty()) "PASS " else "FAIL ") + "${t.artist} - ${t.title} | $ms ms | cover ${if (bmp != null) "%d hues sat %.2f".format(hues.size, sat) else "none"} | ${a.why}")
        if (missing.isNotEmpty()) { println("  not found: $missing"); ok = false }
        File(phone, "autoscenes/" + key.replace(Regex("[^A-Za-z0-9._-]"), "_") + ".json").takeIf { it.isFile }?.let { f ->
            println("  phone: " + chromahub.rhythm.app.visualizer.AutoScene.parse(f.readText())?.why)
        }
    }
    System.exit(if (ok) 0 else 1)
}
