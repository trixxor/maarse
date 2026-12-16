package dk.maarse.app

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * APRS stations the host's gateway has heard (amateur radio), for the map layer "APRS stations".
 * Read only: the host sends nothing because of this list (`GET /api/aprs/stations`). The PC web client
 * shows the same layer with the same colour (violet diamond) and wording.
 */
object AprsStations {
    data class Station(val call: String, val lat: Double, val lon: Double, val symbol: String, val comment: String, val ageS: Long, val via: String, val fetchedMs: Long) {
        /** Seconds since the station was heard, counted from now. */
        fun ageNow() = ageS + (System.currentTimeMillis() - fetchedMs) / 1000
    }

    val list = MutableStateFlow<List<Station>>(emptyList())
    /** Is the APRS gateway switched on at the host? */
    val gateway = MutableStateFlow(false)
    /** The person's choice; until they choose, the layer is on exactly when the gateway is. */
    val choice = MutableStateFlow<Boolean?>(null)

    private val worker by lazy { Executors.newSingleThreadExecutor() }
    private val http by lazy { OkHttpClient.Builder().callTimeout(10, TimeUnit.SECONDS).build() }
    @Volatile private var triedAt = 0L
    private const val EVERY_MS = 30_000L

    fun on() = choice.value ?: gateway.value

    fun load(context: Context) {
        val p = context.getSharedPreferences("maarse", Context.MODE_PRIVATE)
        choice.value = if (p.contains("showAprs")) p.getBoolean("showAprs", false) else null
    }

    fun setShown(context: Context, on: Boolean) {
        context.getSharedPreferences("maarse", Context.MODE_PRIVATE).edit().putBoolean("showAprs", on).apply()
        choice.value = on
        refresh(force = true)
    }

    /** Parses the host's `{"stations":[...]}`. */
    fun parse(json: String, now: Long = System.currentTimeMillis()): List<Station> {
        val a = JSONObject(json).optJSONArray("stations") ?: return emptyList()
        return (0 until a.length()).mapNotNull { i ->
            val o = a.getJSONObject(i)
            if (o.isNull("lat") || o.isNull("lon")) return@mapNotNull null
            Station(o.optString("call"), o.getDouble("lat"), o.getDouble("lon"), o.optString("symbol"), o.optString("comment"), o.optLong("age_s"), o.optString("via"), now)
        }
    }

    /** Asks the host at most every 30 seconds. Never blocks. Without a host (a radio alone) there is nothing to ask. */
    fun refresh(force: Boolean = false) {
        val now = System.currentTimeMillis()
        if (!force && now - triedAt < EVERY_MS) return
        triedAt = now
        worker.execute {
            val base = Node.hostBase() ?: run { list.value = emptyList(); return@execute }
            fun get(path: String): String? = runCatching {
                val rb = Request.Builder().url(base.first + path)
                if (base.second.isNotEmpty()) rb.header("Authorization", "Bearer " + base.second)
                http.newCall(rb.build()).execute().use { r -> if (r.isSuccessful) r.body?.string() else null }
            }.getOrNull()
            val settings = get("/api/settings")?.let { runCatching { JSONObject(it) }.getOrNull() }
            gateway.value = settings != null && !settings.isNull("aprs")
            list.value = if (on()) get("/api/aprs/stations")?.let { runCatching { parse(it) }.getOrNull() } ?: emptyList() else emptyList()
        }
    }
}
