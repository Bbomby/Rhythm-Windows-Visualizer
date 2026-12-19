// SPDX-License-Identifier: GPL-3.0-or-later
// Rhythm for Windows (Compose Multiplatform desktop). See docs/DESKTOP_PORT_PLAN.md.

import org.jetbrains.compose.desktop.application.dsl.TargetFormat

plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.compose.multiplatform)
}

kotlin { jvmToolchain(21) }

// The optional visualizer add-on (MilkDrop-style visualizer, scenes, layers) is built in when its sources are here:
// desktopApp/src/viz and native/rhythm-viz. Without them this builds Rhythm's core. -PnoViz builds core anyway.
val vizAddon = file("src/viz").isDirectory && rootProject.file("native/rhythm-viz").isDirectory && !project.hasProperty("noViz")

// Android sources reused as-is (listed in shared-sources.txt), copied so only those files compile here.
val appJava = rootProject.file("app/src/main/java")
val sharedLists = listOfNotNull(file("shared-sources.txt"), file("shared-sources-viz.txt").takeIf { vizAddon })
val syncShared by tasks.registering(Sync::class) {
    inputs.files(sharedLists)
    from(appJava) {
        include(sharedLists.flatMap { it.readLines() }.map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") })
    }
    into(layout.buildDirectory.dir("generated/rhythmShared"))
}
sourceSets.main {
    kotlin.srcDir(syncShared)
    if (vizAddon) kotlin.srcDir("src/viz/kotlin")
}

// Native engine (native/rhythm-desktop): symphonia decode + WASAPI output + DPAPI, built with cargo.
val nativeCrate = rootProject.file("native/rhythm-desktop")
val cargoBin: String = File(System.getProperty("user.home"), ".cargo/bin/cargo.exe").takeIf { it.exists() }?.absolutePath ?: "cargo"
val buildNative by tasks.registering(Exec::class) {
    workingDir = nativeCrate
    commandLine(listOf(cargoBin, "build", "--release") + (if (vizAddon) listOf("--features", "viz") else emptyList()))
    inputs.property("vizAddon", vizAddon)
    inputs.dir(nativeCrate.resolve("src"))
    inputs.file(nativeCrate.resolve("Cargo.toml"))
    outputs.file(nativeCrate.resolve("target/release/rhythm_desktop.dll"))
}
val nativeResources = layout.buildDirectory.dir("nativeResources")
val copyNative by tasks.registering(Copy::class) {
    dependsOn(buildNative)
    from(nativeCrate.resolve("target/release/rhythm_desktop.dll"))
    // visualizer presets shipped with the Android app (visualizer add-on only)
    if (vizAddon) from(rootProject.file("app/src/main/assets/visualizer/presets")) {
        include("*.milk")
        exclude("*Template*")
        into("presets")
    }
    into(nativeResources.map { it.dir("windows") })
}

dependencies {
    implementation(compose.desktop.currentOs)
    implementation(compose.material3)
    implementation(compose.materialIconsExtended)
    implementation(libs.org.jetbrains.kotlinx.coroutines.swing)
    implementation(libs.com.squareup.okhttp3.okhttp)
    implementation(libs.org.json)
    implementation(libs.net.jthink.jaudiotagger)
    implementation(libs.com.google.code.gson.gson)
}

// Silent end-to-end check of the player (shared mode, volume 0): ./gradlew :desktopApp:selfTest -Pfiles="a.flac;b.flac"
tasks.register<JavaExec>("selfTest") {
    dependsOn(copyNative, tasks.named("classes"))
    classpath = sourceSets.main.get().runtimeClasspath
    mainClass.set("chromahub.rhythm.desktop.SelfTestKt")
    systemProperty("rhythm.native.dir", nativeResources.get().dir("windows").asFile.absolutePath)
    if (project.hasProperty("viz")) systemProperty("viz", "1")
    if (project.hasProperty("effects")) systemProperty("effects", "1")
    (project.findProperty("mix") as String?)?.let { systemProperty("mix", it) }
    (project.findProperty("autodj") as String?)?.let { systemProperty("autodj", it) }
    (project.findProperty("vizscene") as String?)?.let { systemProperty("vizscene", it) }
    (project.findProperty("vizseed") as String?)?.let { systemProperty("vizseed", it) }
    (project.findProperty("blendfx") as String?)?.let { systemProperty("blendfx", it) }
    (project.findProperty("eqtest") as String?)?.let { systemProperty("eqtest", it) }
    (project.findProperty("chromatest") as String?)?.let { systemProperty("chromatest", it) }
    (project.findProperty("vizout") as String?)?.let { systemProperty("vizout", it) }
    args((project.findProperty("files") as String? ?: "").split(';').filter { it.isNotBlank() })
}

compose.desktop {
    application {
        mainClass = "chromahub.rhythm.desktop.MainKt"
        jvmArgs += listOf("-Xmx1g", "-Dfile.encoding=UTF-8")
        nativeDistributions {
            // .msi/.exe installers need WiX 3.x on PATH (JDK 21 jpackage); createDistributable needs nothing extra
            targetFormats(TargetFormat.Msi, TargetFormat.Exe)
            includeAllModules = true
            packageName = "Rhythm"
            // -PappVersion=1.0.1 for a release: Windows installers only upgrade an older install to a higher version
            packageVersion = (project.findProperty("appVersion") as String?) ?: "1.0.0"
            vendor = "Rhythm"
            appResourcesRootDir.set(nativeResources)
            windows {
                iconFile.set(project.file("src/main/resources/rhythm.ico"))
                menu = true
                shortcut = true
                dirChooser = true
                upgradeUuid = "4f2a8d0e-6c1b-4b7e-9a51-2f3d7c9e8b10"
            }
        }
    }
}

tasks.matching { it.name in setOf("prepareAppResources", "run", "createDistributable", "runDistributable") }.configureEach {
    dependsOn(copyNative)
}
tasks.withType<JavaExec>().matching { it.name == "run" }.configureEach {
    systemProperty("rhythm.native.dir", nativeResources.get().dir("windows").asFile.absolutePath)
}
