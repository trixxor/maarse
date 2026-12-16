@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dk.maarse.app.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.ui.graphics.Color
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text as RawText
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dk.maarse.app.Mapping
import dk.maarse.app.Mode
import dk.maarse.app.Node
import dk.maarse.app.WarDrive
import dk.maarse.app.WarSync
import dk.maarse.app.WarUpload
import dk.maarse.app.tr

/** Board numbers as the radio reports them (`maarse_crypto::ota::board`). */
private fun boardName(id: Int) = when (id) {
    1 -> "XIAO nRF52840"; 2 -> "WisMesh Tag"; 3 -> "Heltec V4"; 4 -> "XIAO ESP32-S3"; else -> tr("Unknown board")
}

/**
 * Start or stop a trip. Every start shows the warning first. [onSetUp] is called when the equipment has not been
 * entered yet.
 */
@Composable
fun WarDriveStartStop(modifier: Modifier = Modifier, details: Boolean = true, onSetUp: () -> Unit) {
    val context = LocalContext.current
    val trip by Mapping.state.collectAsState()
    var warn by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf("") }
    val location = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        if (granted.values.any { it }) warn = true else problem = "War driving needs a position: allow location, or use a radio with GPS."
    }

    fun press() {
        problem = ""
        if (trip.active) Mapping.stop()
        else when (Mapping.ready(context)) {
            Mapping.Start.OK -> warn = true
            Mapping.Start.NO_RADIO -> problem = "War driving needs a radio: connect one, as the node or as the phone node's modem"
            Mapping.Start.NO_SETUP -> onSetUp()
            Mapping.Start.NO_LOCATION -> location.launch(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION))
        }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Button(onClick = ::press, Modifier.fillMaxWidth().heightIn(min = 48.dp),
            colors = if (trip.active) ButtonDefaults.buttonColors(containerColor = Red, contentColor = Color.White) else ButtonDefaults.buttonColors()) {
            Text(if (trip.active) "Stop war driving" else "Start war driving", maxLines = 1)
        }
        if (details && trip.active) Text(tr("{0} points on the map, {1} saved", trip.spots, trip.saved), style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (trip.active && trip.noRadio) Text("The latest scan did not go out: is the radio connected?",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        if (problem.isNotEmpty()) Text(problem, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
    }
    if (warn) AlertDialog(
        onDismissRequest = { warn = false },
        title = { Text("War driving") },
        text = { Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { Text(WarDrive.WARNING); Text("Others see it one hour after it is uploaded.") } },
        confirmButton = {
            TextButton(onClick = {
                warn = false
                if (Mapping.start(context) != Mapping.Start.OK) problem = "War driving could not start"
            }) { Text("Start") }
        },
        dismissButton = { TextButton(onClick = { warn = false }) { Text("Cancel") } },
    )
}

/** Settings > War driving: the equipment, what the radio reports, ping, and start and stop. */
@Composable
fun WarDrivingPage(onFound: () -> Unit = {}) {
    val context = LocalContext.current
    val saved = remember { Node.prefs.equipment }
    var antenna by remember { mutableStateOf(saved?.antenna) }
    var placement by remember { mutableStateOf(saved?.placement) }
    var gain by remember { mutableStateOf(saved?.gainDbi?.toString() ?: "") }
    var note by remember { mutableStateOf(saved?.note ?: "") }
    var message by remember { mutableStateOf(if (saved == null) "Fill in your equipment before the first trip." else "") }
    var scanning by remember { mutableStateOf(Mapping.scanning(context)) }
    var own by remember { mutableStateOf(Mapping.own(context)) }
    val radio by Node.radio.collectAsState()
    val board by Node.board.collectAsState()
    val nodes by Node.nodes.collectAsState()
    val repeaters = nodes.values.count { !it.person && (it.role == 1 || it.role == 3) }

    GroupTitle("Your equipment")
    Card2 {
        Text("Antenna", style = MaterialTheme.typography.labelLarge)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WarDrive.Antenna.entries.forEach { a -> FilterChip(antenna == a, { antenna = a }, { Text(a.label) }) }
        }
        Text("Where it sits", style = MaterialTheme.typography.labelLarge)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WarDrive.Placement.entries.forEach { p -> FilterChip(placement == p, { placement = p }, { Text(p.label) }) }
        }
        OutlinedTextField(gain, { gain = it }, Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            label = { Text("Antenna gain in dBi (empty if you don't know)") })
        OutlinedTextField(note, { note = it.take(WarDrive.NOTE_MAX) }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text("Anything else about it (published)") })
        Button(onClick = {
            val a = antenna
            val p = placement
            val g = gain.trim().replace(',', '.')
            val number = g.toDoubleOrNull()
            message = if (a == null || p == null) "Choose an antenna and where it sits."
            else if (g.isNotEmpty() && (number == null || number !in -10.0..30.0)) "The gain must be a number from -10 to 30, or empty."
            else {
                Node.prefs.equipment = WarDrive.Equipment(null, a, number, p, note.trim())
                "Saved"
            }
        }, Modifier.heightIn(min = 48.dp)) { Text("Save") }
        if (message.isNotEmpty()) Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
    }

    GroupTitle("What the radio reports")
    Card2 {
        val r = radio.takeIf { Node.prefs.mode == Mode.BLE }
        if (Node.prefs.mode == Mode.PHONE) Text("With the phone as node, the radio's settings come with the first scan of a trip. Only answers to scans are counted.",
            color = MaterialTheme.colorScheme.onSurfaceVariant)
        else if (r == null) Text("Nothing yet. Connect the radio to the phone.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        else {
            Text(board?.let(::boardName) ?: tr("Board not reported"))
            Text(tr("{0} MHz · SF{1} · {2} kHz · {3} dBm", "%.3f".format(r.freq / 1e6), r.sf, "%.1f".format(r.bw / 1e3), r.power))
        }
        Text(if (repeaters == 1) tr("1 repeater or anchor known. Only it is counted.") else tr("{0} repeaters and anchors known. Only they are counted.", repeaters), style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
    }

    WarFoundCard(onFound)

    GroupTitle("Trip")
    Card2 {
        SwitchRow("Scan while war driving", "Asks who is in reach every 200 m, at most every 10 seconds, under a passing name; uses a little airtime. Where nothing answers twice in a row, the places are saved as silent (older radios do not answer).", scanning || Node.prefs.mode == Mode.PHONE) {
            scanning = it; Mapping.setScanning(context, it)
        }
        if (own.isNotEmpty()) {
            Text(tr("{0} repeaters of yours are left out.", own.size), style = MaterialTheme.typography.bodySmall)
            OutlinedButton(onClick = { Mapping.clearOwn(context); own = emptySet() }, Modifier.heightIn(min = 48.dp)) { Text("Count them all again") }
        } else Text("A repeater of your own in the car answers every time: leave it out under You > Network > Neighbours and routes > Scan nearby.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        WarDriveStartStop(onSetUp = { message = "Fill in your equipment before the first trip." })
        val last by Mapping.state.collectAsState()
        OutlinedButton(onClick = {
            val name = Mapping.save(context)
            message = if (name != null) tr("Saved in Downloads: {0}", name) else "Nothing to save yet"
        }, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = last.saved > 0 || Mapping.store(context).all().isNotEmpty()) {
            Text("Save war driving report", maxLines = 1)
        }
    }
    WarSharing()
}

/** The upload, the nickname, the top list and deleting one's data. */
@Composable
private fun WarSharing() {
    val context = LocalContext.current
    val upload by WarSync.state.collectAsState()
    var nickname by remember { mutableStateOf(WarSync.account(context).nickname ?: "") }
    var server by remember { mutableStateOf(WarSync.server(context)) }
    var message by remember { mutableStateOf("") }
    var top by remember { mutableStateOf<List<Pair<String, Int>>?>(null) }
    var deleting by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { WarSync.due(context) }

    fun done(problem: WarUpload.Problem?, ok: String) { message = problem?.text ?: ok }

    GroupTitle("Sharing")
    Card2 {
        Text("Others see your points one hour after they are uploaded.", style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(tr("{0} points waiting to be uploaded, {1} uploaded since the app started", upload.waiting, upload.sent))
        if (upload.refused.isNotEmpty()) Text(tr("Refused by the server: {0}", upload.refused.entries.joinToString { "${it.key} ${it.value}" }),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        upload.problem?.let { Text(it.text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        OutlinedButton({ WarSync.due(context, now = true) }, Modifier.fillMaxWidth().heightIn(min = 48.dp), enabled = upload.waiting > 0 && !upload.busy) {
            Text("Upload now", maxLines = 1)
        }
        OutlinedTextField(nickname, { nickname = it.take(20) }, Modifier.fillMaxWidth(), singleLine = true,
            label = { Text("Nickname for the top list (empty: anonymous)") })
        OutlinedTextField(server, { server = it }, Modifier.fillMaxWidth(), singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), label = { Text("War driving server") })
        Button({
            WarSync.setServer(context, server)
            server = WarSync.server(context)
            WarSync.rename(context, nickname.trim().ifEmpty { null }) { done(it, "Saved") }
        }, Modifier.heightIn(min = 48.dp)) { Text("Save") }
        WarSync.account(context).key?.let { key ->
            OutlinedButton({ copyKey(context, key); message = "Copied" }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
                Text("Copy my war driving key", maxLines = 1)
            }
            Text("Paste it into the Denmark simulator to see your own points at once. Whoever has the key sees them too.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text("They can also delete your points.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        OutlinedButton({ WarSync.top(context) { list -> top = list; if (list == null) message = "The top list could not be read." } },
            Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Show the top list", maxLines = 1) }
        top?.let { list ->
            if (list.isEmpty()) Text("Nobody is on the top list yet.")
            list.take(20).forEachIndexed { i, (name, cells) -> RawText(tr("{0}. {1}: {2} cells", i + 1, name, cells)) }
        }
        OutlinedButton({ deleting = true }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Delete my data", maxLines = 1) }
        if (message.isNotEmpty()) Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
    }
    if (deleting) {
        val latest = Mapping.store(context).all().lastOrNull()?.trip
        fun delete(trip: String?) { deleting = false; WarSync.delete(context, trip) { done(it, "Deleted") } }
        AlertDialog(
            onDismissRequest = { deleting = false },
            title = { Text("Delete my data") },
            text = { Text("Removes the points from this phone and from the server. Copies that others have downloaded remain.") },
            confirmButton = { TextButton({ delete(null) }) { Text("Everything") } },
            dismissButton = {
                Row {
                    if (latest != null) TextButton({ delete(latest) }) { Text("Latest trip") }
                    TextButton({ deleting = false }) { Text("Cancel") }
                }
            },
        )
    }
}

/** The key on the clipboard, marked as a secret so that Android does not show it. */
private fun copyKey(context: android.content.Context, key: String) {
    val clip = android.content.ClipData.newPlainText("War driving key", key)
    if (android.os.Build.VERSION.SDK_INT >= 33) clip.description.extras = android.os.PersistableBundle().apply {
        putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true)
    }
    context.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(clip)
}
