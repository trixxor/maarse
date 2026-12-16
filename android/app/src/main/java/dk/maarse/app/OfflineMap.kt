package dk.maarse.app

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream

/**
 * The map of Denmark kept on this phone: the person chooses whether to download it. The same files and the
 * same checks as on the host (docs/map.md).
 */
object OfflineMap {
    data class Installed(val level: String, val bytes: Long, val build: String, val maxZoom: Int)
    data class Download(val level: String, val received: Long, val total: Long, val verifying: Boolean = false)
    data class State(
        val installed: Installed? = null,
        val files: List<MapTiles.MapFile> = emptyList(),
        val download: Download? = null,
        val checking: Boolean = false,
        val onlineOn: Boolean = true,
        val error: String = "",
    )

    val state = MutableStateFlow(State())

    private lateinit var app: Context
    private val http by lazy { okhttp3.OkHttpClient() }
    @Volatile private var cancelled = false
    private var build = ""

    private fun dir() = File(app.filesDir, "map").apply { mkdirs() }
    fun file() = File(dir(), "denmark.pmtiles")
    private fun note() = File(dir(), "installed.json")
    private fun prefs() = app.getSharedPreferences("map", Context.MODE_PRIVATE)

    fun init(context: Context) {
        if (::app.isInitialized) return
        app = context.applicationContext
        val installed = runCatching {
            val o = JSONObject(note().readText())
            val level = o.getString("level")
            Installed(level, o.getLong("bytes"), o.optString("build"), o.optInt("maxzoom", MapTiles.maxZoomOf(level))).takeIf { file().length() == it.bytes }
        }.getOrNull()
        state.value = State(installed = installed, onlineOn = prefs().getBoolean("online", true))
    }

    fun setOnline(on: Boolean) {
        prefs().edit().putBoolean("online", on).apply()
        state.update { it.copy(onlineOn = on) }
    }

    private fun internet(): Boolean = runCatching {
        val m = app.getSystemService(ConnectivityManager::class.java)
        m.getNetworkCapabilities(m.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
    }.getOrDefault(true)

    /** Where the map comes from now. */
    fun source() = MapTiles.source(state.value.installed != null, state.value.onlineOn, internet())

    private fun get(url: String, from: Long = 0) = okhttp3.Request.Builder().url(url)
        .apply { if (from > 0) header("Range", "bytes=$from-") }.build()

    private fun fetchManifest(): MapTiles.Manifest {
        http.newCall(get(MapTiles.MANIFEST_URL)).execute().use { r ->
            if (!r.isSuccessful) error("HTTP ${r.code}")
            val m = MapTiles.manifest(r.body?.string().orEmpty()) ?: error("not a map list")
            build = m.build
            state.update { it.copy(files = m.files) }
            return m
        }
    }

    /** Looks up what can be downloaded, and how big it is. */
    fun check() {
        if (state.value.checking || state.value.download != null) return
        state.update { it.copy(checking = true, error = "") }
        Thread {
            val result = runCatching { fetchManifest() }
            state.update { it.copy(checking = false, error = result.exceptionOrNull()?.message.orEmpty()) }
        }.start()
    }

    /** Downloads one level; a download that was stopped carries on where it was. */
    fun download(level: String) {
        if (state.value.download != null) return
        cancelled = false
        state.update { it.copy(download = Download(level, 0, 0), error = "") }
        Thread {
            val result = runCatching {
                val want = fetchManifest().files.firstOrNull { it.level == level } ?: error("not offered")
                val part = File(dir(), want.name + ".part")
                if (part.length() > want.bytes) part.delete()
                if (part.length() < want.bytes) http.newCall(get(MapTiles.fileUrl(MapTiles.MANIFEST_URL, want.name), part.length())).execute().use { r ->
                    if (!r.isSuccessful) error("HTTP ${r.code}")
                    val resume = r.code == 206
                    var received = if (resume) part.length() else 0L
                    var shown = 0L
                    val input = r.body?.byteStream() ?: error("empty answer")
                    FileOutputStream(part, resume).use { out ->
                        val buffer = ByteArray(1 shl 16)
                        while (!cancelled) {
                            val n = input.read(buffer)
                            if (n < 0) break
                            out.write(buffer, 0, n)
                            received += n
                            if (System.currentTimeMillis() - shown > 300) {
                                shown = System.currentTimeMillis()
                                state.update { it.copy(download = Download(level, received, want.bytes)) }
                            }
                        }
                    }
                }
                if (cancelled) return@runCatching
                state.update { it.copy(download = Download(level, want.bytes, want.bytes, verifying = true)) }
                when (MapTiles.install(part, want, file())) {
                    MapTiles.Install.DONE -> {
                        val maxZoom = want.maxZoom.takeIf { it > 0 } ?: MapTiles.maxZoomOf(level)
                        note().writeText(JSONObject().put("level", level).put("bytes", want.bytes).put("build", build).put("maxzoom", maxZoom).toString())
                        state.update { it.copy(installed = Installed(level, want.bytes, build, maxZoom)) }
                    }
                    MapTiles.Install.INCOMPLETE -> error("the download stopped early")
                    MapTiles.Install.WRONG -> error("checksum mismatch")
                }
            }
            state.update { it.copy(download = null, error = if (cancelled) "" else result.exceptionOrNull()?.message.orEmpty()) }
        }.start()
    }

    fun cancel() { cancelled = true }

    fun delete() {
        if (state.value.download != null) return
        dir().listFiles()?.forEach { it.delete() }
        state.update { it.copy(installed = null, error = "") }
    }
}
