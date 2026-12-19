// SPDX-License-Identifier: GPL-3.0-or-later
package chromahub.rhythm.desktop.ui

import androidx.compose.ui.text.style.TextDecoration
import chromahub.rhythm.app.autodj.Pick
import chromahub.rhythm.app.shared.data.model.BlendFx
import chromahub.rhythm.desktop.autodj.AutoDjModel
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import chromahub.rhythm.app.autodj.EnergyArc
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.PlaylistAdd
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import chromahub.rhythm.app.features.streaming.data.provider.ProviderAlbum
import chromahub.rhythm.app.features.streaming.data.provider.ProviderPlaylist
import chromahub.rhythm.desktop.AppModel
import chromahub.rhythm.desktop.Section
import chromahub.rhythm.desktop.data.Track

fun fmtTime(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

@Composable
fun LoginScreen(m: AppModel) {
    // address and username copied from the phone app (its password stays on the phone)
    val prefill = remember {
        runCatching { org.json.JSONObject(java.io.File(chromahub.rhythm.desktop.platform.AppDirs.config, "prefs/login_prefill.json").readText()) }.getOrNull()
    }
    var url by remember { mutableStateOf(m.library.serverUrl().ifEmpty { prefill?.optString("server_url").orEmpty() }) }
    var user by remember { mutableStateOf(m.library.username().ifEmpty { prefill?.optString("username").orEmpty() }) }
    var pass by remember { mutableStateOf("") }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Card(Modifier.width(440.dp)) {
            Column(Modifier.padding(28.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text("Rhythm", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
                Text("Sign in to your Navidrome server", color = MaterialTheme.colorScheme.onSurfaceVariant)
                OutlinedTextField(url, { url = it }, label = { Text("Server address") }, placeholder = { Text("http://your-server:4533") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(user, { user = it }, label = { Text("Username") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(pass, { pass = it }, label = { Text("Password") }, singleLine = true, visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { m.login(url, user, pass) }), modifier = Modifier.fillMaxWidth())
                Text("The password is stored encrypted for your Windows account (DPAPI).", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                m.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                Button(onClick = { m.login(url, user, pass) }, enabled = !m.busy, modifier = Modifier.fillMaxWidth()) {
                    if (m.busy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp) else Text("Sign in")
                }
                TextButton(onClick = { m.useLocalOnly() }, modifier = Modifier.fillMaxWidth()) { Text("Skip: play files from folders (X:\\ music share)") }
            }
        }
    }
}

private val sectionIcons: Map<Section, ImageVector> = mapOf(
    Section.Folders to Icons.Rounded.Folder,
    Section.Playlists to Icons.AutoMirrored.Rounded.QueueMusic,
    Section.Mixes to Icons.Rounded.Album,
    Section.AutoDj to Icons.Rounded.AutoAwesome,
    Section.Layers to Icons.Rounded.Layers,
    Section.Albums to Icons.Rounded.LibraryMusic,
    Section.Search to Icons.Rounded.Search,
    Section.Mix to Icons.Rounded.Shuffle,
    Section.Starred to Icons.Rounded.Favorite,
    Section.Queue to Icons.Rounded.List,
    Section.Lyrics to Icons.Rounded.Lyrics,
    Section.Settings to Icons.Rounded.Settings,
)

@Composable
fun MainScreen(m: AppModel, onVisualizer: (() -> Unit)?) {
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.weight(1f)) {
            NavigationRail(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
                // more sections than a short window holds: the list scrolls, the Visualizer button stays put
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally) {
                    Spacer(Modifier.height(8.dp))
                    Section.entries.filter { it != Section.Layers || m.viz != null }.forEach { s ->
                        // a page opened from elsewhere (a link, --section) scrolls its item into view
                        val reveal = remember { BringIntoViewRequester() }
                        val selected = m.section == s
                        if (selected) LaunchedEffect(Unit) { reveal.bringIntoView() }
                        NavigationRailItem(selected = selected, onClick = { m.open(s) },
                            icon = { Icon(sectionIcons.getValue(s), null) }, label = { Text(s.label) },
                            modifier = Modifier.bringIntoViewRequester(reveal))
                    }
                    Spacer(Modifier.height(8.dp))
                }
                if (onVisualizer != null) NavigationRailItem(selected = false, onClick = onVisualizer, icon = { Icon(Icons.Rounded.GraphicEq, null) }, label = { Text("Visualizer") })
            }
            Box(Modifier.weight(1f).fillMaxHeight()) {
                Content(m)
                if (m.busy) LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.TopCenter))
            }
        }
        PlayerBar(m)
    }
}

@Composable
private fun Content(m: AppModel) {
    val detail = m.detailTitle
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp)) {
        m.error?.let {
            Surface(color = MaterialTheme.colorScheme.errorContainer, shape = RoundedCornerShape(12.dp), modifier = Modifier.fillMaxWidth().padding(top = 12.dp)) {
                Text(it, Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onErrorContainer)
            }
        }
        if (detail != null) {
            Header(detail, onBack = { m.closeDetail() }) {
                FilledTonalButton(onClick = { m.playAll(m.detailTracks) }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play") }
                Spacer(Modifier.width(8.dp))
                OutlinedButton(onClick = { m.playAll(m.detailTracks, shuffle = true) }) { Icon(Icons.Rounded.Shuffle, null); Text("Shuffle") }
            }
            TrackList(m, m.detailTracks)
            return@Column
        }
        val needsServer = m.section in setOf(Section.Playlists, Section.AutoDj, Section.Albums, Section.Search, Section.Mix, Section.Starred)
        if (needsServer && !m.connected) {
            Header(m.section.label)
            Text("This needs your Navidrome server.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            Button(onClick = { m.showSignIn() }, modifier = Modifier.padding(top = 12.dp)) { Text("Sign in to Navidrome") }
            return@Column
        }
        when (m.section) {
            Section.Folders -> FolderScreen(m)
            Section.Mixes -> MixesScreen(m)
            Section.AutoDj -> AutoDjScreen(m)
            Section.Layers -> m.viz?.LayersPage()
            Section.Lyrics -> LyricsScreen(m)
            Section.Playlists -> { Header("Playlists") { IconButton(onClick = { m.refreshHome() }) { Icon(Icons.Rounded.Refresh, "Refresh") } }; PlaylistGrid(m.playlists) { m.openPlaylist(it) } }
            Section.Albums -> { Header("Albums"); AlbumGrid(m.albums) { m.openAlbum(it) } }
            Section.Search -> {
                Header("Search")
                var q by remember { mutableStateOf(m.searchQuery) }
                OutlinedTextField(q, { q = it }, placeholder = { Text("Songs, artists, albums") }, singleLine = true, leadingIcon = { Icon(Icons.Rounded.Search, null) },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { m.search(q) }),
                    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp))
                TrackList(m, m.searchResults)
            }
            Section.Mix -> {
                Header("Random mix") {
                    FilledTonalButton(onClick = { m.playAll(m.mixTracks) }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play") }
                    Spacer(Modifier.width(8.dp)); IconButton(onClick = { m.newMix() }) { Icon(Icons.Rounded.Refresh, "New mix") }
                }
                TrackList(m, m.mixTracks)
            }
            Section.Starred -> { Header("Favorites") { FilledTonalButton(onClick = { m.playAll(m.starredTracks) }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play") } }; TrackList(m, m.starredTracks) }
            Section.Queue -> {
                val s by m.player.state.collectAsState()
                Header("Queue · ${s.queue.size} songs")
                TrackList(m, s.queue, currentIndex = s.index, inQueue = true)
            }
            Section.Settings -> SettingsScreen(m)
        }
    }
}

@Composable
private fun Header(title: String, onBack: (() -> Unit)? = null, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        onBack?.let { IconButton(onClick = it) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, "Back") } }
        Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        actions()
    }
}

@Composable
private fun PlaylistGrid(items: List<ProviderPlaylist>, onOpen: (ProviderPlaylist) -> Unit) {
    LazyVerticalGrid(GridCells.Adaptive(180.dp), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        items(items) { p -> Tile(p.artworkUrl, p.name, "${p.songCount} songs") { onOpen(p) } }
    }
}

@Composable
private fun AlbumGrid(items: List<ProviderAlbum>, onOpen: (ProviderAlbum) -> Unit) {
    LazyVerticalGrid(GridCells.Adaptive(180.dp), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        items(items) { a -> Tile(a.artworkUrl, a.title, listOfNotNull(a.artist, a.year?.toString()).joinToString(" · ")) { onOpen(a) } }
    }
}

@Composable
private fun Tile(art: String?, title: String, sub: String, onClick: () -> Unit) {
    Column(Modifier.clickable(onClick = onClick).padding(4.dp)) {
        Artwork(art, RoundedCornerShape(16.dp), Modifier.fillMaxWidth().aspectRatio(1f))
        Text(title, Modifier.padding(top = 8.dp), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun TrackList(m: AppModel, tracks: List<Track>, currentIndex: Int = -1, inQueue: Boolean = false) {
    val s by m.player.state.collectAsState()
    LazyColumn(Modifier.fillMaxSize()) {
        itemsIndexed(tracks, key = { i, t -> "$i:${t.id}" }) { i, t ->
            val playing = if (inQueue) i == currentIndex else s.current?.id == t.id
            ListItem(
                modifier = Modifier.clickable { if (inQueue) m.player.play(i) else m.playAll(tracks, i) },
                colors = ListItemDefaults.colors(containerColor = if (playing) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface),
                leadingContent = { Artwork(t.artUrl, RoundedCornerShape(8.dp), Modifier.size(44.dp)) },
                headlineContent = { Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = if (playing) FontWeight.SemiBold else null) },
                supportingContent = { Text("${t.artist} · ${t.album}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingContent = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        listOfNotNull(t.codec?.uppercase(), t.sampleRate?.let { "${it / 1000} kHz" }).joinToString(" · ").takeIf { it.isNotEmpty() }?.let {
                            Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 12.dp))
                        }
                        Text(fmtTime(t.durationMs), style = MaterialTheme.typography.bodySmall)
                        if (!inQueue) IconButton(onClick = { m.enqueue(t) }) { Icon(Icons.AutoMirrored.Rounded.PlaylistAdd, "Add to queue") }
                    }
                },
            )
        }
    }
}

@Composable
private fun FolderScreen(m: AppModel) {
    val l = m.folder ?: return
    Header(l.dir.absolutePath, onBack = l.dir.parentFile?.let { p -> { m.openFolder(p) } }) {
        if (l.tracks.isNotEmpty()) {
            FilledTonalButton(onClick = { m.playAll(l.tracks) }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play folder") }
            Spacer(Modifier.width(8.dp))
            OutlinedButton(onClick = { m.playAll(l.tracks, shuffle = true) }) { Icon(Icons.Rounded.Shuffle, null); Text("Shuffle") }
        }
    }
    val s by m.player.state.collectAsState()
    LazyColumn(Modifier.fillMaxSize()) {
        items(l.folders.size) { i ->
            val f = l.folders[i]
            ListItem(modifier = Modifier.clickable { m.openFolder(f) }, leadingContent = { Icon(Icons.Rounded.Folder, null) }, headlineContent = { Text(f.name) })
        }
        itemsIndexed(l.tracks, key = { i, t -> "t$i:${t.id}" }) { i, t ->
            val playing = s.current?.id == t.id
            ListItem(
                modifier = Modifier.clickable { m.playAll(l.tracks, i) },
                colors = ListItemDefaults.colors(containerColor = if (playing) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface),
                leadingContent = { Artwork(t.artUrl, RoundedCornerShape(8.dp), Modifier.size(44.dp)) },
                headlineContent = { Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = { Text("${t.artist} · ${t.album}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingContent = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(listOfNotNull(t.codec, t.sampleRate?.let { "%.1f kHz".format(it / 1000.0) }).joinToString(" · "), style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 12.dp))
                        Text(fmtTime(t.durationMs), style = MaterialTheme.typography.bodySmall)
                        IconButton(onClick = { m.enqueue(t) }) { Icon(Icons.AutoMirrored.Rounded.PlaylistAdd, "Add to queue") }
                    }
                },
            )
        }
    }
}

@Composable
private fun MixesScreen(m: AppModel) {
    Header("Saved mixes") {
        FilledTonalButton(onClick = {
            val d = java.awt.FileDialog(null as java.awt.Frame?, "Import a saved mix (saved-*.json)", java.awt.FileDialog.LOAD)
            d.file = "*.json"; d.isVisible = true
            d.file?.let { m.importMix(java.io.File(d.directory, it)) }
        }) { Icon(Icons.Rounded.FileOpen, null); Text("Import mix") }
    }
    if (m.mixes.isEmpty()) Text("No mixes yet. Import a saved mix from the phone (files/automixes/saved-*.json); it is copied, the original stays as it is.",
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    LazyColumn(Modifier.fillMaxSize()) {
        items(m.mixes.size) { i ->
            val x = m.mixes[i]
            ListItem(
                modifier = Modifier.clickable { m.playMix(x) },
                leadingContent = { Icon(Icons.Rounded.Album, null, Modifier.size(40.dp)) },
                headlineContent = { Text(x.name) },
                supportingContent = { Text("${x.songIds.size} songs · %.0f min · %d Hz".format(x.minutes, x.plan.sampleRate)) },
                trailingContent = { FilledTonalButton(onClick = { m.playMix(x) }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play") } },
            )
        }
    }
}

@Composable
private fun LyricsScreen(m: AppModel) {
    val s by m.player.state.collectAsState()
    val t = if (s.current?.source is Track.Source.Mix) m.mixSong else s.current
    val r = m.lyrics
    Column(Modifier.fillMaxSize().padding(vertical = 14.dp)) {
        Text(t?.let { "${it.title} · ${it.artist}" } ?: "Nothing playing", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
        if (r != null) Text("Lyrics from ${r.source}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(12.dp))
        when {
            t == null -> {}
            r == null -> Text("No lyrics found for this song (Navidrome, the file's tag, or a .lrc file beside it).", color = MaterialTheme.colorScheme.onSurfaceVariant)
            r.synced != null -> {
                val lines = r.synced
                val cur = lines.indexOfLast { it.ms <= s.positionMs }.coerceAtLeast(0)
                val list = rememberLazyListState()
                LaunchedEffect(cur, lines) { list.animateScrollToItem((cur - 3).coerceAtLeast(0)) }
                LazyColumn(state = list, modifier = Modifier.fillMaxSize()) {
                    items(lines.size) { i ->
                        val on = i == cur
                        Text(lines[i].text.ifEmpty { "♪" },
                            modifier = Modifier.fillMaxWidth().clickable { m.player.seekTo(lines[i].ms) }.padding(vertical = 6.dp),
                            style = if (on) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleMedium,
                            fontWeight = if (on) FontWeight.Bold else FontWeight.Normal,
                            color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            else -> LazyColumn(Modifier.fillMaxSize()) {
                item { Text(r.plain.orEmpty(), style = MaterialTheme.typography.titleMedium, lineHeight = MaterialTheme.typography.titleMedium.lineHeight * 1.3f) }
            }
        }
    }
}

@Composable
private fun SettingSwitch(title: String, detail: String?, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title)
            if (detail != null) Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(on, onChange)
    }
}

@Composable
private fun SettingsScreen(m: AppModel) {
    val s by m.player.state.collectAsState()
    // the page is taller than the window once Look and Equalizer are in: it scrolls
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text("Settings", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Sound", style = MaterialTheme.typography.titleMedium)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Exclusive output (bit-perfect)")
                        Text("Plays each file at its own sample rate and bit depth, without Windows mixing or resampling. Other apps can't use the speakers meanwhile, and the visualizer's loopback hears nothing.",
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(s.exclusive, { m.player.setExclusive(it) })
                }
                Text("Now: ${s.output.ifEmpty { "not open yet" }}", style = MaterialTheme.typography.bodySmall)
            }
        }
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Playback", style = MaterialTheme.typography.titleMedium)
                SettingSwitch("Crossfade", "Blend songs into each other (equal-power), as the phone does.", s.crossfadeSec > 0f) {
                    m.player.setCrossfade(if (it) m.lastCrossfadeSec else 0f)
                }
                if (s.crossfadeSec > 0f) {
                    LabeledSlider("Length", s.crossfadeSec, 1f..12f, "%.0f s".format(s.crossfadeSec)) { v ->
                        val sec = Math.round(v).toFloat(); m.lastCrossfadeSec = sec; m.player.setCrossfade(sec)
                    }
                    SettingSwitch("Crossfade when skipping", null, s.crossfadeOnSkip) { m.player.setCrossfadeOnSkip(it) }
                }
                SettingSwitch("Skip silence", "Shortens quiet stretches (under about -30 dB) longer than 0.1 s. Not used in saved mixes.", s.skipSilence) { m.player.setSkipSilence(it) }
                SettingSwitch("Repeat all", null, s.repeatAll) { m.player.setRepeatAll(it) }
                SettingSwitch("Pitch follows speed", "Slower is also lower, like a record (the phone's \"sync speed and pitch\").", s.linkPitch) { m.player.setLinkPitch(it) }
            }
        }
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Look", style = MaterialTheme.typography.titleMedium)
                SettingSwitch("Chromatic aberration", "The phone's player effect: the window's colours split with the music (red with the bass and kicks, blue with the highs, green with the mids).", m.chromaticOn) { m.setChromatic(it) }
                if (m.chromaticOn) {
                    Text("Strength · ${(m.chromaticIntensity / 1.5f * 100).toInt()}%", style = MaterialTheme.typography.bodyMedium)
                    Slider(m.chromaticIntensity, { m.setChromatic(true, it) }, valueRange = 0f..1.5f, modifier = Modifier.widthIn(max = 420.dp))
                }
            }
        }
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Equalizer", style = MaterialTheme.typography.titleMedium)
                SettingSwitch("Equalizer", "The phone's 10-band equalizer and presets. Also used in saved mixes; runs before ViPER.", m.eqOn) { m.setEq(it) }
                if (m.eqOn) {
                    @OptIn(ExperimentalLayoutApi::class)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        chromahub.rhythm.desktop.audio.EqStage.PRESETS.forEach { (name, bands) ->
                            FilterChip(selected = m.eqPreset == name, onClick = { m.setEq(true, bands, name) }, label = { Text(name) })
                        }
                        if (m.eqPreset == "Custom") FilterChip(selected = true, onClick = {}, label = { Text("Custom") })
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        chromahub.rhythm.desktop.audio.EqStage.FREQS.forEachIndexed { i, hz ->
                            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                                val db = m.eqBands[i]
                                Text((if (db > 0) "+" else "") + "%.1f".format(db), style = MaterialTheme.typography.labelSmall)
                                // a vertical slider: the horizontal one turned a quarter
                                Box(Modifier.height(150.dp).width(40.dp), contentAlignment = Alignment.Center) {
                                    Slider(
                                        value = db, onValueChange = { m.setEqBand(i, it) }, valueRange = -12f..12f,
                                        modifier = Modifier.requiredWidth(150.dp).graphicsLayer { rotationZ = -90f },
                                    )
                                }
                                Text(if (hz >= 1000) "${hz / 1000}k" else "$hz", style = MaterialTheme.typography.labelSmall)
                            }
                        }
                    }
                }
            }
        }
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("ViPER", style = MaterialTheme.typography.titleMedium)
                SettingSwitch("ViPER effects", "The phone's ViPER engine with its settings. Not used in saved mixes (the phone doesn't either).", m.viperOn) { m.setViper(it, m.viperProfile) }
                if (m.viperOn) {
                    Text("Profile from the phone", style = MaterialTheme.typography.bodyMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        m.viperProfiles.forEach { p ->
                            FilterChip(selected = p == m.viperProfile, onClick = { m.setViper(true, p) },
                                label = { Text(p.replaceFirstChar { it.uppercase() }) })
                        }
                    }
                    Text(m.viperSummary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
        Card {
            Column(Modifier.padding(18.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Navidrome", style = MaterialTheme.typography.titleMedium)
                if (m.connected) {
                    Text("${m.library.username()} at ${m.library.serverUrl()}")
                    OutlinedButton(onClick = { m.logout() }) { Text("Sign out") }
                } else Button(onClick = { m.showSignIn() }) { Text("Sign in") }
            }
        }
    }
}

@Composable
fun PlayerBar(m: AppModel) {
    val s by m.player.state.collectAsState()
    val inMix = s.current?.source is Track.Source.Mix
    val t = if (inMix) m.mixSong?.let { it.copy(album = "${s.current?.title} · song ${m.mixSongNumber} of ${s.current?.artist?.substringBefore(' ')}") } ?: s.current else s.current
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, tonalElevation = 3.dp) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
            var dragging by remember { mutableStateOf<Float?>(null) }
            val dur = s.durationMs.coerceAtLeast(1)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(fmtTime(dragging?.let { (it * dur).toLong() } ?: s.positionMs), style = MaterialTheme.typography.labelSmall)
                Slider(value = dragging ?: (s.positionMs.toFloat() / dur).coerceIn(0f, 1f), onValueChange = { dragging = it },
                    onValueChangeFinished = { dragging?.let { m.player.seekTo((it * dur).toLong()) }; dragging = null },
                    modifier = Modifier.weight(1f).padding(horizontal = 10.dp))
                Text(fmtTime(s.durationMs), style = MaterialTheme.typography.labelSmall)
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Artwork(t?.artUrl, RoundedCornerShape(10.dp), Modifier.size(56.dp))
                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                    Text(t?.title ?: "Nothing playing", fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(t?.let { "${it.artist} · ${it.album}" } ?: "", style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(listOf(s.format, s.output).filter { it.isNotEmpty() }.joinToString("  ·  "), style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                IconButton(onClick = { m.player.previous() }) { Icon(Icons.Rounded.SkipPrevious, "Previous") }
                FilledIconButton(onClick = { m.playPause() }, modifier = Modifier.size(52.dp)) {
                    if (s.loading) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp, color = MaterialTheme.colorScheme.onPrimary)
                    else Icon(if (s.playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, "Play/pause")
                }
                IconButton(onClick = { m.player.next() }) { Icon(Icons.Rounded.SkipNext, "Next") }
                Spacer(Modifier.width(16.dp))
                LabeledSlider("Speed", s.speed, 0.5f..1.5f, "%.2fx".format(s.speed)) { m.player.setSpeed((it * 100).toInt() / 100f) }
                if (s.linkPitch) Text("Pitch follows speed", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                else LabeledSlider("Pitch", s.pitch, 0.5f..1.5f, "%.2fx".format(s.pitch)) { m.player.setPitch((it * 100).toInt() / 100f) }
                Icon(Icons.Rounded.VolumeUp, null, Modifier.padding(start = 8.dp))
                Slider(s.volume, { m.player.setVolume(it) }, Modifier.width(110.dp))
            }
            s.error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            m.notice?.let { Text(it, color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

@Composable
private fun LabeledSlider(label: String, value: Float, range: ClosedFloatingPointRange<Float>, shown: String, onChange: (Float) -> Unit) {
    Column(Modifier.width(140.dp).padding(horizontal = 6.dp)) {
        Row { Text(label, style = MaterialTheme.typography.labelSmall, modifier = Modifier.weight(1f)); Text(shown, style = MaterialTheme.typography.labelSmall) }
        Slider(value, onChange, valueRange = range, modifier = Modifier.height(28.dp))
    }
}

private fun arcLabel(a: EnergyArc) = when (a) {
    EnergyArc.STEADY -> "Steady"
    EnergyArc.BUILD -> "Build up"
    EnergyArc.WAVE -> "Waves"
    EnergyArc.COOL_DOWN -> "Cool down"
    EnergyArc.MASHUP -> "Mashup"
    EnergyArc.DROP_HEAVY -> "Drop heavy"
    EnergyArc.NEVER_STOP -> "Never stop"
}

private fun fxLabel(f: BlendFx) = when (f) {
    BlendFx.ECHO -> "Echo out"
    BlendFx.REVERB -> "Reverb wash"
    BlendFx.LOW_SWAP -> "Low swap"
    BlendFx.BAND_SWAP -> "Band by band"
    BlendFx.FILTER_OUT -> "Filter out"
    BlendFx.NONE -> "None"
}

/** The phone's three-state option: left to Auto, asked for (highlighted), ruled out (red, struck through). */
@Composable
private fun PickChip(pick: Pick, text: String, enabled: Boolean, onClick: () -> Unit) {
    val out = pick == Pick.EXCLUDE
    FilterChip(
        selected = pick != Pick.ANY,
        onClick = onClick,
        enabled = enabled,
        label = { Text(text, textDecoration = if (out) TextDecoration.LineThrough else null) },
        colors = if (out) FilterChipDefaults.filterChipColors(
            selectedContainerColor = MaterialTheme.colorScheme.errorContainer,
            selectedLabelColor = MaterialTheme.colorScheme.onErrorContainer,
        ) else FilterChipDefaults.filterChipColors(),
    )
}

/** The phone's Auto DJ screen: pick the songs and the shape, then Magic DJ (build and play) or build only. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AutoDjScreen(m: AppModel) {
    val a = m.autoDj
    Header("Auto DJ")
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Text("Builds a mix the way the phone does: songs ordered by tempo, key and energy, every blend on the bar, both drops at once where two songs allow it. It is saved with your mixes.",
            color = MaterialTheme.colorScheme.onSurfaceVariant)
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Songs", style = MaterialTheme.typography.titleSmall)
            var open by remember { mutableStateOf(false) }
            Box {
                OutlinedButton(onClick = { open = true }, enabled = !a.building) {
                    Icon(Icons.AutoMirrored.Rounded.QueueMusic, null); Spacer(Modifier.width(8.dp))
                    Text(a.playlist?.let { "${it.name} · ${it.songCount} songs" } ?: "Whole library")
                }
                DropdownMenu(open, { open = false }) {
                    DropdownMenuItem(text = { Text("Whole library") }, onClick = { a.playlist = null; open = false })
                    m.playlists.forEach { p -> DropdownMenuItem(text = { Text("${p.name} · ${p.songCount}") }, onClick = { a.playlist = p; open = false }) }
                }
            }
            Text(if (a.playlist == null) "Songs already analysed are used, plus up to 60 new ones per mix (as on the phone)." else "Every song of the playlist is analysed.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Column {
            Text("Length · ${a.minutes} min", style = MaterialTheme.typography.titleSmall)
            Slider(a.minutes.toFloat(), { a.minutes = (it / 5).toInt() * 5 }, valueRange = 15f..240f, enabled = !a.building, modifier = Modifier.widthIn(max = 480.dp))
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Energy", style = MaterialTheme.typography.titleSmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(EnergyArc.WAVE, EnergyArc.BUILD, EnergyArc.STEADY, EnergyArc.COOL_DOWN, EnergyArc.MASHUP, EnergyArc.DROP_HEAVY, EnergyArc.NEVER_STOP)
                    .forEach { e -> PickChip(a.arcPicks[e.name] ?: Pick.ANY, arcLabel(e), !a.building) { a.cycleArc(e) } }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Longest blend", style = MaterialTheme.typography.titleSmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AutoDjModel.BLEND_BARS.forEach { b -> PickChip(a.barPicks[b.toString()] ?: Pick.ANY, "$b bars", !a.building) { a.cycleBars(b) } }
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Effects", style = MaterialTheme.typography.titleSmall)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AutoDjModel.FX.forEach { f -> PickChip(a.fxPicks[f.name] ?: Pick.ANY, fxLabel(f), !a.building) { a.cycleFx(f) } }
            }
            Text("Click an option to ask for it, click again to rule it out (red), and once more to leave it to Auto. Auto uses everything that is not ruled out.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Column(Modifier.widthIn(max = 640.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            SettingSwitch("Harmonic mixing", "Prefer songs whose keys sit next to each other on the Camelot wheel.", a.harmonic) { a.harmonic = it }
            SettingSwitch("Start from the song playing now", m.player.state.collectAsState().value.current?.takeIf { it.source is Track.Source.Navidrome }?.let { "${it.artist} - ${it.title}" }
                ?: "Play a Navidrome song first; otherwise the energy shape picks the first song.", a.fromCurrent) { a.fromCurrent = it }
            Text("True double drops are always on here: the Windows app reads every song in full, so the DJ engine mixes them all.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Button(onClick = { a.build(play = true) }, enabled = !a.building) { Icon(Icons.Rounded.AutoAwesome, null); Spacer(Modifier.width(6.dp)); Text("Magic DJ") }
            FilledTonalButton(onClick = { a.build(play = false) }, enabled = !a.building) { Icon(Icons.Rounded.Build, null); Spacer(Modifier.width(6.dp)); Text("Build mix") }
            if (a.building) OutlinedButton(onClick = { a.cancel() }) { Text("Cancel") }
        }
        a.progress?.let { p ->
            Column(Modifier.widthIn(max = 480.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(if (p.total > 0) "${p.stage} · ${p.done} of ${p.total}" else p.stage, style = MaterialTheme.typography.bodySmall)
                if (p.total > 0) LinearProgressIndicator(progress = { p.done.toFloat() / p.total }, modifier = Modifier.fillMaxWidth())
                else LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        }
        a.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        a.last?.let { x ->
            Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(16.dp), modifier = Modifier.widthIn(max = 720.dp)) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("New mix", style = MaterialTheme.typography.titleMedium)
                            Text("${x.result.songs.size} songs · %.0f min · %d double drops · %s".format(x.minutes, x.doubleDrops, x.result.mix.arc?.let(::arcLabel) ?: ""),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        FilledTonalButton(onClick = { a.playLast() }) { Icon(Icons.Rounded.PlayArrow, null); Text("Play") }
                    }
                    x.result.songs.forEachIndexed { i, s ->
                        val b = x.result.set.blends.getOrNull(i)
                        val mp = x.result.mix.blends.getOrNull(i)
                        val tail = listOfNotNull(
                            mp?.let { "${it.bars} bars" },
                            mp?.fx?.takeIf { it != BlendFx.NONE }?.let(::fxLabel),
                            "double drop".takeIf { b?.doubleDrop == true },
                        ).joinToString(" · ")
                        Text("%2d. %s - %s".format(i + 1, s.artist, s.title) + if (tail.isNotEmpty() && i < x.result.songs.size - 1) "   ⟶ $tail" else "",
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}
