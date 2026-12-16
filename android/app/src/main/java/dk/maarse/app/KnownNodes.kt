package dk.maarse.app

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Fixed repeaters, relays and anchors that the shared server knows a position for (its public map), so that
 * the map shows them also when no radio is connected. They are kept on the phone and refreshed now and then.
 */
object KnownNodes {
    data class Known(val addr: String, val name: String, val lat: Double, val lon: Double, val lastSeenMs: Long)

    val list = MutableStateFlow<List<Known>>(emptyList())

    private const val EVERY_MS = 10 * 60_000L
    private const val FILE = "known-repeaters.json"
    private val worker by lazy { Executors.newSingleThreadExecutor() }
    private val http by lazy { OkHttpClient.Builder().callTimeout(15, TimeUnit.SECONDS).build() }
    @Volatile private var triedAt = 0L
    @Volatile private var loaded = false

    /** Parses the server's `/api/public/map`: fixed nodes with a role of repeater, relay or anchor and a position. */
    fun parse(json: String): List<Known> {
        val nodes = JSONObject(json).optJSONArray("nodes") ?: return emptyList()
        return (0 until nodes.length()).mapNotNull { i ->
            val n = nodes.getJSONObject(i)
            if (n.optBoolean("mobile") || n.optString("role") !in setOf("Repeater", "Relay", "Anchor")) return@mapNotNull null
            if (n.isNull("lat") || n.isNull("lon")) return@mapNotNull null
            val addr = n.optString("addr").lowercase()
            if (!Regex("[0-9a-f]{32}").matches(addr)) return@mapNotNull null
            Known(addr, n.optString("name").trim(), n.getDouble("lat"), n.getDouble("lon"), n.optLong("last_seen") * 1000)
        }
    }

    /** Loads what was kept, then asks the server if it was not asked in the last ten minutes. Never blocks. */
    fun refresh(context: Context) {
        val app = context.applicationContext
        val now = System.currentTimeMillis()
        if (now - triedAt < EVERY_MS && loaded) return
        triedAt = now
        worker.execute {
            val file = File(app.filesDir, FILE)
            if (!loaded) {
                loaded = true
                runCatching { if (file.exists()) list.value = parse(file.readText()) }
            }
            val address = WarSync.server(app).trimEnd('/')
            if (!address.startsWith("https://")) return@execute
            runCatching {
                http.newCall(Request.Builder().url("$address/api/public/map").build()).execute().use { r ->
                    if (!r.isSuccessful) return@use
                    val body = r.body?.string() ?: return@use
                    val parsed = parse(body)
                    list.value = parsed
                    file.writeText(body)
                }
            }
        }
    }
}
