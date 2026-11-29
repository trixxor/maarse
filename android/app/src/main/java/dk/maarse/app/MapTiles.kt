package dk.maarse.app

import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import kotlin.math.cos
import kotlin.math.ln
import kotlin.math.pow

/** Where the map comes from: plain code, so it can be tested without a phone. */
object MapTiles {
    /** A downloaded map file, the online map, or the plain grid when there is neither. */
    enum class Source { FILE, ONLINE, GRID }

    /** The same default as the web client and the host: the project's own release. */
    const val MANIFEST_URL = "https://github.com/trixxor/maarse/releases/download/map-dk/map-manifest.json"

    fun onlineStyle(dark: Boolean) = "https://tiles.openfreemap.org/styles/" + if (dark) "dark" else "positron"

    const val ONLINE_CREDIT = "OpenFreeMap © OpenMapTiles Data from OpenStreetMap"
    const val FILE_CREDIT = "© OpenStreetMap contributors · Protomaps"

    fun source(installed: Boolean, onlineOn: Boolean, internet: Boolean) =
        if (installed) Source.FILE else if (onlineOn && internet) Source.ONLINE else Source.GRID

    /**
     * The shared style (made for the host's web server) pointed at the downloaded file and the app's own assets.
     * [maxZoom] is the file's last zoom level: the source stops there, so closer views stretch those tiles
     * instead of asking for ones that do not exist.
     */
    fun offlineStyle(template: String, file: String, maxZoom: Int): String = template
        // The source's limit is the one right after its file; the layers' own limits stay.
        .replace(Regex("""(denmark\.pmtiles"[^{}\[\]]*?"maxzoom":)\d+""")) { it.groupValues[1] + maxZoom }
        .replace("pmtiles://{{ORIGIN}}/map/denmark.pmtiles", "pmtiles://file://$file")
        .replace("{{ORIGIN}}/map/", "asset://map/")

    /** The last zoom level of a downloaded level, for a file noted without it. */
    fun maxZoomOf(level: String) = if (level == "detailed") 13 else 10

    data class MapFile(val level: String, val name: String, val bytes: Long, val sha256: String, val maxZoom: Int)

    data class Manifest(val build: String, val files: List<MapFile>)

    /** The list of map files that can be downloaded; null if it is not such a list. Bad entries are left out. */
    fun manifest(text: String): Manifest? = runCatching {
        val o = JSONObject(text)
        if (o.getInt("schema") != 1) return null
        val files = o.getJSONArray("files")
        Manifest(o.getString("build"), (0 until files.length()).mapNotNull { i ->
            val f = files.getJSONObject(i)
            val file = MapFile(f.getString("level"), f.getString("name"), f.getLong("bytes"), f.getString("sha256").lowercase(), f.optInt("maxzoom"))
            // A plain file name only, and a complete checksum.
            file.takeIf { it.name.matches(Regex("[a-z0-9._-]+\\.pmtiles")) && !it.name.contains("..") && it.sha256.matches(Regex("[0-9a-f]{64}")) && it.bytes > 0 }
        })
    }.getOrNull()

    fun fileUrl(manifestUrl: String, name: String) = manifestUrl.substringBeforeLast('/') + "/" + name

    enum class Install { DONE, INCOMPLETE, WRONG }

    /**
     * Puts the downloaded [part] in place of [target] if it is the whole file and its checksum is right. A short
     * file is kept for the next try; a wrong one is deleted and the old map stays.
     */
    fun install(part: File, want: MapFile, target: File): Install {
        if (part.length() < want.bytes) return Install.INCOMPLETE
        val digest = MessageDigest.getInstance("SHA-256")
        part.inputStream().use { input ->
            val buffer = ByteArray(1 shl 16)
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
            }
        }
        val got = digest.digest().joinToString("") { "%02x".format(it) }
        if (part.length() != want.bytes || got != want.sha256) { part.delete(); return Install.WRONG }
        // Android replaces an existing file when renaming; elsewhere it has to go first.
        if (!part.renameTo(target)) { target.delete(); if (!part.renameTo(target)) return Install.INCOMPLETE }
        return Install.DONE
    }

    /** The other way round: how many metres a screen pixel covers at [zoom]. */
    fun metresPerPixel(zoom: Double, lat: Double, density: Float): Double =
        40_075_016.686 * cos(Math.toRadians(lat)) / (512 * density * 2.0.pow(zoom))

    /**
     * The map library's zoom level for a view with [metresPerPixel] screen pixels at latitude [lat], on a screen
     * with [density] screen pixels per map pixel.
     */
    fun zoom(metresPerPixel: Double, lat: Double, density: Float): Double =
        ln(40_075_016.686 * cos(Math.toRadians(lat)) / (512 * density * metresPerPixel)) / ln(2.0)
}
