package dk.maarse.app.ui

import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dk.maarse.app.Firmware
import dk.maarse.app.Node
import dk.maarse.app.tr
import kotlinx.coroutines.delay
import org.json.JSONObject

private fun list(d: JSONObject?, key: String): List<JSONObject> = d?.optJSONArray(key).let { a -> (0 until (a?.length() ?: 0)).map { a!!.getJSONObject(it) } }

private fun kindName(kind: String) = when (kind) { "usb-modem" -> "USB"; "wifi-modem" -> "Wi-Fi"; "ble-modem" -> "Bluetooth"; else -> kind }

private val WHY = mapOf(
    "not_admin" to "You are not allowed to update this repeater.",
    "no_answer" to "The repeater did not answer. Move closer to it.",
    "budget" to "Your radio has sent as much as it may this hour. Try again later.",
    "board" to "This radio cannot be updated this way.",
    "sender" to "Your own radio stopped answering. Check that it is connected.",
    "sender_old" to "Your own radio needs an update first.",
    "up_to_date" to "It already has the newest version.",
    "went_back" to "The new version did not start properly.",
    "stopped" to "You stopped the update.",
    "download" to "The new version could not be downloaded. Check your internet connection.",
)

/** Why a check stopped: title and the one thing to do. */
private val PROBLEMS = mapOf(
    "no_radio" to ("Connect your own radio" to "Plug it in with a cable, or connect it with Bluetooth."),
    "old_radio" to ("Your radio needs an update first" to "Go back and choose “Update my radio”."),
    "silent" to ("Your radio does not answer" to "Unplug it and plug it in again."),
    "cable" to ("This radio needs a cable once" to "Update it once with the web flasher."),
    "no_answer" to ("The repeater did not answer" to "Move closer to it."),
    "not_admin" to ("You may not update this repeater" to "Ask its owner to add your address as administrator."),
    "board" to ("This repeater cannot be updated this way" to "Update it once with a cable."),
    "download" to ("The new version could not be downloaded" to "Check your internet connection."),
)

/**
 * Firmware, guided: update my radio, or a repeater near me. Same steps and wording as the web
 * client (`fwFlowBuild` in index.html). The person sees one thing per screen; versions, files and
 * everything technical live under "Advanced" at the bottom.
 */
@Composable
fun FirmwareSection() {
    val data by Firmware.data.collectAsState()
    val flow by Firmware.flow.collectAsState()
    val message by Firmware.message.collectAsState()

    if (!Firmware.available()) {
        Hint("Updating needs the Må:rse program on a computer or a phone, with your radio connected to it.")
        return
    }
    val running = data?.optJSONObject("job")?.optString("state") == "running"
    LaunchedEffect(running) {
        while (true) {
            Firmware.refresh()
            delay(if (running) 1_500 else if (Firmware.connecting(Firmware.data.value)) 2_000 else 8_000)
        }
    }
    LaunchedEffect(data) { data?.let { Firmware.follow(it) } }
    val d = data
    if (d == null) {
        Hint(message.ifBlank { "Loading…" })
        return
    }
    val f = flow
    if (f == null) {
        Home(d)
        Advanced(d)
    } else FlowScreen(f, d)
}

@Composable
private fun Choice(title: String, status: String, chosen: Boolean? = null, onClick: () -> Unit) {
    Surface(
        onClick = onClick, shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.5.dp, if (chosen == true) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).heightIn(min = 72.dp),
    ) {
        Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Text(status, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (chosen != null) RadioButton(selected = chosen, onClick = null)
        }
    }
}

@Composable
private fun Home(d: JSONObject) {
    val own by Firmware.own.collectAsState()
    val devices = list(d, "devices")
    val connecting = Firmware.connecting(d)
    if (devices.isNotEmpty()) {
        val newer = if (own) "local_newer" else "github_newer"
        val status = when {
            connecting -> "Connecting to your radio…"
            devices.any { it.optBoolean("trial") } -> "A new version is being tried out"
            devices.any { !it.isNull(newer) && it.optString(newer).isNotBlank() } -> "A new version is ready"
            devices.all { it.optInt("board") != 0 && it.optInt("state") != 255 } && (d.optJSONObject("github")?.optLong("checked_at") ?: 0) > 0 -> "Up to date"
            else -> "Check for a new version"
        }
        Choice("Update my radio", status) { Firmware.begin(false) }
    }
    Choice("Update a repeater", if (Firmware.senders(d).isNotEmpty()) "A repeater near you" else if (connecting) "Connecting to your radio…" else "Connect your own radio first") { Firmware.begin(true) }
}

@Composable
private fun Title(title: String, sub: String? = null) {
    Text(title, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
    if (sub != null) Line(sub)
}

@Composable
private fun Line(text: String) {
    Text(text, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
}

/** Back (or nothing) and the one primary button. */
@Composable
private fun Buttons(primary: String, onPrimary: () -> Unit, back: String? = "Back", enabled: Boolean = true, onBack: () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        if (back != null) OutlinedButton(onClick = onBack, modifier = Modifier.heightIn(min = 52.dp)) { Text(back) }
        Button(onClick = onPrimary, enabled = enabled, modifier = Modifier.weight(1f).heightIn(min = 52.dp)) { Text(primary) }
    }
}

@Composable
private fun Quiet(text: String, onClick: () -> Unit) {
    TextButton(onClick = onClick, modifier = Modifier.padding(horizontal = 8.dp).heightIn(min = 48.dp)) { Text(text) }
}

@Composable
private fun Dots(at: Int, count: Int) {
    val label = tr("Step {0} of {1}", at + 1, count)
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).semantics { contentDescription = label }, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        repeat(count) { i ->
            Surface(Modifier.weight(1f).height(4.dp), RoundedCornerShape(2.dp), if (i <= at) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant) {}
        }
    }
}

@Composable
private fun FlowScreen(f: Firmware.Flow, d: JSONObject) {
    val rep = f.repeater
    val order = if (rep) listOf(Firmware.Step.WHICH, Firmware.Step.CHECK, Firmware.Step.READY, Firmware.Step.PROGRESS, Firmware.Step.RESULT)
    else listOf(Firmware.Step.CHECK, Firmware.Step.READY, Firmware.Step.PROGRESS, Firmware.Step.RESULT)
    val at = order.indexOf(if (f.step == Firmware.Step.CHECKED || (f.step == Firmware.Step.WHICH && !rep)) Firmware.Step.CHECK else f.step)
    if (at >= 0) Dots(at, order.size)
    val toStart = { if (rep) Firmware.go(Firmware.Step.WHICH) else Firmware.home() }
    // While the update runs, Back leaves the page; the update goes on and is shown again on return.
    BackHandler(enabled = f.step != Firmware.Step.PROGRESS) {
        when (f.step) {
            Firmware.Step.CHECK, Firmware.Step.CHECKED -> toStart()
            Firmware.Step.READY -> Firmware.go(Firmware.Step.CHECKED)
            else -> Firmware.home()
        }
    }
    val keep = if (rep) "Keep Må:rse open and do not move your radio." else "Keep Må:rse open and do not unplug your radio."
    when (f.step) {
        Firmware.Step.WHICH -> if (rep) WhichRepeater(f) else {
            Title("Which radio?")
            for (dev in list(d, "devices")) Choice(Firmware.PRODUCTS[dev.optString("board_name")] ?: "Radio", kindName(dev.optString("kind")), f.id == dev.optInt("id")) { Firmware.choose(id = dev.optInt("id")) }
            Buttons("Continue", { Firmware.runCheck() }) { Firmware.home() }
        }
        Firmware.Step.CHECK -> {
            Title(if (rep) "Checking the repeater…" else "Checking your radio…")
            for ((i, name) in listOf("Your radio", if (rep) "The repeater" else null, "The new version").withIndex()) {
                if (name == null) continue
                Row(Modifier.padding(horizontal = 16.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
                        if (i < f.at) Text("✓", color = MaterialTheme.colorScheme.primary) else if (i == f.at) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    }
                    Text(name, style = MaterialTheme.typography.bodyLarge, color = if (i > f.at) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
                }
            }
            OutlinedButton(onClick = { toStart() }, modifier = Modifier.padding(16.dp).heightIn(min = 52.dp)) { Text("Back") }
        }
        Firmware.Step.CHECKED -> when (f.outcome) {
            "new" -> {
                Title("New version available", f.name + ": " + tr("version {0} → {1}", f.from, f.to))
                Buttons("Continue", { Firmware.go(Firmware.Step.READY) }) { toStart() }
            }
            "current" -> {
                Title("Already up to date", if (rep) "The repeater has the newest version." else "Your radio has the newest version.")
                Buttons("Done", { Firmware.home() }) { toStart() }
            }
            else -> {
                val p = PROBLEMS[f.outcome] ?: PROBLEMS.getValue("download")
                Title(p.first, p.second)
                if (f.outcome == "not_admin") SelectionContainer { Line(Node.me.value?.addr ?: "") }
                Buttons("Try again", { Firmware.runCheck() }) { toStart() }
            }
        }
        Firmware.Step.READY -> {
            Title("Ready")
            val lines = if (rep) listOf("Stand within about 20 metres of the repeater, with a clear view of it if you can.", "It takes a few minutes.", "The repeater is offline while it updates.", keep)
            else listOf("It takes a few minutes.", "Your radio is offline while it updates.", keep)
            for (line in lines) Line(line)
            if (rep) {
                Title("Send speed", if (f.failedFast) "The fast speed failed last time. Choose Slower." else null)
                Choice("Fast", if (f.failedFast) "Failed last time" else "Recommended", !f.slow) { Firmware.speed(false) }
                Choice("Slower", if (f.failedFast) "Recommended now" else "Copes better with a weak signal", f.slow) { Firmware.speed(true) }
            }
            Buttons("Start update", { Firmware.start() }) { Firmware.go(Firmware.Step.CHECKED) }
        }
        Firmware.Step.PROGRESS -> {
            Title(if (rep) "Updating the repeater" else "Updating your radio")
            val j = d.optJSONObject("job")?.takeIf { it.optLong("started") == f.job }
            val sent = j?.optLong("sent") ?: 0L
            val total = j?.optLong("total") ?: 0L
            LinearProgressIndicator(progress = { if (total > 0) sent.toFloat() / total else 0f }, modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp).height(18.dp))
            Line(timeLeft(f, sent, total))
            Line(keep)
            // Once everything is sent, stopping would only make the radio go back.
            if (j != null && (total == 0L || sent < total)) Quiet("Stop") { Firmware.stop() }
        }
        Firmware.Step.RESULT -> {
            val title = when {
                f.ok -> if (rep) "The repeater is updated" else "Your radio is updated"
                f.unsure -> "We could not confirm the update"
                rep -> "Nothing was changed, the repeater works as before"
                else -> "Nothing was changed, your radio works as before"
            }
            Text(if (f.ok) "✓" else "!", style = MaterialTheme.typography.displayMedium, color = if (f.ok) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = 16.dp))
            Title(title, if (f.ok) null else if (f.unsure) "Wait a few minutes, then try again to check." else WHY[f.reason] ?: "Something went wrong along the way.")
            if (!f.ok && f.failedFast && !f.slow) Line("Try again and choose the slower speed. What was already sent is kept.")
            if (f.ok) Buttons("Done", { Firmware.home() }, back = null)
            else Buttons("Try again", { if (rep && f.node.isEmpty()) Firmware.begin(true) else Firmware.runCheck() }, back = "Done") { Firmware.home() }
        }
        Firmware.Step.TRIAL -> {
            val dev = list(d, "devices").firstOrNull { it.optInt("id") == f.id }
            if (dev == null || !dev.optBoolean("trial")) {
                Title("Your radio is ready")
                Buttons("Done", { Firmware.home() }, back = null)
            } else {
                Title("A new version is being tried out", tr("{0} minutes left. Keep it if your radio works as it should.", maxOf(1, (dev.optInt("trial_left") + 59) / 60)))
                Buttons("Keep this version", { Firmware.confirm(f.id, true); Firmware.home() }) { Firmware.home() }
                // The radio refuses "go back" over Wi-Fi; a restart takes it back instead.
                if (dev.optString("kind") == "wifi-modem") Line("To go back, restart the radio.")
                else Quiet("Go back to the old version") { Firmware.confirm(f.id, false); Firmware.home() }
            }
        }
    }
}

private fun timeLeft(f: Firmware.Flow, sent: Long, total: Long): String {
    if (sent == 0L) return tr("Getting ready…")
    if (sent >= total) return tr("Almost done. Restarting…")
    val secs = (System.currentTimeMillis() - f.p0At) / 1000.0
    val rate = if (f.p0At > 0 && secs > 0) (sent - f.p0Sent) / secs else 0.0
    if (rate <= 0) return tr("This takes a few minutes.")
    val mins = maxOf(1, kotlin.math.ceil((total - sent) / rate / 60).toInt())
    return if (mins == 1) tr("About 1 minute left") else tr("About {0} minutes left", mins)
}

@Composable
private fun WhichRepeater(f: Firmware.Flow) {
    val nodes by Node.nodes.collectAsState()
    val neighbors by Node.neighbors.collectAsState()
    val hits by Firmware.hits.collectAsState()
    fun snr(addr: String) = hits[addr] ?: neighbors.firstOrNull { addr.startsWith(it.prefix) }?.snr
    Title("Which repeater?")
    val known = nodes.values.filter { kindOf(it) == NodeKind.REPEATER }.map { it.addr }
    val repeaters = (known + hits.keys).distinct().filter { a -> nodes[a]?.let { kindOf(it) != NodeKind.PERSON } ?: true }
        .sortedWith(compareByDescending<String> { snr(it) ?: -1000 }.thenBy { Node.label(it).lowercase() })
    if (repeaters.isEmpty()) Line("No repeater has been heard yet. Move closer to the repeater and wait a minute.")
    // The update needs a repeater close by: the others wait behind a link, so "Continue" stays near.
    var all by rememberSaveable { mutableStateOf(false) }
    val near = repeaters.filter { snr(it) != null || f.node == it }
    val shown = if (all || near.isEmpty()) repeaters else near
    for (r in shown) {
        val s = snr(r)
        val heard = if (s == null) "Not heard directly. Move closer to it." else if (s >= 0) "Heard well" else if (s >= -7) "Heard fairly well" else "Heard weakly"
        Choice(Node.label(r), heard, f.node == r) { Firmware.choose(node = r) }
    }
    if (shown.size < repeaters.size) Quiet("Show repeaters further away") { all = true }
    Buttons("Continue", { Firmware.runCheck() }, enabled = f.node.isNotEmpty()) { Firmware.home() }
}

/** Everything technical, collapsed: own files, the release, versions. */
@Composable
private fun Advanced(d: JSONObject) {
    var open by rememberSaveable { mutableStateOf(false) }
    val own by Firmware.own.collectAsState()
    val busy by Firmware.busy.collectAsState()
    val message by Firmware.message.collectAsState()
    val ctx = LocalContext.current
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { files ->
        for (u in files) {
            val name = ctx.contentResolver.query(u, null, null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(c.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)) else null
            } ?: "firmware.bin"
            Firmware.uploadOwn(ctx, u, name)
        }
    }
    Quiet(tr("Advanced") + if (open) "  ▴" else "  ▾") { open = !open }
    if (!open) return
    if (message.isNotBlank()) Hint(message)
    val local = list(d, "local")
    if (local.isNotEmpty()) {
        Row(Modifier.padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Checkbox(checked = own, onCheckedChange = { Firmware.own.value = it })
            Text("Use my own file instead of the latest release")
        }
        Hint(tr("Your own files: {0}", local.joinToString(", ") { (Firmware.PRODUCTS[it.optString("name")] ?: it.optString("name")) + " " + it.optString("version_text") + if (it.optBoolean("image")) "" else " " + tr("(image missing)") }))
    }
    for (x in list(d, "devices")) {
        val name = x.optString("name").takeUnless { it.startsWith("modem ") } ?: ""
        Hint(listOf(x.optString("board_name").let { Firmware.PRODUCTS[it] ?: it }.ifBlank { tr("Radio") }, name, x.optString("current_text")).filter { it.isNotBlank() }.joinToString(" · "))
    }
    val have = list(d.optJSONObject("github"), "boards").joinToString(", ") { (Firmware.PRODUCTS[it.optString("name")] ?: it.optString("name")) + " " + it.optString("version_text") }
    Hint(tr("Latest release on GitHub: {0}", have.ifBlank { tr("nothing found yet") }))
    // Before the host has been asked, the phone's own copy is what there is.
    val offline = list(d.optJSONObject("github"), "boards").filter { it.optBoolean("image") }
        .joinToString(", ") { (Firmware.PRODUCTS[it.optString("name")] ?: it.optString("name")) + " " + it.optString("version_text") }
        .ifBlank { Firmware.keptNames() }
    if (offline.isNotBlank()) Hint(tr("Ready without internet: {0}", offline))
    Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton(enabled = !busy, onClick = { Firmware.check() }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Check for a new release") }
        OutlinedButton(onClick = { pick.launch(arrayOf("*/*")) }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Use my own build") }
    }
    Hint("Pick both the .manifest and the .bin file of your own build. The radio only installs firmware signed with the Må:rse release key, for its own board, and newer than what it runs; if the new firmware does not start, it goes back to the old one.")
    d.optJSONObject("job")?.let { Hint(tr("Last update:") + " " + tr(it.optString("text"))) }
}
