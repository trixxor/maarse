package dk.maarse.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Text as RawText
import dk.maarse.app.Node
import dk.maarse.app.Traffic
import dk.maarse.app.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private val KINDS = mapOf(
    "rx" to "In", "tx" to "Out", "send" to "Sent by me", "ack" to "Acknowledged", "remote" to "Remote radio", "outcome" to "Result",
    "router" to "Router", "dht" to "DHT", "log" to "Log", "modem" to "Radio counters", "mail" to "Post office", "admin" to "Admin", "meshcore" to "MeshCore",
)
private val FILTERS = listOf("all" to "Everything", "packets" to "Packets in and out", "mine" to "My messages", "search" to "Route searches and DHT", "router" to "Router decisions", "log" to "Log")

private fun kindColor(k: String) = when (k) {
    "rx" -> Color(0xFF3B82F6); "tx" -> Color(0xFFF59E0B); "send", "ack" -> Color(0xFF10B981); "dht" -> Color(0xFF8B5CF6)
    "remote" -> Color(0xFFEC4899); else -> Color(0xFF64748B)
}

private fun ms(v: Long) = if (v < 1000) "$v ms" else String.format(Locale.ROOT, if (v < 10_000) "%.1f s" else "%.0f s", v / 1000.0)
/** A name for an address: a channel we are in by its name, else the contact's name (never translated). */
private fun who(h: String): String {
    if (h.isEmpty()) return ""
    val a = h.lowercase()
    return Node.channels.value[a]?.let { "#$it" } ?: Node.label(a)
}
private fun JSONObject.s(k: String) = if (has(k) && !isNull(k)) optString(k) else ""
private fun JSONObject.l(k: String): Long? = if (has(k) && !isNull(k)) optLong(k) else null

/** An acknowledgement or a route reply is addressed to a one-time token, not to a node. */
private fun dest(e: JSONObject) = if (e.s("ptype") in setOf("Ack", "PathResponse")) "token " + e.s("dest").take(4) else who(e.s("dest"))

/** The main line of an event, in plain words (the web client says the same). The host's phrases are translated
 * one by one; names, links, packet types and IDs are not. Shown with RawText. */
private fun eventText(e: JSONObject): String = when (e.s("kind")) {
    "rx" -> "${e.s("ptype")} · ${tr(if (e.optInt("hops") == 1) "1 hop" else "{0} hops", e.optInt("hops"))}${if (e.optBoolean("flood")) " · " + tr("flood") else ""} · ${dest(e)}"
    "tx" -> {
        val links = e.optJSONArray("links")
        "${e.s("ptype")} · " + if (links == null || links.length() == 0) tr("on no link") else (0 until links.length()).joinToString(", ") { links.getString(it) }
    }
    "send" -> if (e.s("channel").isNotEmpty()) "#" + e.s("channel") else "${tr(e.s("what"))} → ${e.s("name").ifEmpty { who(e.s("dest")) }}"
    "ack" -> tr(e.s("what").ifEmpty { "message" }) + (e.l("after_ms")?.let { " · " + ms(it) } ?: "")
    "remote" -> if (e.s("state") == "reply") "${e.s("op").ifEmpty { "command" }} ← ${who(e.s("from"))}" + (e.l("after_ms")?.let { " · " + ms(it) } ?: "")
        else "${e.s("op")} → ${who(e.s("dest"))}"
    "outcome" -> "${e.s("ptype")}: ${tr(e.s("outcome"))}"
    "router" -> tr(e.s("action")) + (if (e.s("dest").isNotEmpty()) " · " + who(e.s("dest")) else "") + (e.l("delay_ms")?.let { " · " + ms(it) } ?: "")
    "dht" -> tr(e.s("op")) + (if (e.s("target").isNotEmpty()) " · " + who(e.s("target")) else "") + (if (e.s("found").isNotEmpty()) " → " + e.s("found") else "") +
        (e.l("after_ms")?.let { " · " + ms(it) } ?: "")
    "modem" -> "${e.s("link")}: " + tr("{0} counters", e.s("stats"))
    "log" -> e.s("text")
    else -> e.s("op").ifEmpty { e.s("action").ifEmpty { e.s("text") } }
}

private fun eventLink(e: JSONObject) = when (e.s("kind")) { "rx", "ack", "remote", "router" -> e.s("link"); else -> "" }

private fun matches(e: JSONObject, f: String, q: String): Boolean {
    val k = e.s("kind")
    var ok = when (f) {
        "packets" -> k in setOf("rx", "tx", "outcome")
        "mine" -> k in setOf("send", "ack", "remote") || (k == "tx" && e.optBoolean("own")) || (k == "router" && e.s("action") == "route search")
        "search" -> k == "dht" || (k == "router" && e.s("action").contains("route"))
        "router" -> k == "router" || k == "outcome"
        "log" -> k == "log"
        else -> true
    }
    if (ok && f != "all" && k == "modem") ok = false
    if (ok && q.isNotBlank()) ok = e.toString().contains(q, ignoreCase = true) || eventText(e).contains(q, ignoreCase = true)
    return ok
}

/** Settings > Traffic and debugging. */
@Composable
fun TrafficPage() {
    val ctx = LocalContext.current
    val shown by Traffic.shown.collectAsState()
    val events by Traffic.events.collectAsState()
    val snap by Traffic.snapshot.collectAsState()
    val err by Traffic.error.collectAsState()
    val journey by Traffic.journey.collectAsState()
    val pending by Traffic.pending.collectAsState()
    var tab by rememberSaveable { mutableStateOf("live") }
    var filter by rememberSaveable { mutableStateOf("all") }
    var query by rememberSaveable { mutableStateOf("") }
    var paused by remember { mutableStateOf(false) }
    var open by remember { mutableStateOf<Long?>(null) }
    var saveMsg by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()

    LaunchedEffect(shown, paused) {
        while (shown && !paused) {
            withContext(Dispatchers.IO) { Traffic.poll() }
            delay(2000)
        }
    }

    Group {
        SwitchRow("Show traffic", "Every packet in and out, which link it used, and why", shown, last = true) { Traffic.setShown(ctx, it) }
    }
    Hint("This host always records the traffic: every packet sent and received, which link it used and the reason for that choice, route searches, DHT lookups and what it is waiting for. It keeps no message text. This switch only shows it, here and as \"Show the route\" when you press and hold one of your own messages.")
    if (!shown) return
    if (!Traffic.available()) { Hint("Traffic needs a host: the phone as node, or your home computer."); return }
    if (err.isNotEmpty()) Text(err, Modifier.padding(horizontal = 16.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)

    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((k, l) in listOf("live" to "Live", "links" to "Links and contacts", "waiting" to "Waiting for")) FilterChip(tab == k, { tab = k }, label = { Text(l) })
        FilterChip(false, {
            scope.launch { saveMsg = withContext(Dispatchers.IO) { Traffic.saveLog(ctx) } ?: "" }
        }, label = { Text("Save log") })
    }
    if (saveMsg.isNotEmpty()) Hint(saveMsg)

    when (tab) {
        "links" -> LinksAndContacts(snap)
        "waiting" -> Waiting(snap)
        else -> {
            journey?.let { Journey(it) }
            if (journey == null && pending != null) Hint("Looking for this message in the recent traffic …")
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, l) in FILTERS) FilterChip(filter == k, { filter = k }, label = { Text(l) })
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(query, { query = it }, Modifier.weight(1f), singleLine = true, placeholder = { Text("Search (name, link, type, packet ID)") })
            }
            Row(Modifier.padding(horizontal = 8.dp)) {
                TextButton({ paused = !paused }) { Text(if (paused) "Resume" else "Pause") }
                TextButton({ Traffic.clear(); open = null }) { Text("Clear view") }
            }
            val shownEvents = events.filter { matches(it, filter, query) }
            Hint(tr("{0} of {1} events, newest first", shownEvents.size, events.size) + if (paused) " · " + tr("paused") else "")
            Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                for (e in shownEvents.takeLast(200).asReversed()) {
                    val seq = e.optLong("seq", -1)
                    EventRow(e, open == seq, onClick = { open = if (open == seq) null else seq })
                }
            }
        }
    }
}

@Composable
private fun EventRow(e: JSONObject, open: Boolean, onClick: () -> Unit, time: String? = null) {
    val k = e.s("kind")
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = if (open) 0.8f else 0.35f)).clickable(onClick = onClick)) {
        Box(Modifier.width(3.dp).height(48.dp).background(kindColor(k)))
        Column(Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val wall = e.optLong("wall")
                RawText(time ?: if (wall > 0) SimpleDateFormat("HH:mm:ss.SSS", Locale.getDefault()).format(Date(wall)) else "",
                    style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(KINDS[k] ?: k, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                val link = eventLink(e)
                if (link.isNotEmpty()) RawText(link, style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            RawText(eventText(e), style = MaterialTheme.typography.bodySmall)
            if (k == "rx" && e.has("snr") && !e.isNull("snr")) Text("SNR ${e.optInt("snr")} dB", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (e.s("why").isNotEmpty()) Text(e.s("why"), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            val skipped = e.optJSONArray("skipped")
            if (k == "tx" && skipped != null && skipped.length() > 0) {
                Text(tr("Left out:") + " " + (0 until skipped.length()).joinToString("; ") { val s = skipped.getJSONObject(it); "${s.optString("link")} (${tr(s.optString("why"))})" },
                    style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (open) {
                val id = e.s("msg").ifEmpty { e.s("pid") }
                if (id.isNotEmpty()) TextButton({ Traffic.journey.value = id }) { Text("Show the journey") }
                RawText(e.toString(1), style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace)
            }
        }
    }
}

@Composable
private fun Journey(id: String) {
    val events by Traffic.events.collectAsState()
    val list = remember(events, id) { Traffic.journeyEvents(id) }
    GroupTitle("Journey of one message")
    Card2 {
        RawText(id, style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (list.isEmpty()) {
            Text("Not in the recent traffic. This page keeps the latest 3000 events; Save log has everything the host kept.", style = MaterialTheme.typography.bodySmall)
        } else {
            val send = list.firstOrNull { it.s("kind") == "send" }
            val ack = list.firstOrNull { it.s("kind") == "ack" }
            send?.optJSONObject("reach")?.optString("summary")?.takeIf { it.isNotEmpty() }?.let { Text(tr("When it was sent:") + " " + tr(it), style = MaterialTheme.typography.bodySmall) }
            Text(
                when {
                    ack != null -> tr("Acknowledged after {0}", ms(ack.optLong("after_ms"))) + (ack.s("link").takeIf { it.isNotEmpty() }?.let { " · $it" } ?: "")
                    send?.s("what")?.contains("channel") == true -> tr("A channel message is not acknowledged: it is passed on by every repeater that hears it.")
                    else -> tr("No acknowledgement in the recent traffic (yet).")
                },
                style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold,
            )
        }
        TextButton({ Traffic.journey.value = null }) { Text("Close") }
    }
    if (list.isNotEmpty()) {
        val t0 = list.first().optLong("wall")
        Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            for (e in list) EventRow(e, false, onClick = {}, time = "+" + ms((e.optLong("wall") - t0).coerceAtLeast(0)))
        }
    }
}

@Composable
private fun LinksAndContacts(snap: JSONObject?) {
    var q by rememberSaveable { mutableStateOf("") }
    Card2(Modifier.padding(top = 4.dp)) {
        Text("How Må:rse chooses the way: a packet goes out on every link at the same time (radio and internet), unless the route to the recipient is known. Then it goes only on the link of the next hop. A route search goes out on every link at once, and the DHT is asked at the same time; the first answer decides the route.",
            style = MaterialTheme.typography.bodySmall)
        Text("Every line in Live has the reason for its choice.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    GroupTitle("Links now")
    val links = snap?.optJSONArray("links")
    if (snap == null) { Hint("Fetching …"); return }
    if (links == null || links.length() == 0) Hint("No link is up: nothing can be sent.")
    else Card2 {
        for (i in 0 until links.length()) {
            val l = links.getJSONObject(i)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                RawText(l.optString("name"), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                Text(l.optString("kind"), style = MaterialTheme.typography.bodySmall)
                Text(tr("in {0} · out {1}", l.optLong("rx_packets"), l.optLong("tx_packets")), style = MaterialTheme.typography.labelSmall)
            }
        }
    }
    GroupTitle("How each contact is reached")
    OutlinedTextField(q, { q = it }, Modifier.fillMaxWidth().padding(horizontal = 12.dp), singleLine = true, placeholder = { Text("Filter") })
    val arr = snap.optJSONArray("contacts")
    val contacts = (0 until (arr?.length() ?: 0)).map { arr!!.getJSONObject(it) }
    fun rank(c: JSONObject): Int { val r = c.optJSONObject("reach") ?: return 3; return if (!r.isNull("route")) 0 else if (!r.isNull("heard")) 1 else if (!r.isNull("dht")) 2 else 3 }
    val shown = contacts.filter { c -> q.isBlank() || c.optString("name").contains(q, true) || c.optString("addr").contains(q, true) || Node.label(c.optString("addr")).contains(q, true) }
        .sortedWith(compareBy<JSONObject> { rank(it) }.thenBy { it.optString("name") }).take(300)
    if (shown.isEmpty()) Hint("No contacts yet.")
    Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        for (c in shown) Column {
            RawText(c.optString("name").ifEmpty { Node.label(c.optString("addr")) }, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text(c.optJSONObject("reach")?.optString("summary") ?: "", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    val total = snap.optInt("contacts_total")
    if (total > contacts.size) Hint(tr("Showing {0} of {1} contacts.", contacts.size, total))
}

@Composable
private fun Waiting(snap: JSONObject?) {
    val w = snap?.optJSONObject("waiting")
    if (w == null) { Hint("Fetching …"); return }
    fun list(k: String) = w.optJSONArray(k)?.let { a -> (0 until a.length()).map { a.getJSONObject(it) } } ?: emptyList()
    GroupTitle("Messages and route searches")
    val router = list("router")
    if (router.isEmpty()) Hint("Nothing is waiting: every message has been acknowledged or given up.")
    else Card2 {
        for (r in router) Column(Modifier.padding(vertical = 2.dp)) {
            Text(r.s("what") + (r.s("kind").takeIf { it.isNotEmpty() }?.let { " (${tr(it)})" } ?: ""), style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            val bits = listOfNotNull(
                r.s("name").ifEmpty { who(r.s("dest")) },
                r.l("for_s")?.let { tr("for {0} s", it) },
                r.l("retry_in_s")?.let { tr("next try in {0} s", it) },
                r.l("tries")?.let { tr("tries: {0}", it) },
            )
            Text(bits.joinToString(" · "), style = MaterialTheme.typography.bodySmall)
            if (r.s("msg").isNotEmpty()) TextButton({ Traffic.journey.value = r.s("msg") }) { Text("Journey") }
        }
    }
    GroupTitle("DHT lookups on their way")
    val dht = list("dht")
    if (dht.isEmpty()) Hint("None.") else Card2 { for (d in dht) Text(d.s("name").ifEmpty { who(d.s("dest")) } + " · " + tr("for {0} s", d.optLong("for_s")), style = MaterialTheme.typography.bodySmall) }
    GroupTitle("Remote radios: waiting for a reply")
    val remote = list("remote")
    if (remote.isEmpty()) Hint("None.") else Card2 { for (d in remote) Text("${d.s("name").ifEmpty { who(d.s("dest")) }} · ${d.s("op")} · " + tr("for {0} s", d.optLong("for_s")), style = MaterialTheme.typography.bodySmall) }
    GroupTitle("Your radios")
    Hint("What the radio itself counts (asked every 10 seconds): packets waiting in its send queue, airtime used of the allowed share, how often it had to wait because the channel was busy or the airtime budget was used up. The state of each single packet in the radio comes with a later firmware.")
    val radios = list("radios")
    if (radios.isEmpty()) Hint("No radio is attached to this host (or it has not answered yet).")
    else for (r in radios) Card2 {
        RawText(r.s("link"), style = MaterialTheme.typography.bodyMedium, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold)
        fun v(k: String) = r.l(k)?.toString() ?: "–"
        Text(tr("Send queue: {0}", v("tx_queue")), style = MaterialTheme.typography.bodySmall)
        Text(tr("Airtime used: {0}", r.l("duty_used_permille")?.let { String.format(Locale.ROOT, "%.1f %%", it / 10.0) } ?: "–"), style = MaterialTheme.typography.bodySmall)
        Text(tr("Waited because the channel was busy: {0}", v("cad_busy")), style = MaterialTheme.typography.bodySmall)
        Text(tr("Waited for the airtime budget: {0}", v("duty_deferred")), style = MaterialTheme.typography.bodySmall)
        Text(tr("Sent / failed / dropped: {0} / {1} / {2}", v("tx_ok"), v("tx_err"), v("dropped")), style = MaterialTheme.typography.bodySmall)
        Text(tr("Last SNR: {0}", r.l("last_snr")?.let { "$it dB" } ?: "–") + " · " + tr("{0} s old", v("age_s")), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
