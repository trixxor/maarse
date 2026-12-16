import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// A private test build (MAARSE_CAR_NAVIGATION=1) that registers the car screen as a navigation app: a map without
// a panel, in the place of the car's navigation app. Google requires turn-by-turn directions for that, which Må:rse
// does not give, so this build is not for release.
val carNavigation = System.getenv("MAARSE_CAR_NAVIGATION") == "1"

// The app ships for phones only (arm64-v8a). The emulator on a PC needs x86_64 as well: build with
// -Pmaarse.x86=true (or MAARSE_X86=1). That adds the x86_64 libraries of maarse-host and of the map; it makes the APK about twice as big.
val withX86 = (project.findProperty("maarse.x86") as String?)?.toBoolean() ?: (System.getenv("MAARSE_X86") == "1")
val abis = if (withX86) listOf("arm64-v8a", "x86_64") else listOf("arm64-v8a")

// The release number: MAARSE_VERSION (set by a release build), else version.txt at the repository root.
val releaseVersion: String = System.getenv("MAARSE_VERSION")?.removePrefix("v")?.takeIf { it.isNotBlank() }
    ?: File(rootProject.projectDir.parentFile, "version.txt").readText().trim()
// Android installs an update only if this does not go down: 0.9.22 is 9022 (the builds before had 1 to 5).
val releaseCode: Int = releaseVersion.split('.', '-', '+').let { (major, minor, patch) -> major.toInt() * 1_000_000 + minor.toInt() * 1_000 + patch.toInt() }

android {
    namespace = "dk.maarse.app"
    compileSdk = 36
    ndkVersion = "27.2.12479018"

    defaultConfig {
        // The package name everywhere (APK and Google Play bundle). The code namespace stays dk.maarse.app.
        applicationId = "com.nullkit.dk.maarse"
        minSdk = 26
        targetSdk = 36
        versionCode = releaseCode
        versionName = releaseVersion
        buildConfigField("boolean", "CAR_NAVIGATION", "$carNavigation")
        manifestPlaceholders["carCategory"] = "androidx.car.app.category." + if (carNavigation) "NAVIGATION" else "POI"
        manifestPlaceholders["carTemplates"] = "androidx.car.app." + if (carNavigation) "NAVIGATION_TEMPLATES" else "MAP_TEMPLATES"
        // The processors maarse-host is built for; other libraries (the map) must not add more.
        ndk { abiFilters += abis }
    }

    buildTypes {
        // Signed afterwards by tools/build_apk.py (release key or debug key).
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures { compose = true; buildConfig = true }
    packaging { jniLibs { useLegacyPackaging = true } }
}

// maarse-host as a native library (maarse-android crate), built with cargo-ndk.
val cargoNdk by tasks.registering(Exec::class) {
    val root = rootProject.projectDir.parentFile
    workingDir = root
    val ndk = System.getenv("ANDROID_NDK_HOME")
        ?: File(System.getenv("LOCALAPPDATA") ?: "", "Android/Sdk/ndk/27.2.12479018").path
    environment("ANDROID_NDK_HOME", ndk)
    // Libraries of a processor that is no longer built must not stay behind in the APK.
    doFirst { listOf("arm64-v8a", "x86_64").filter { it !in abis }.forEach { File(projectDir, "src/main/jniLibs/$it").deleteRecursively() } }
    commandLine(
        listOf("cargo", "ndk") + abis.flatMap { listOf("-t", it) } + listOf(
            "-P", "26",
            "-o", File(projectDir, "src/main/jniLibs").path,
            "build", "-p", "maarse-android", "--profile", "android",
        ),
    )
}
tasks.named("preBuild") { dependsOn(cargoNdk) }

// The language files (shared with the web client) go into the app as assets/i18n.
val copyLanguages by tasks.registering(Copy::class) {
    from(File(rootProject.projectDir.parentFile, "i18n")) { include("*.json") }
    into(layout.buildDirectory.dir("generated/i18n/i18n"))
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/i18n"))
tasks.named("preBuild") { dependsOn(copyLanguages) }

// The simplified borders of the Danish regions (shared with the web client) go into the app as assets/regions.
val copyRegions by tasks.registering(Copy::class) {
    from(File(rootProject.projectDir.parentFile, "maarse-client")) { include("regions-dk.json") }
    into(layout.buildDirectory.dir("generated/regions/regions"))
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/regions"))
tasks.named("preBuild") { dependsOn(copyRegions) }

// The map's styles, fonts and symbols (shared with the web client) go into the app as assets/map.
val copyMapFiles by tasks.registering(Copy::class) {
    from(File(rootProject.projectDir.parentFile, "maarse-client/map")) { include("style-*.json", "fonts/**", "sprite/**", "LICENSE-*") }
    into(layout.buildDirectory.dir("generated/map/map"))
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/map"))
tasks.named("preBuild") { dependsOn(copyMapFiles) }

// The Tilewords word lists (third-party data, gzipped) and their licence texts go into the app as
// assets/words/<language>.words (gzip) and assets/licenses (the same files the PC host embeds).
val copyWordLists by tasks.registering(Sync::class) {
    from(File(rootProject.projectDir.parentFile, "third-party/wordlists")) {
        include("words/*.gz", "licenses/**", "LICENSES.md")
    }
    // Android's build tools unpack files that end in .gz; a different ending keeps them as they are.
    rename { name -> if (name.endsWith(".txt.gz")) name.removeSuffix(".txt.gz") + ".words" else name }
    into(layout.buildDirectory.dir("generated/wordlists"))
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/wordlists"))
tasks.named("preBuild") { dependsOn(copyWordLists) }

// The Play bundle carries a whole APK, so that a copy from the store (installed in parts) can still be passed
// on to another phone: MAARSE_SHARE_APK = the signed APK of the same version, built first. Unset: none.
val copyShareApk by tasks.registering {
    // Plain file work, run every time: a build without the variable must not keep an older APK.
    val source = System.getenv("MAARSE_SHARE_APK").orEmpty()
    val target = layout.buildDirectory.dir("generated/shareapk/share")
    outputs.upToDateWhen { false }
    doLast {
        val dir = target.get().asFile
        dir.deleteRecursively()
        dir.mkdirs()
        if (source.isNotBlank()) File(source).copyTo(File(dir, "maarse.apk"))
    }
}
android.sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/shareapk"))
android.androidResources.noCompress += "apk"
tasks.named("preBuild") { dependsOn(copyShareApk) }

dependencies {
    val bom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(bom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.core:core-telecom:1.0.0")
    // Android Auto: the car screen (templated messaging needs car API level 7).
    implementation("androidx.car.app:app:1.7.0")
    implementation("androidx.car.app:app-projected:1.7.0")
    // Sight: the camera preview (preview only).
    val camerax = "1.4.1"
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    // The map, online or from a downloaded file (PMTiles).
    implementation("org.maplibre.gl:android-sdk:12.3.1")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    // QR codes: linking a device by scanning its code on the master device.
    implementation("com.google.zxing:core:3.5.3")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    testImplementation("junit:junit:4.13.2")
    // Android's own JSON classes are empty stubs in unit tests.
    testImplementation("org.json:json:20240303")
}
