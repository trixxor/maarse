package dk.maarse.app

import android.content.Context
import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Traffic and debugging: every packet the host sends and receives, with the reason for each choice
 * (maarse-host/src/debug.rs and node/traffic.rs), read from the host's HTTP API (`/api/debug/events`,
 * `/api/debug/snapshot`, `/api/debug/log`). The host always records; [shown] only decides whether the app
 * shows it (the Traffic page, and "Show the route" on your own messages). The PC web client has the same page.
 */
object Traffic {
    private val http by lazy { OkHttpClient() }
    /** Events kept in the app (the host keeps more; Save log has everything). */
    const val KEEP = 3000

    val shown = MutableStateFlow(false)
    val events = MutableStateFlow<List<JSONObject>>(emptyList())
    val snapshot = MutableStateFlow<JSONObject?>(null)
    val error = MutableStateFlow("")
    /** The message whose journey is open (packet or message ID, 16 hex digits), or null. */
    val journey = MutableStateFlow<String?>(null)
    /** A channel message waiting to be found in the events (it has no message ID). */
    val pending = MutableStateFlow<Msg?>(null)
    private var since = 0L
    /** The number of the last event taken, so none is added twice. */
    private var lastSeq = 0L

    fun load(context: Context) {
        shown.value = context.getSharedPreferences("maarse", Context.MODE_PRIVATE).getBoolean("showTraffic", false)
    }

    fun setShown(context: Context, on: Boolean) {
        context.getSharedPreferences("maarse", Context.MODE_PRIVATE).edit().putBoolean("showTraffic", on).apply()
        shown.value = on
    }

    /** Is there a host to ask? A radio alone over Bluetooth has none. */
    fun available() = Node.hostBase() != null

    private fun get(path: String): okhttp3.Response {
        val base = Node.hostBase() ?: throw Exception("Traffic needs a host: the phone as node, or your home computer.")
        val rb = Request.Builder().url(base.first + path)
        if (base.second.isNotEmpty()) rb.header("Authorization", "Bearer " + base.second)
        val resp = http.newCall(rb.build()).execute()
        if (!resp.isSuccessful) { val t = resp.body?.string() ?: ""; resp.close(); throw Exception(t.ifBlank { resp.message }) }
        return resp
    }

    private fun json(path: String): JSONObject = get(path).use { JSONObject(it.body?.string() ?: "{}") }

    /** One round: new events and the tables. Call off the main thread, one round at a time. */
    @Synchronized
    fun poll() {
        try {
            val got = ArrayList<JSONObject>()
            for (round in 0 until 4) {
                var r = json("/api/debug/events?since=$since")
                // The host restarted: its numbers start again from 1.
                if (r.optLong("next") < since) {
                    got += JSONObject().put("kind", "log").put("text", "----- host restarted -----").put("wall", System.currentTimeMillis())
                    since = 0
                    lastSeq = 0
                    r = json("/api/debug/events?since=0")
                }
                val arr = r.optJSONArray("events") ?: JSONArray()
                for (i in 0 until arr.length()) {
                    val e = arr.getJSONObject(i)
                    val seq = e.optLong("seq")
                    if (seq > lastSeq) { got += e; lastSeq = seq }
                }
                since = r.optLong("next")
                if (arr.length() < 1500) break
            }
            if (got.isNotEmpty()) events.value = (events.value + got).takeLast(KEEP)
            snapshot.value = json("/api/debug/snapshot")
            error.value = ""
            pending.value?.let { m -> resolve(m)?.let { journey.value = it; pending.value = null } }
        } catch (e: Exception) {
            error.value = "Host not reachable: " + (e.message ?: e.javaClass.simpleName)
        }
    }

    fun clear() { events.value = emptyList() }

    /** A message's journey: a direct message by its message ID; a channel message by its channel and time. */
    fun resolve(m: Msg): String? {
        if (m.msgId != 0L) return hex(m.msgId)
        val dest = m.conv.removePrefix("ch:")
        return events.value.filter { it.optString("kind") == "send" && it.optString("dest") == dest && kotlin.math.abs(it.optLong("wall") - m.ts) < 30_000 }
            .minByOrNull { kotlin.math.abs(it.optLong("wall") - m.ts) }?.optString("pid")?.ifEmpty { null }
    }

    fun open(m: Msg) {
        val id = resolve(m)
        if (id != null) { journey.value = id; pending.value = null } else { journey.value = null; pending.value = m }
    }

    fun hex(id: Long): String = java.lang.Long.toHexString(id).padStart(16, '0')

    /** The events of one message's journey: its own, and the route search and DHT lookup for its recipient meanwhile. */
    fun journeyEvents(id: String): List<JSONObject> {
        val all = events.value
        val own = all.filter { it.optString("msg") == id || it.optString("pid") == id }
        val send = own.firstOrNull { it.optString("kind") == "send" } ?: return own
        val dest = send.optString("dest")
        val t0 = send.optLong("wall") - 1000
        val end = (own.firstOrNull { it.optString("kind") == "ack" }?.optLong("wall") ?: (send.optLong("wall") + 120_000)) + 2000
        fun inTime(e: JSONObject) = e.optLong("wall") in t0..end
        val searches = all.filter { it.optString("kind") == "router" && it.optString("action") == "route search" && it.optString("dest") == dest && inTime(it) }
            .map { it.optString("pid") }.toSet()
        return all.filter { e ->
            e.optString("msg") == id || e.optString("pid") == id || (inTime(e) && (
                (e.optString("pid").isNotEmpty() && e.optString("pid") in searches) ||
                    (e.optString("kind") == "dht" && e.optString("target") == dest) ||
                    (e.optString("kind") == "router" && e.optString("action").contains("route") && e.optString("dest") == dest)))
        }
    }

    /** Saves everything the host kept to a file and offers to share it. Call off the main thread; returns an error or null. */
    fun saveLog(context: Context): String? = try {
        val bytes = get("/api/debug/log").use { it.body?.bytes() ?: ByteArray(0) }
        val dir = File(context.filesDir, "attachments").apply { mkdirs() }
        val f = File(dir, "maarse-traffic.jsonl")
        f.writeBytes(bytes)
        val uri = androidx.core.content.FileProvider.getUriForFile(context, context.packageName + ".files", f)
        val send = Intent(Intent.ACTION_SEND).setType("application/x-ndjson").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(send, tr("Save or share the traffic log")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        null
    } catch (e: Exception) {
        "Could not save the log: " + (e.message ?: e.javaClass.simpleName)
    }
}
