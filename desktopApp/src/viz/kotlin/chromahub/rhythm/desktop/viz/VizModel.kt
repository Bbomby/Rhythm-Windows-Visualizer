// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop.viz

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import chromahub.rhythm.app.visualizer.LayerMapping
import chromahub.rhythm.app.visualizer.LayerSpec
import chromahub.rhythm.app.visualizer.AutoScene
import chromahub.rhythm.app.visualizer.DescriptorIndex
import chromahub.rhythm.app.visualizer.Scene
import chromahub.rhythm.app.visualizer.SceneSeeder
import chromahub.rhythm.app.visualizer.SeedInput
import chromahub.rhythm.app.visualizer.SongMap
import chromahub.rhythm.desktop.AppModel
import chromahub.rhythm.desktop.autodj.Analysis
import chromahub.rhythm.desktop.data.Track
import chromahub.rhythm.desktop.platform.AppDirs
import chromahub.rhythm.desktop.platform.DesktopContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.compose.ui.graphics.asSkiaBitmap
import chromahub.rhythm.desktop.ui.ArtCache
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/**
 * The phone's visualizer scenes on Windows: picks the scene for the song playing (saved on this PC,
 * saved on the phone, or the phone's auto scene), runs the layer entry rules (drops, builds, breaks,
 * phrases, intro & finale) and the preset changes, and writes the result to
 * `%APPDATA%\Rhythm\visualizer\live.txt`, which every visualizer window follows (Rhythm's own and
 * rhythm-viz-win, the one the stream captures). The phone's files are read from
 * `%APPDATA%\Rhythm\visualizer-phone` (a copy, never written); scenes saved here go to
 * `%APPDATA%\Rhythm\visualizer\scenes`.
 */
/** A preset: its scene id (`asset:<file>` or `file:<path under presets>`), name and file. */
data class PresetRef(val id: String, val name: String, val file: File)

class VizModel(private val app: AppModel) {
    val phoneDir = File(AppDirs.config, "visualizer-phone")
    val deskDir = File(AppDirs.config, "visualizer").apply { mkdirs() }
    private val liveFile = File(deskDir, "live.txt")
    private val deskScenes = File(deskDir, "scenes").apply { mkdirs() }
    private val prefs = DesktopContext.getSharedPreferences("visualizer_desktop", 0)

    data class Source(val label: String, val locked: Boolean, val pool: List<String>, val why: String?)

    /** Every preset: built-ins (`asset:`), the phone's packs and the desktop's own (`file:<path under presets>`). */
    var presets by mutableStateOf<List<PresetRef>>(emptyList()); private set
    private var byId: Map<String, PresetRef> = emptyMap()
    private var byFileName: Map<String, PresetRef> = emptyMap()

    var songKey by mutableStateOf<String?>(null); private set
    var songTitle by mutableStateOf<String?>(null); private set
    /** The scene shown (a working copy: edits apply at once, [save] keeps them for this song). */
    var scene by mutableStateOf<Scene?>(null); private set
    var source by mutableStateOf<Source?>(null); private set
    var edited by mutableStateOf(false); private set
    var basePreset by mutableStateOf<PresetRef?>(null); private set
    /** Which extra layers the entry rules show right now. */
    var shown by mutableStateOf<List<Boolean>>(emptyList()); private set
    var map by mutableStateOf<SongMap?>(null); private set

    // Declared before the state below: property initialisers run in order, and those read it.
    private val phoneXml: Map<String, String> by lazy {
        val f = File(phoneDir, "prefs/visualizer_settings.xml")
        if (!f.isFile) return@lazy emptyMap()
        val out = HashMap<String, String>()
        val text = f.readText()
        Regex("<(?:float|int|boolean|long) name=\"([^\"]+)\" value=\"([^\"]*)\"").findAll(text).forEach { out[it.groupValues[1]] = it.groupValues[2] }
        Regex("<string name=\"([^\"]+)\">([^<]*)</string>").findAll(text).forEach { out[it.groupValues[1]] = it.groupValues[2] }
        out
    }

    var chroma by mutableStateOf(prefs.getFloat("chroma", phoneChroma())); private set
    var changeMode by mutableStateOf(prefs.getString("change_mode", phonePref("change_mode") ?: "PHRASE") ?: "PHRASE"); private set
    var cycleSecs by mutableStateOf(prefs.getInt("cycle_seconds", phonePref("cycle_seconds")?.toIntOrNull() ?: 30)); private set
    var phrasesPerChange by mutableStateOf(prefs.getInt("phrases_per_change", phonePref("phrases_per_change")?.toIntOrNull() ?: 2)); private set

    /**
     * Flash limiter in Rhythm's own visualizer window (on by default). Turning it off never
     * reaches rhythm-viz-win, the window the stream captures: that one always keeps it on.
     */
    var flashSafety by mutableStateOf(prefs.getBoolean("flash_safety", true)); private set
    fun changeFlashSafety(on: Boolean) { flashSafety = on; prefs.edit().putBoolean("flash_safety", on).apply(); touch() }

    fun changeChroma(v: Float) { chroma = v.coerceIn(0f, 2f); prefs.edit().putFloat("chroma", chroma).apply(); touch() }
    fun changeChangeMode(v: String) { changeMode = v; prefs.edit().putString("change_mode", v).apply() }
    fun changeCycleSecs(v: Int) { cycleSecs = v.coerceIn(5, 600); prefs.edit().putInt("cycle_seconds", cycleSecs).apply() }
    fun changePhrasesPerChange(v: Int) { phrasesPerChange = v.coerceIn(1, 16); prefs.edit().putInt("phrases_per_change", phrasesPerChange).apply() }

    @Volatile private var dirty = true
    private fun touch() { dirty = true }

    fun start() {
        app.scope.launch(Dispatchers.IO) { indexPresets() }
        app.scope.launch { loop() }
    }

    // ------------------------------------------------------------------ presets

    private fun builtinDir(): File? = listOfNotNull(System.getProperty("rhythm.native.dir"), System.getProperty("compose.application.resources.dir"))
        .map { File(it, "presets") }.firstOrNull { it.isDirectory }

    private fun indexPresets() {
        val out = indexPresets(builtinDir(), listOf(File(phoneDir, "presets"), File(deskDir, "presets")))
        val ids = HashMap<String, PresetRef>(out.size * 2)
        val names = HashMap<String, PresetRef>(out.size * 2)
        for (p in out) { ids.putIfAbsent(p.id, p); names.putIfAbsent(p.file.name.lowercase(), p) }
        byId = ids; byFileName = names; presets = out
        val descs = chromahub.rhythm.app.visualizer.DescriptorIndex.load(phoneDir)
        reactive = out.filter { p -> descs[p.file.name]?.let(::reactiveOk) ?: true }
        // a song that started before the index was ready gets its base preset now
        if (basePreset == null) basePreset = scene?.basePresetId?.let { resolve(it) } ?: randomBase()
        touch()
    }

    /** A video layer's clip: this PC's videos folder first, then the copy of the phone's. */
    fun videoFile(id: String): File? = listOf(File(deskDir, "videos"), File(phoneDir, "videos"))
        .map { chromahub.rhythm.app.visualizer.VideoLibrary.fileFor(it, id) }.firstOrNull { it.isFile }

    /** A scene's preset id as a file here; a pack the PC lacks still finds the same file name elsewhere. */
    fun resolve(id: String): PresetRef? {
        if (id.startsWith("video:") || id == "classic") return null
        byId[id]?.let { return it }
        return byFileName[id.substringAfterLast('/').substringAfter(':').lowercase()]
    }

    fun search(q: String, limit: Int = 60): List<PresetRef> {
        val words = q.lowercase().split(' ').filter { it.isNotBlank() }
        return presets.asSequence().filter { p -> words.all { p.name.lowercase().contains(it) } }.take(limit).toList()
    }

    // ------------------------------------------------------------------ scenes

    private fun keyOf(t: Track?): String? = when (val s = t?.source) {
        is Track.Source.Navidrome -> Analysis.songId(s.songId)
        is Track.Source.LocalFile -> "LOCAL::" + s.path
        else -> null
    }

    private fun fileName(key: String) = key.replace(Regex("[^A-Za-z0-9._-]"), "_") + ".json"

    private fun loadScene(key: String): Pair<Scene, Source>? {
        val name = fileName(key)
        File(deskScenes, name).takeIf { it.isFile }?.let { f -> Scene.parse(f.readText())?.let { return it to Source("Saved on this PC", true, emptyList(), null) } }
        File(phoneDir, "scenes/$name").takeIf { it.isFile }?.let { f -> Scene.parse(f.readText())?.let { return it to Source("Saved on the phone", true, emptyList(), null) } }
        File(phoneDir, "autoscenes/$name").takeIf { it.isFile }?.let { f ->
            runCatching {
                val o = JSONObject(f.readText())
                val sc = Scene.parse(o.getJSONObject("scene").toString())!!
                val pool = o.optJSONArray("pool")?.let { a -> (0 until a.length()).map { a.getString(it) } }.orEmpty()
                sc to Source("Auto scene from the phone", false, pool, o.optString("why").ifBlank { null })
            }.getOrNull()?.let { return it }
        }
        return null
    }

    private suspend fun songChanged(t: Track?, key: String?) {
        songKey = key; songTitle = t?.let { "${it.title} · ${it.artist}" }
        val found = withContext(Dispatchers.IO) { key?.let { loadScene(it) } }
        map = withContext(Dispatchers.IO) { key?.takeIf { it.startsWith("SUBSONIC::") }?.let { runCatching { Analysis.cached(it) }.getOrNull() } }
        scene = found?.first; source = found?.second; edited = false
        basePreset = found?.first?.basePresetId?.let { resolve(it) } ?: randomBase()
        shown = List(found?.first?.layers?.size ?: 0) { true }
        lastChange = System.currentTimeMillis(); lastPos = 0f
        art = null
        imagePhraseSeen = -1
        dropsSeen = -1
        songHues = emptyList()
        touch()
        loadArt(t, key)
        if (t?.artUrl == null && imagesOn) nextImage()
        if (found == null && t != null && key != null && autoScenes) autoScene(t, key, reroll = false)
    }

    /** The phone's "auto scenes": songs with no scene get one made from their analysis, words and cover. */
    var autoScenes by mutableStateOf(prefs.getBoolean("auto_scenes", phonePref("auto_scenes")?.toBooleanStrictOrNull() ?: true)); private set
    fun changeAutoScenes(on: Boolean) {
        autoScenes = on; prefs.edit().putBoolean("auto_scenes", on).apply()
        val t = currentTrack(); val k = songKey
        if (on && scene == null && t != null && k != null) autoScene(t, k, reroll = false)
    }

    /** Another auto scene for the song playing (the phone's Reroll). */
    fun reroll() {
        val t = currentTrack() ?: return
        val k = songKey ?: return
        if (source?.locked == true) return
        autoScene(t, k, reroll = true)
    }

    private val deskAuto = File(deskDir, "autoscenes").apply { mkdirs() }

    private fun autoScene(t: Track, key: String, reroll: Boolean) {
        app.scope.launch(Dispatchers.Default) {
            runCatching {
                val f = File(deskAuto, fileName(key))
                val stored = f.takeIf { it.isFile }?.readText()?.let(AutoScene::parse)
                val auto = if (stored != null && stored.final && !reroll) stored.upgraded() else {
                    var waited = 0
                    while (presets.isEmpty() && waited++ < 150) delay(200) // the preset index is still being read
                    if (presets.isEmpty() || songKey != key) return@launch
                    val bmp = t.artUrl?.let { ArtCache.load(it) }?.let { img ->
                        val (px, w, h) = rgba(img.asSkiaBitmap(), 128)
                        android.graphics.Bitmap.fromRgba(px, w, h)
                    }
                    val (hues, sat) = SceneSeeder.artColours(bmp)
                    val m = map
                    val input = SeedInput(key, t.title, t.artist, t.album, t.genre, t.durationMs / 1000f, m, hues, sat)
                    val refs = presets.map { chromahub.rhythm.app.visualizer.PresetRef(it.id, it.name, builtIn = false) }
                    val descs = DescriptorIndex.load(phoneDir)
                    val seed = (stored?.seed ?: 0) + if (reroll) 1 else 0
                    val t0 = System.currentTimeMillis()
                    val autoVideos = phonePref("auto_videos")?.toBooleanStrictOrNull() ?: true
                    val videos = if (autoVideos) chromahub.rhythm.app.visualizer.VideoDescriptors.all(File(phoneDir, "videos")) else emptyList()
                    SceneSeeder.generate(input, seed, refs, descs, videos, SceneSeeder.Options(allowVideos = autoVideos))?.also { a ->
                        System.err.println("I/Rhythm: auto scene in ${System.currentTimeMillis() - t0} ms: ${t.title}: ${a.why}")
                        if (a.final || reroll) f.writeText(a.toJson())
                    }
                } ?: return@launch
                if (songKey != key) return@launch
                scene = auto.scene
                source = Source(if (stored != null && !reroll) "Auto scene (made here)" else "Auto scene (new)", false, auto.pool, auto.why)
                edited = false
                basePreset = auto.scene.basePresetId.let { resolve(it) } ?: randomBase()
                shown = List(auto.scene.layers.size) { true }
                lastChange = System.currentTimeMillis()
                touch()
            }.onFailure { System.err.println("W/Rhythm: auto scene: ${it.message}") }
        }
    }

    private fun rgba(src: org.jetbrains.skia.Bitmap, max: Int): Triple<ByteArray, Int, Int> {
        val scale = minOf(1f, max.toFloat() / maxOf(src.width, src.height))
        val w = (src.width * scale).toInt().coerceAtLeast(1)
        val h = (src.height * scale).toInt().coerceAtLeast(1)
        val info = org.jetbrains.skia.ImageInfo(w, h, org.jetbrains.skia.ColorType.RGBA_8888, org.jetbrains.skia.ColorAlphaType.UNPREMUL)
        val dst = org.jetbrains.skia.Bitmap().apply { allocPixels(info) }
        org.jetbrains.skia.Canvas(dst).use { c ->
            org.jetbrains.skia.Image.makeFromBitmap(src).use { img ->
                c.drawImageRect(img, org.jetbrains.skia.Rect.makeWH(w.toFloat(), h.toFloat()))
            }
        }
        val px = dst.readPixels(info, w * 4, 0, 0) ?: error("could not read the cover's pixels")
        return Triple(px, w, h)
    }

    /** The song's cover for presets that show it (Album Mosaic): raw RGBA file named in live.txt as `art w h path`. */
    @Volatile private var art: Triple<File, Int, Int>? = null

    private fun loadArt(t: Track?, key: String?) {
        val url = t?.artUrl ?: return
        app.scope.launch(Dispatchers.IO) {
            val img = ArtCache.load(url) ?: return@launch
            val out = runCatching { writeArt(img.asSkiaBitmap(), url) }
                .onFailure { System.err.println("W/Rhythm: cover art for the visualizer: ${it.message}") }.getOrNull() ?: return@launch
            if (songKey == key) { art = out; touch() }
            // the song's main colours pick the picture for this song
            if (songKey == key && imagesOn) {
                runCatching {
                    val (px, w, h) = rgba(img.asSkiaBitmap(), 128)
                    songHues = SceneSeeder.artColours(android.graphics.Bitmap.fromRgba(px, w, h)).first
                }
                nextImage()
            }
        }
    }

    private fun writeArt(src: org.jetbrains.skia.Bitmap, url: String): Triple<File, Int, Int> {
        val (px, w, h) = rgba(src, ART_MAX)
        val name = "cover-" + Integer.toHexString(url.substringBefore('?').hashCode()) + "-${w}x$h.rgba"
        val f = File(deskDir, name)
        if (!f.isFile || f.length() != px.size.toLong()) {
            val tmp = File(deskDir, "$name.tmp")
            tmp.writeBytes(px)
            Files.move(tmp.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
        }
        // keep the last few covers (a window may still be reading the one before)
        deskDir.listFiles { x -> x.name.startsWith("cover-") && x.name.endsWith(".rgba") && x != f }
            ?.sortedByDescending { it.lastModified() }?.drop(3)?.forEach { it.delete() }
        f.setLastModified(System.currentTimeMillis())
        return Triple(f, w, h)
    }

    /** Rotation walks only presets that react to the music (the phone's descriptors; built-ins aren't judged). */
    var reactiveOnly by mutableStateOf(prefs.getBoolean("reactive_only", true)); private set
    fun changeReactiveOnly(on: Boolean) { reactiveOnly = on; prefs.edit().putBoolean("reactive_only", on).apply(); touch() }

    // ------------------------------------------------------------------ image layer

    /** Pictures layered on top of every scene, picked at random from this folder and any added ones (subfolders too). */
    val imagesDir = File(deskDir, "images").apply { mkdirs() }
    /** More picture folders the user added on the Layers page (prefs "image_folders", one path per line). */
    var imageFolders by mutableStateOf(
        (prefs.getString("image_folders", "") ?: "").lines().filter { it.isNotBlank() }.map { File(it) }
    ); private set
    fun addImageFolder(dir: File) {
        if (!dir.isDirectory || imageFolders.any { it.absoluteFile == dir.absoluteFile } || dir.absoluteFile == imagesDir.absoluteFile) return
        imageFolders = imageFolders + dir; saveImageFolders()
    }
    fun removeImageFolder(dir: File) { imageFolders = imageFolders - dir; saveImageFolders() }
    private fun saveImageFolders() {
        prefs.edit().putString("image_folders", imageFolders.joinToString("\n") { it.absolutePath }).apply()
        imageListAt = 0L; images()
    }
    var imagesOn by mutableStateOf(prefs.getBoolean("images_on", true)); private set
    fun changeImagesOn(on: Boolean) { imagesOn = on; prefs.edit().putBoolean("images_on", on).apply(); if (on) nextImage() else { image = null; touch() } }
    var imageCount by mutableStateOf(0); private set
    /** The picture showing now (its name) and how it is mixed. */
    var imageName by mutableStateOf<String?>(null); private set

    private class Shown(val file: File, val w: Int, val h: Int, val blend: Int, val opacity: Float, val fx: Int, val detail: Int)
    @Volatile private var image: Shown? = null
    private val rng = kotlin.random.Random(System.nanoTime())
    private var imageList: List<File> = emptyList()
    private var imageListAt = 0L
    private var imageSince = 0L
    private var imageHoldPhrases = 4
    private var imagePhraseSeen = -1
    private var imagePhrases = 0
    @Volatile private var imageLoading = false
    private var imageSrc: File? = null

    /** Size and main colour of a picture, read once and kept in image-index.tsv. */
    private class Pic(val w: Int, val h: Int, val hue: Float, val sat: Float) {
        val wide get() = w >= h * 1.3f
        val usable get() = maxOf(w, h) >= MIN_SIDE
    }
    private val picIndex = java.util.concurrent.ConcurrentHashMap<String, Pic>()
    private val picIndexFile = File(deskDir, "image-index.tsv")
    @Volatile private var indexing = false
    private fun picKey(f: File) = "${f.absolutePath}|${f.length()}"

    private fun loadPicIndex() {
        if (picIndex.isNotEmpty() || !picIndexFile.isFile) return
        picIndexFile.forEachLine { l ->
            val c = l.split('\t')
            if (c.size == 5) runCatching { picIndex[c[0]] = Pic(c[1].toInt(), c[2].toInt(), c[3].toFloat(), c[4].toFloat()) }
        }
    }

    /** Reads size and colour of pictures not yet in the index, in the background, a few hundred ms each. */
    private fun indexPictures(list: List<File>) {
        if (indexing) return
        val todo = list.filter { !picIndex.containsKey(picKey(it)) }
        if (todo.isEmpty()) return
        indexing = true
        app.scope.launch(Dispatchers.IO) {
            try {
                var n = 0
                for (f in todo) {
                    val pic = runCatching {
                        val img = org.jetbrains.skia.Image.makeFromEncoded(f.readBytes())
                        val bmp = org.jetbrains.skia.Bitmap.makeFromImage(img)
                        val (px, w, h) = rgba(bmp, 48)
                        img.close(); bmp.close()
                        val hist = FloatArray(36); var satSum = 0f; var cnt = 0
                        val hsb = FloatArray(3)
                        for (i in 0 until w * h) {
                            java.awt.Color.RGBtoHSB(px[i * 4].toInt() and 255, px[i * 4 + 1].toInt() and 255, px[i * 4 + 2].toInt() and 255, hsb)
                            if (hsb[2] < 0.12f || hsb[2] > 0.95f) continue
                            cnt++; satSum += hsb[1]
                            if (hsb[1] > 0.2f) hist[(hsb[0] * 36).toInt().coerceIn(0, 35)] += hsb[1] * hsb[2]
                        }
                        val top = hist.indices.maxBy { hist[it] }
                        Pic(img.width, img.height, if (hist[top] > 0f) top * 10f + 5f else -1f, if (cnt > 0) satSum / cnt else 0f)
                    }.getOrNull() ?: Pic(0, 0, -1f, 0f)
                    picIndex[picKey(f)] = pic
                    if (++n % 50 == 0 || n == todo.size) savePicIndex()
                    Thread.sleep(15)
                }
            } finally { indexing = false }
        }
    }

    private fun savePicIndex() = runCatching {
        val tmp = File(deskDir, "image-index.tsv.tmp")
        tmp.writeText(picIndex.entries.joinToString("") { (k, p) -> "$k\t${p.w}\t${p.h}\t${p.hue}\t${p.sat}\n" })
        Files.move(tmp.toPath(), picIndexFile.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
    }

    /** Main colours of the song's cover (hue in degrees, weight), for picking pictures that match. */
    @Volatile private var songHues: List<Pair<Float, Float>> = emptyList()
    private var dropsSeen = -1

    private fun images(): List<File> {
        val now = System.currentTimeMillis()
        if (now - imageListAt > 30_000) {
            imageListAt = now
            val exts = setOf("png", "jpg", "jpeg", "webp", "bmp", "gif")
            // the same picture in two folders (same name and size) counts once
            imageList = (listOf(imagesDir) + imageFolders).filter { it.isDirectory }
                .flatMap { d -> d.walkTopDown().filter { it.isFile && it.extension.lowercase() in exts && !it.name.endsWith(".part") } }
                .distinctBy { it.name.lowercase() to it.length() }
            loadPicIndex(); indexPictures(imageList)
            imageCount = imageList.size
        }
        return imageList
    }

    /** Another picture now, with a random blend, opacity and gentle mapping. */
    fun nextImage() = nextImage(wideOnly = false)

    /**
     * Another picture: too small ones (under MIN_SIDE) are skipped; with [wideOnly] (a drop) only 16:9-ish ones.
     * When the song's cover has clear colours, the pick is random among the 30 pictures closest to them.
     */
    private fun nextImage(wideOnly: Boolean) {
        val all = images()
        if (!imagesOn || all.isEmpty() || imageLoading) { if (all.isEmpty()) { image = null; imageName = null }; return }
        val known = all.map { it to picIndex[picKey(it)] }
        var pool = known.filter { (f, p) -> f != imageSrc && (p == null || p.usable) && (!wideOnly || p?.wide == true) }
        if (pool.isEmpty()) pool = known.filter { (f, p) -> f != imageSrc && (p == null || p.usable) }
        if (pool.isEmpty()) pool = known
        val hues = songHues
        val pick = if (hues.isNotEmpty() && pool.count { it.second?.hue?.let { h -> h >= 0f } == true } >= 30) {
            fun near(a: Float, b: Float): Float { val d = kotlin.math.abs(a - b) % 360f; return 1f - minOf(d, 360f - d) / 180f }
            pool.filter { it.second?.hue?.let { h -> h >= 0f } == true }
                .sortedByDescending { (_, p) -> hues.sumOf { (h, wt) -> (wt * near(h, p!!.hue).let { it * it } * (0.5f + p.sat)).toDouble() } }
                .take(30).random(rng).first
        } else pool.random(rng).first
        imageLoading = true
        app.scope.launch(Dispatchers.IO) {
            try {
                val bytes = pick.readBytes()
                val img = org.jetbrains.skia.Image.makeFromEncoded(bytes)
                val bmp = org.jetbrains.skia.Bitmap.makeFromImage(img)
                var (px, w, h) = rgba(bmp, IMAGE_MAX)
                if (w < h * 1.3f) {
                    // a tall card: centred on a black 16:9 canvas (black is see-through in these blends), not stretched
                    val (cp, cw, ch) = rgba(bmp, (CARD_H * maxOf(1f, w.toFloat() / h)).toInt())
                    val sw = minOf(cw, CARD_W); val sh = minOf(ch, CARD_H)
                    val out = ByteArray(CARD_W * CARD_H * 4)
                    val ox = (CARD_W - sw) / 2; val oy = (CARD_H - sh) / 2
                    for (y in 0 until sh) System.arraycopy(cp, (y * cw) * 4, out, ((oy + y) * CARD_W + ox) * 4, sw * 4)
                    for (i in 3 until out.size step 4) out[i] = 255.toByte()
                    px = out; w = CARD_W; h = CARD_H
                }
                val name = "image-" + Integer.toHexString(pick.absolutePath.hashCode()) + "-${w}x$h.rgba"
                val f = File(deskDir, name)
                if (!f.isFile || f.length() != px.size.toLong()) {
                    val tmp = File(deskDir, "$name.tmp")
                    tmp.writeBytes(px)
                    Files.move(tmp.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
                }
                deskDir.listFiles { x -> x.name.startsWith("image-") && x.name.endsWith(".rgba") && x != f }
                    ?.sortedByDescending { it.lastModified() }?.drop(3)?.forEach { it.delete() }
                f.setLastModified(System.currentTimeMillis())
                // screen, add or luma key; see-through, so the scene stays the star
                val blend = listOf(2, 2, 1, 6).random(rng)
                val opacity = 0.40f + rng.nextFloat() * 0.25f
                val fx = listOf(0, 0, 0, 7, 14, 4, 2).random(rng)
                image = Shown(f, w, h, blend, opacity, fx, 1 + rng.nextInt(2))
                imageName = pick.nameWithoutExtension
                imageSrc = pick
                imageSince = System.currentTimeMillis()
                imageHoldPhrases = 2 + rng.nextInt(5)
                imagePhrases = 0
                touch()
            } catch (e: Exception) {
                System.err.println("W/Rhythm: image layer: ${pick.name}: ${e.message}")
                imageList = imageList - pick
            } finally {
                imageLoading = false
            }
        }
    }

    /**
     * One picture per song (chosen when the song starts, matched to its cover colours), and a fresh wide one when each
     * drop hits. Without a song map, or while idle, the picture changes every 60 s.
     */
    private fun stepImage(pos: Float) {
        if (!imagesOn) return
        if (image == null) { if (images().isNotEmpty()) nextImage(); return }
        val m = map
        if (m != null && app.player.state.value.playing) {
            val drops = m.sections.count { it.kind == "drop" && it.start <= pos }
            if (dropsSeen >= 0 && drops > dropsSeen) nextImage(wideOnly = true)
            dropsSeen = drops
        } else if (System.currentTimeMillis() - imageSince > 60_000L) {
            nextImage()
        }
    }

    /**
     * The mix's echo and reverb on the blend playing now (the phone's BlendFxState), read from the DJ plan's send
     * automation at the play position. Rounded so live.txt is not rewritten for every small change.
     */
    private fun blendFxLine(): String? {
        val s = app.player.state.value
        if (s.current?.source !is Track.Source.Mix || !s.playing) return null
        val plan = app.currentMix?.plan ?: return null
        val t = s.positionMs * plan.sampleRate / 1000
        var echo = 0.0; var reverb = 0.0; var echoSamples = 0
        for (d in plan.decks) {
            val e = d.lanes[chromahub.rhythm.app.djmix.DeckParam.ECHO_SEND]?.let { sendAt(it.points, t) } ?: 0.0
            val r = d.lanes[chromahub.rhythm.app.djmix.DeckParam.REVERB_SEND]?.let { sendAt(it.points, t) } ?: 0.0
            if (e > echo) { echo = e; echoSamples = d.echoSamples }
            if (r > reverb) reverb = r
        }
        if (echo < 0.02 && reverb < 0.02) return null
        val q = { x: Double -> (Math.round(x.coerceIn(0.0, 1.0) * 20) / 20.0) }
        val echoMs = if (echoSamples > 0) echoSamples * 1000.0 / plan.sampleRate else 375.0
        return "blendfx\t${q(echo)}\t${echoMs.toInt()}\t${q(reverb)}\n"
    }

    private fun imageLine(): String = image?.let { s ->
        "image\t${s.w}\t${s.h}\t${s.blend}\t${s.opacity}\t${s.fx}\t${s.detail}\t1\t${s.file.absolutePath}\n"
    } ?: ""

    /** Datamosh on really hard bass hits, 0 = off .. 1 = full; every window, the stream one too. */
    var mosh by mutableStateOf(prefs.getFloat("mosh", 1f)); private set
    fun changeMosh(v: Float) { mosh = v.coerceIn(0f, 1f); prefs.edit().putFloat("mosh", mosh).apply(); touch() }

    /** Presets rotation may use when reactiveOnly is on (all of them while descriptors are missing). */
    var reactive by mutableStateOf<List<PresetRef>>(emptyList()); private set

    private fun randomBase(): PresetRef? {
        val pool = source?.pool?.mapNotNull { resolve(it) }.orEmpty().filter { it != basePreset }
        if (pool.isNotEmpty()) return pool.random()
        val from = if (reactiveOnly && reactive.isNotEmpty()) reactive else presets
        return from.takeIf { it.isNotEmpty() }?.random()
    }

    /** Next base preset now (the layers stay). */
    fun nextBase() { randomBase()?.let { basePreset = it; lastChange = System.currentTimeMillis(); touch() } }

    // ------------------------------------------------------------------ editing (the Layers page)

    private fun edit(f: (Scene) -> Scene) {
        val cur = scene ?: Scene(basePreset?.id ?: "", basePreset?.name.orEmpty(), emptyList())
        val next = f(cur)
        scene = next; edited = true
        if (shown.size != next.layers.size) shown = List(next.layers.size) { true }
        touch()
    }

    fun setBase(p: PresetRef) { basePreset = p; edit { it.copy(basePresetId = p.id, baseName = p.name) } }
    fun setBaseMap(m: LayerMapping) = edit { it.copy(baseMap = m) }
    fun updateLayer(i: Int, l: LayerSpec) = edit { s -> s.copy(layers = s.layers.mapIndexed { k, x -> if (k == i) l else x }) }
    fun removeLayer(i: Int) = edit { s -> s.copy(layers = s.layers.filterIndexed { k, _ -> k != i }) }
    fun moveLayer(i: Int, d: Int) = edit { s ->
        val j = (i + d).coerceIn(0, s.layers.lastIndex)
        val l = s.layers.toMutableList(); val x = l.removeAt(i); l.add(j, x); s.copy(layers = l)
    }
    fun addPresetLayer(p: PresetRef) = edit { s ->
        if (s.layers.size >= MAX_EXTRA) s else s.copy(layers = s.layers + LayerSpec(p.id, p.name))
    }
    fun addClassicLayer(style: Int) = edit { s ->
        if (s.layers.size >= MAX_EXTRA) s else s.copy(layers = s.layers + LayerSpec("classic", CLASSIC_STYLES[style], kind = LayerSpec.KIND_CLASSIC, style = style, blend = LayerSpec.BLEND_SCREEN, opacity = 0.7f))
    }

    /** Keep this scene for the song (on this PC; the phone's copy is not changed). */
    fun save() {
        val k = songKey ?: return
        val s = scene ?: return
        File(deskScenes, fileName(k)).writeText(s.copy(basePresetId = basePreset?.id ?: s.basePresetId, baseName = basePreset?.name ?: s.baseName).toJson())
        source = Source("Saved on this PC", true, emptyList(), null); edited = false; touch()
    }

    /** Forget the PC's saved scene for this song (falls back to the phone's scene, if any). */
    fun deleteSaved() {
        val k = songKey ?: return
        File(deskScenes, fileName(k)).delete()
        app.scope.launch { songChanged(currentTrack(), k) }
    }

    fun hasSavedHere(): Boolean = songKey?.let { File(deskScenes, fileName(it)).isFile } ?: false

    // ------------------------------------------------------------------ director

    private var lastChange = 0L
    private var lastPos = 0f
    private var lastWrite = 0L
    private var lastText = ""

    private fun currentTrack(): Track? {
        val s = app.player.state.value
        return if (s.current?.source is Track.Source.Mix) app.mixSong else s.current
    }

    /** Position in the song heard, seconds (inside a mix: since the song came in). */
    private fun songPos(): Float {
        val s = app.player.state.value
        return if (s.current?.source is Track.Source.Mix) ((s.positionMs - app.mixSongStartMs).coerceAtLeast(0) / 1000f) else s.positionMs / 1000f
    }

    private suspend fun loop() {
        var key: String? = null
        var first = true
        while (true) {
            runCatching {
                val t = currentTrack()
                val k = keyOf(t)
                if (first || k != key) { key = k; first = false; songChanged(t, k) }
                direct()
                write()
            }.onFailure { System.err.println("W/Rhythm: visualizer scenes: ${it.message}") }
            delay(200)
        }
    }

    private fun direct() {
        val sc = scene
        val m = map
        val pos = songPos()
        stepImage(pos)
        val dur = (currentTrack()?.durationMs ?: 0L) / 1000f
        if (sc != null) {
            val phraseIdx = if (m != null && m.phrases.isNotEmpty()) m.phrases.count { it <= pos } - 1 else (pos / 8f).toInt()
            val kind = m?.sections?.firstOrNull { pos >= it.start && pos < it.end }?.kind ?: "section"
            val vis = sc.layers.map { l ->
                when (l.entry) {
                    LayerSpec.ENTRY_AFTER_PHRASES -> phraseIdx >= l.entryPhrases
                    LayerSpec.ENTRY_DROPS -> kind == "drop"
                    LayerSpec.ENTRY_BUILDS -> kind == "build"
                    LayerSpec.ENTRY_BREAKS -> kind == "break"
                    LayerSpec.ENTRY_BOOKEND -> bookendVisible(m, pos, dur)
                    else -> true
                }
            }
            if (vis != shown) { shown = vis; touch() }
        }
        // preset changes (a saved scene keeps its base preset)
        val locked = source?.locked == true
        if (!locked && app.player.state.value.playing) {
            val now = System.currentTimeMillis()
            val since = now - lastChange
            if (pos < lastPos - 1f) lastPos = pos
            val change = when {
                since > 120_000 -> true
                changeMode == "TIMER" || m == null -> since >= cycleSecs * 1000L
                else -> {
                    val bounds = if (changeMode == "SECTION") m.sections.drop(1).map { it.start }
                        else m.phrases.filterIndexed { i, _ -> i % phrasesPerChange.coerceAtLeast(1) == 0 }
                    since > 4000 && bounds.any { it > lastPos && it <= pos }
                }
            }
            if (change) nextBase()
            lastPos = pos
        }
    }

    /** unix ms of a beat of the song playing (0 = none): kept steady so live.txt is not rewritten for jitter */
    private var beatAnchor = 0L

    private fun beatAnchorNow(): Long {
        val m = map ?: return 0L
        val b = m.beats
        if (b.isEmpty() || m.bpm <= 0f) return 0L
        val pos = songPos()
        var i = b.indexOfLast { it <= pos }
        if (i < 0) i = 0
        val candidate = System.currentTimeMillis() - ((pos - b[i]) * 1000f).toLong()
        val period = 60000.0 / m.bpm
        if (beatAnchor > 0) {
            val off = Math.floorMod(candidate - beatAnchor, period.toLong().coerceAtLeast(1))
            if (off < 25 || off > period - 25) return beatAnchor
        }
        return candidate
    }

    private fun write() {
        val sb = StringBuilder()
        sb.append("chroma\t").append(chroma).append('\n')
        if (!flashSafety) sb.append("safety\t0\n")
        if (!reactiveOnly) sb.append("reactive\t0\n")
        sb.append("mosh\t").append(mosh).append('\n')
        if (imagesOn) sb.append(imageLine())
        blendFxLine()?.let { sb.append(it) }
        // Rhythm idle (e.g. the phone's music through scrcpy): the windows change presets on their own
        val playing = app.player.state.value.let { it.playing || it.loading }
        val sc = if (playing) scene else null
        if (!playing) {
            sb.append("secs\t").append(cycleSecs).append("\nlocked\t0\n")
            return flush(sb.toString())
        }
        sb.append(sceneText(sc, basePreset?.file, map?.bpm ?: 0f, shown, ::videoFile) { resolve(it)?.file })
        art?.let { (f, w, h) -> sb.append("art\t").append(w).append('\t').append(h).append('\t').append(f.absolutePath).append('\n') }
        beatAnchor = if (app.player.state.value.playing) beatAnchorNow() else 0L
        if (beatAnchor > 0) sb.append("beat\t").append(beatAnchor).append('\n')
        flush(sb.toString())
    }

    private fun flush(body: String) {
        val now = System.currentTimeMillis()
        if (!dirty && body == lastText && now - lastWrite < 5000) return
        dirty = false; lastText = body; lastWrite = now
        val tmp = File(deskDir, "live.txt.tmp")
        tmp.writeText("rhythm-viz-live\t1\nupdated\t$now\n$body")
        Files.move(tmp.toPath(), liveFile.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
    }

    // ------------------------------------------------------------------ the phone's settings

    private fun phonePref(k: String): String? = phoneXml[k]

    private fun phoneChroma(): Float =
        if (phonePref("visualizer_chromatic") == "true") phonePref("visualizer_chromatic_intensity")?.toFloatOrNull() ?: 1f else 0f

    companion object {
        const val MAX_EXTRA = 11

        /** Same rule as rhythm-viz live::reactive_ok: reacts to the music, not near-black, neither still nor smeared. */
        fun reactiveOk(d: chromahub.rhythm.app.visualizer.PresetDesc): Boolean =
            d.valid && d.react >= 0.4f && d.bright >= 0.2f && d.motion in 0.04f..0.8f

        /**
         * A send lane's value at output frame [t], straight between points. Read here instead of `Lane.at`, which keeps
         * a position for the audio thread.
         */
        fun sendAt(points: List<chromahub.rhythm.app.djmix.Lane.Point>, t: Long): Double {
            if (points.isEmpty()) return 0.0
            val p = points.sortedBy { it.at }
            if (t <= p.first().at) return p.first().value
            if (t >= p.last().at) return p.last().value
            val k = p.indexOfFirst { it.at > t }
            val a = p[k - 1]; val b = p[k]
            if (b.curve == chromahub.rhythm.app.djmix.Lane.Curve.HOLD) return a.value
            return a.value + (b.value - a.value) * (t - a.at).toDouble() / (b.at - a.at)
        }

        /** Pictures smaller than this (longest side) are left out; card canvas for tall pictures. */
        const val MIN_SIDE = 640
        const val CARD_W = 1280
        const val CARD_H = 720

        /** Longest side of a picture for the image layer. */
        const val IMAGE_MAX = 1280

        /** Longest side of the cover handed to the visualizer windows. */
        const val ART_MAX = 512

        /** live.txt lines for a scene Rhythm drives (everything after `chroma`). Video layers are left out (not on Windows yet). */
        fun sceneText(sc: Scene?, base: File?, bpm: Float, shown: List<Boolean>, video: (String) -> File? = { null }, resolve: (String) -> File?): String {
            val sb = StringBuilder()
            sb.append("secs\t0\n")
            sb.append("bpm\t").append(bpm).append('\n')
            sb.append("locked\t1\n") // Rhythm decides the preset changes
            base?.let { sb.append("base\t").append(it.absolutePath).append('\n') }
            val bm = sc?.baseMap ?: LayerMapping()
            sb.append("basemap\t${bm.fx}\t${bm.detail}\t${if (bm.sync) 1 else 0}\t${bm.speed}\t${bm.twist}\t${bm.depth}\n")
            sc?.layers?.forEachIndexed { i, l ->
                val path = when (l.kind) {
                    LayerSpec.KIND_PRESET -> resolve(l.presetId)?.absolutePath ?: return@forEachIndexed
                    LayerSpec.KIND_VIDEO -> video(l.presetId)?.absolutePath ?: return@forEachIndexed
                    else -> ""
                }
                val vis = shown.getOrElse(i) { true }
                sb.append("layer\t${l.kind}\t${l.style}\t${l.blend}\t${l.opacity}\t${l.band}\t${l.bandAmount}\t${if (vis) 1 else 0}\t")
                sb.append("${l.fx}\t${l.fxFolds}\t${if (l.fxSync) 1 else 0}\t${l.fxSpeed}\t${l.fxTwist}\t${l.fxDepth}\t$path\n")
            }
            return sb.toString()
        }

        /** Every preset id (`asset:` built-ins, `file:` under a presets folder) to its file, plus a by-file-name fallback. */
        fun indexPresets(builtin: File?, roots: List<File>): List<PresetRef> {
            val out = ArrayList<PresetRef>()
            builtin?.listFiles { f -> f.isFile && f.extension.equals("milk", true) }?.sortedBy { it.name.lowercase() }?.forEach {
                out += PresetRef("asset:${it.name}", it.nameWithoutExtension, it)
            }
            for (root in roots) {
                if (!root.isDirectory) continue
                root.walkTopDown().filter { it.isFile && it.extension.equals("milk", true) }.forEach {
                    out += PresetRef("file:" + it.relativeTo(root).path.replace('\\', '/'), it.nameWithoutExtension, it)
                }
            }
            return out
        }
        /** Must match rhythm-viz render::classic::STYLE_NAMES (the phone's VisualizerSettings.CLASSIC_STYLES). */
        val CLASSIC_STYLES = listOf(
            "Bars", "LED bars", "Scope", "Dual scope", "Radial", "Waterfall", "Meters", "Starfield", "Plasma", "Aurora",
            "Gullet", "Carcass", "Catacomb", "Reliquary", "Bound heart", "Chain hall", "Flesh engine", "Watcher", "Bleed", "Razor line",
        )

        /** The phone's "Intro & finale" rule (VisualizerScreen.bookendVisible). */
        fun bookendVisible(map: SongMap?, pos: Float, durationS: Float): Boolean {
            if (map == null || map.sections.isEmpty()) {
                val d = if (durationS > 1f) durationS else return true
                return pos < d * 0.3f || pos > d * 0.8f
            }
            val drops = map.sections.filter { it.kind == "drop" }
            val introEnd = drops.firstOrNull()?.end ?: (map.duration * 0.3f)
            if (pos < introEnd) return true
            val lastDrop = drops.lastOrNull()
            if (lastDrop != null && lastDrop.start > introEnd) {
                val build = map.sections.lastOrNull { it.kind == "build" && it.end <= lastDrop.start + 1f && it.end >= lastDrop.start - 2f }
                if (pos >= (build?.start ?: lastDrop.start)) return true
            }
            val tail = if (map.phrases.size > 3) map.phrases[map.phrases.size - 3] else map.duration * 0.85f
            return pos >= tail
        }
    }
}
