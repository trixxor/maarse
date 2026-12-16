package dk.maarse.app.ui

import android.annotation.SuppressLint
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.ParcelUuid
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text as RawText
import dk.maarse.app.AtakBridge
import dk.maarse.app.I18n
import dk.maarse.app.tr
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import dk.maarse.app.parseAdminList
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import dk.maarse.app.Cmd
import dk.maarse.app.Conn
import dk.maarse.app.HostFiles
import dk.maarse.app.Mode
import dk.maarse.app.Notify
import dk.maarse.app.Names
import dk.maarse.app.Node
import dk.maarse.app.Nus
import dk.maarse.app.PRECISION
import dk.maarse.app.UsbRadio

private fun blePerms() = if (Build.VERSION.SDK_INT >= 31)
    arrayOf(android.Manifest.permission.BLUETOOTH_SCAN, android.Manifest.permission.BLUETOOTH_CONNECT)
else arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION)

private fun hasPerms(ctx: Context) = blePerms().all { ctx.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

@SuppressLint("MissingPermission")
@Composable
internal fun BlePicker(onDone: (String?, String?) -> Unit) {
    val ctx = LocalContext.current
    var granted by remember { mutableStateOf(hasPerms(ctx)) }
    var error by remember { mutableStateOf<String?>(null) }
    val found = remember { mutableStateListOf<Triple<String, String, Int>>() }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        granted = r.values.all { it }
        if (!granted) error = "Bluetooth permission was denied"
    }
    // Bumped by "Scan again": the scan restarts and the list starts empty, so a radio switched on a moment ago shows up.
    var round by remember { mutableStateOf(0) }
    // A radio over Bluetooth that is not paired yet: the code is told before the phone's own window asks for it.
    var unpaired by remember { mutableStateOf<Pair<String, String>?>(null) }
    // Radios on the USB cable show at once and follow plugging in and out.
    var usbRadios by remember { mutableStateOf(UsbRadio.devices(ctx)) }
    LaunchedEffect(round) { while (true) { usbRadios = UsbRadio.devices(ctx); kotlinx.coroutines.delay(1500) } }
    // The name each cable radio's owner gave it (asked over the cable, for radios Android has let us open).
    val usbNames = remember { androidx.compose.runtime.mutableStateMapOf<String, String>() }
    LaunchedEffect(usbRadios.map { UsbRadio.addressOf(it) }) {
        for (d in usbRadios) {
            val a = UsbRadio.addressOf(d)
            if (a in usbNames) continue
            val n = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { runCatching { UsbRadio.probeName(ctx, d) }.getOrNull() }
            if (n != null) usbNames[a] = n
        }
    }
    DisposableEffect(granted, round) {
        if (!granted) { ask.launch(blePerms()); return@DisposableEffect onDispose {} }
        found.clear(); error = null
        val adapter = ctx.getSystemService(BluetoothManager::class.java)?.adapter
        val sc = adapter?.bluetoothLeScanner
        if (adapter == null || !adapter.isEnabled || sc == null) { error = "Turn on Bluetooth and try again"; return@DisposableEffect onDispose {} }
        val cb = object : ScanCallback() {
            override fun onScanResult(type: Int, r: ScanResult) {
                val a = r.device.address
                if (found.any { it.first == a }) return
                // The advertised name first: the phone caches the name it saw at pairing, so a renamed radio would show its old one.
                val n = r.scanRecord?.deviceName ?: r.device.name ?: "Unknown node"
                found.add(Triple(a, n, r.rssi))
            }
        }
        sc.startScan(listOf(ScanFilter.Builder().setServiceUuid(ParcelUuid(Nus.SERVICE)).build()),
            ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build(), cb)
        onDispose { runCatching { sc.stopScan(cb) } }
    }
    unpaired?.let { (a, n) ->
        AlertDialog(
            onDismissRequest = { unpaired = null },
            title = { Text("The code for this radio") },
            text = { Text("The first time, your phone asks for a code. A new radio has the code 123456. If you chose your own code, type that.") },
            confirmButton = { TextButton(onClick = { onDone(a, n) }) { Text("Continue") } },
            dismissButton = { TextButton(onClick = { unpaired = null }) { Text("Back") } },
        )
        return
    }
    AlertDialog(
        onDismissRequest = { onDone(null, null) },
        title = { Text("Choose a Må:rse radio") },
        text = {
            Column(Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState())) {
                if (!granted) Text("To find your radio over Bluetooth, Android asks for access to \"devices nearby\". Må:rse uses it only to find the radio.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (usbRadios.isNotEmpty()) {
                    Text("On the USB cable", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    usbRadios.forEach { d ->
                        val shown = usbNames[UsbRadio.addressOf(d)] ?: UsbRadio.labelOf(d)
                        ListItem(headlineContent = { Text(shown) }, supportingContent = { Text("Cable · tap to use it") },
                            modifier = Modifier.clickable { onDone(UsbRadio.addressOf(d), shown) })
                    }
                    Text("Over Bluetooth", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (usbRadios.isEmpty()) Text("Plugged in with a cable? Use an OTG cable and the radio shows up here.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (error == null && found.isEmpty()) Text("Searching… The radio must be switched on and close by.")
                else if (error == null) Text(tr("Searching… Found {0}. Tap a radio to use it.", found.size), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                found.sortedByDescending { it.third }.forEach { (a, n, rssi) ->
                    ListItem(headlineContent = { Text(n) }, supportingContent = { Text("$a · $rssi dBm") }, modifier = Modifier.clickable {
                        val paired = runCatching { ctx.getSystemService(BluetoothManager::class.java).adapter.getRemoteDevice(a).bondState == android.bluetooth.BluetoothDevice.BOND_BONDED }.getOrDefault(false)
                        if (paired) onDone(a, n) else unpaired = a to n
                    })
                }
            }
        },
        confirmButton = { TextButton(onClick = { round++ }) { Text("Scan again") } },
        dismissButton = { TextButton(onClick = { onDone(null, null) }) { Text("Cancel") } },
    )
}

// ---------- the node (radio, phone host or remote host) ----------

@Composable
/** `radioPart = false`: name and position (Me). `radioPart = true`: role, regions and the radio (Radio). */
internal fun NodeSection(radioPart: Boolean = false) {
    val ctx = LocalContext.current
    val me by Node.me.collectAsState()
    val stats by Node.stats.collectAsState()
    val regions by Node.regions.collectAsState()
    val sharing by Node.sharing.collectAsState()
    val radio by Node.radio.collectAsState()
    val conn by Node.conn.collectAsState()
    // The radio page changes values in a sheet: tap a row, change, save.
    var edit by remember { mutableStateOf<String?>(null) }

    if (radioPart) {
        GroupTitle(if (conn.mode == Mode.BLE) "This radio" else "This node")
        Group {
            GroupRow("Role", roleSummary()) { edit = "role" }
            GroupRow("Regions", regions?.names?.takeIf { it.isNotBlank() } ?: "Everything") { edit = "regions" }
            GroupRow("Site", "Antenna height and gain, for a fixed node", last = true) { edit = "site" }
        }
    }

    if (!radioPart) {
    GroupTitle("Your name")
    Card2 {
        var name by remember(me?.name) { mutableStateOf(me?.name ?: "") }
        Text("Shown to others as ~name next to your address. Anyone can pick any name, so it is a hint, not a proof.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(name, { name = it.take(24) }, Modifier.weight(1f), label = { Text("Name") }, singleLine = true)
            TextButton(onClick = { Node.send(Cmd.setName(name.trim())); Node.send(Cmd.getName()); Node.send(Cmd.announce()) }) { Text("Save") }
        }
    }

    }

    if (radioPart) {
    if (edit == "role") EditSheet("Role — how this node helps others", { edit = null }) {
        when (conn.mode) {
            Mode.BLE -> {
                val role = stats[7]
                Text("Your radio's role. It decides whether the radio passes on messages for others.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                autoNow(stats[7], stats[8])?.let { Text(it, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold) }
                Names.ROLES.forEachIndexed { i, r ->
                    Row(Modifier.fillMaxWidth().clickable { Node.send(Cmd.setRole(i)); Node.send(Cmd.getStats()) }.heightIn(min = 48.dp).padding(vertical = 4.dp), verticalAlignment = Alignment.Top) {
                        RadioButton(role == i, { Node.send(Cmd.setRole(i)); Node.send(Cmd.getStats()) })
                        Column(Modifier.padding(top = 10.dp)) {
                            Text(r, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold)
                            Text(Names.ROLE_HELP[i], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
                Text("Tip: a node you carry around → Auto. A node on a roof or mast → Repeater. In a forest or at sea with no repeaters → Relay.",
                    style = MaterialTheme.typography.bodySmall)
            }
            Mode.PHONE, Mode.SERVER -> {
                val server = conn.mode == Mode.SERVER
                val current = hostRole(ctx, server)
                var asked by remember { mutableStateOf<String?>(null) }
                Text(if (server) "This node is a server. Choose how it routes:" else "The phone comes and goes, so it is a client until you choose otherwise:",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (current == "auto") autoNow(stats[7], stats[8])?.let { Text(it, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold) }
                Names.ROLES.forEachIndexed { i, label ->
                    val role = HOST_ROLES[i]
                    val title = when {
                        role == "client" && !server -> "$label (default)"
                        role == "anchor" && server -> "$label (default)"
                        else -> label
                    }
                    Row(Modifier.fillMaxWidth().clickable { if (role != current) asked = role }.heightIn(min = 48.dp).padding(vertical = 4.dp), verticalAlignment = Alignment.Top) {
                        RadioButton(current == role, { if (role != current) asked = role })
                        Column(Modifier.padding(top = 10.dp)) {
                            Text(title, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold)
                            Text(Names.ROLE_HELP[i], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
                asked?.let { role ->
                    val name = role.replaceFirstChar { it.uppercase() }
                    AlertDialog(
                        onDismissRequest = { asked = null },
                        title = { Text("Switch to $name?") },
                        text = { Text("The node restarts to apply the new role. Messages may be delayed for a moment.") },
                        confirmButton = { TextButton(onClick = { setHostRole(ctx, server, role); asked = null }) { Text("Switch") } },
                        dismissButton = { TextButton(onClick = { asked = null }) { Text("Cancel") } },
                    )
                }
            }
            Mode.REMOTE -> Text("You follow a host on another computer. Its role is set on that computer (Host settings there); a radio's role is set when you connect to the radio over Bluetooth.",
                style = MaterialTheme.typography.bodySmall)
        }
    }

    }

    // Site is for a fixed node on a roof or mast: a repeater or an anchor. A client (a phone) has none.
    val fixedNode = when (conn.mode) {
        Mode.PHONE, Mode.SERVER -> hostRole(ctx, conn.mode == Mode.SERVER) in listOf("repeater", "anchor")
        Mode.BLE -> stats[7] == 1 || stats[7] == 3
        Mode.REMOTE -> true
    }
    if (radioPart && fixedNode) {
    if (edit == "site") EditSheet("Site — for a fixed node", { edit = null }) { SiteCard() }
    }

    if (!radioPart) {
    GroupTitle("Share my position")
    Card2 {
        val sh = sharing
        val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
            if (r.values.any { it }) Node.updatePosition(ctx)
        }
        Text("Shares your position in announces: the radio's GPS when it has one, otherwise the phone's if you allow it below. A server that shares its map can show your node on the public Denmark map, including over TCP. Choose a sharing precision to enable it.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        var phoneGps by remember { mutableStateOf(Node.prefs.usePhoneGps) }
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Use the phone's GPS")
                Text("When the radio has no position of its own: it has no GPS, or no radio is connected. Used for the map, sharing, war driving and the ping test.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Switch(phoneGps, {
                phoneGps = it
                Node.setUsePhoneGps(it)
                if (it && !Node.hasLocation(ctx)) ask.launch(arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION, android.Manifest.permission.ACCESS_COARSE_LOCATION))
            })
        }
        if (sh == null) Text("Fetching…") else {
            PRECISION.forEachIndexed { i, p ->
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable {
                    Node.setPrecision(i)
                    if (i > 0 && !Node.hasLocation(ctx)) ask.launch(arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION, android.Manifest.permission.ACCESS_COARSE_LOCATION))
                }, verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(sh.prec == i, null)
                    Text(p, Modifier.padding(start = 12.dp))
                }
            }
            if (sh.prec > 0) Text(
                if (sh.lat == 0.0 && sh.lon == 0.0) "No position yet" + (if (!phoneGps) " — waiting for the radio's GPS" else if (!Node.hasLocation(ctx)) " — allow location for Må:rse" else " — waiting for the phone's location")
                else "Shared: %.3f, %.3f (updated every 10 minutes)".format(sh.lat, sh.lon),
                style = MaterialTheme.typography.bodySmall,
            )
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Share battery and uptime")
                    Text("Helps others see if a node is healthy.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Switch(sh.telemetry, { Node.send(Cmd.setSharing(sh.prec, (sh.lat * 1e7).toInt(), (sh.lon * 1e7).toInt(), it, sh.moves, sh.carry)); Node.send(Cmd.getSharing()) })
            }
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("This radio moves (car, bike, backpack)")
                    Text("Always counted as on the way, with or without GPS. Leave off for a radio that stays put.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Switch(sh.moves, { Node.send(Cmd.setSharing(sh.prec, (sh.lat * 1e7).toInt(), (sh.lon * 1e7).toInt(), sh.telemetry, it, sh.carry)); Node.send(Cmd.getSharing()) })
            }
            // A radio carries by its role; only a host that is the node has this choice.
            if (Node.conn.value.mode != Mode.BLE) Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Carry messages for others")
                    Text("Keeps messages for people who cannot be reached, for up to 2 hours, and hands them on when it meets them or someone on the way there. It cannot read them. Costs some battery and airtime.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Switch(sh.carry, { Node.send(Cmd.setSharing(sh.prec, (sh.lat * 1e7).toInt(), (sh.lon * 1e7).toInt(), sh.telemetry, sh.moves, it)); Node.send(Cmd.getSharing()) })
            }
        }
    }

    }

    if (radioPart) {
    AdminSection()
    BleSection()
    if (edit == "regions") EditSheet("Regions", { edit = null }) {
        var reg by remember(regions) { mutableStateOf(regions?.names ?: "") }
        Text("Channel messages marked with a region (e.g. #help@nordjylland) only travel where nodes have that region. Leave empty to get everything.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(reg, { reg = it }, Modifier.weight(1f), label = { Text("e.g. dk, nordjylland") }, singleLine = true)
            TextButton(onClick = { Node.send(Cmd.setRegions(regions?.strict ?: false, reg.trim())); Node.send(Cmd.getRegions()); edit = null }) { Text("Save") }
        }
    }

    radio?.let { r ->
        GroupTitle("Radio")
        Card2 {
            Text("%.3f MHz · SF%d · %.1f kHz · %d dBm".format(r.freq / 1e6, r.sf, r.bw / 1e3, r.power), fontWeight = androidx.compose.ui.text.font.FontWeight.Medium)
            Text("All Må:rse radios use the same settings, so everyone hears everyone.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    }

    if (!radioPart) {
        Card2(Modifier.padding(top = 8.dp)) {
            Text("Tell others who you are right away, instead of waiting for the next automatic announce.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedButton(onClick = { Node.send(Cmd.announce()) }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Announce now") }
        }
        Hint(tr("Address: {0}", me?.addr ?: ""))
    }
}

/** The Bluetooth code of the radio the phone is connected to. */
@Composable
private fun BleSection() {
    val conn by Node.conn.collectAsState()
    // A host (on this phone or a computer) has no Bluetooth code of its own.
    if (conn.mode != Mode.BLE) return
    val known by Node.blePin.collectAsState()
    LaunchedEffect(conn.state) { Node.send(Cmd.getBlePin()) }
    BleCodeCard(known) { pin -> Node.blePin.value = null; Node.send(Cmd.setBlePin(pin)) }
    val bleName by Node.bleName.collectAsState()
    BleNameCard(bleName) { Node.bleName.value = null; Node.send(Cmd.setBleName(it)); Node.send(Cmd.getBleName()) }
}

/** Two fields for a new Bluetooth code; `save` is called when both hold the same acceptable code. */
private class CodeInput {
    var one by mutableStateOf("")
    var two by mutableStateOf("")
    var refused by mutableStateOf("")

    /** The code, or null after saying what is wrong. */
    fun value(): Int? {
        refused = when {
            one.length != 6 || !one.all { it in '0'..'9' } -> "The code must be 6 digits."
            one == "123456" -> "Choose a code other than 123456."
            one != two -> "The two codes are not the same."
            else -> ""
        }
        return if (refused.isEmpty()) one.toInt() else null
    }
}

@Composable
private fun CodeFields(input: CodeInput) {
    val keys = KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.NumberPassword)
    val hidden = androidx.compose.ui.text.input.PasswordVisualTransformation()
    OutlinedTextField(input.one, { input.one = it.take(6); input.refused = "" }, Modifier.fillMaxWidth(), label = { Text("New code (6 digits)") }, singleLine = true,
        keyboardOptions = keys, visualTransformation = hidden)
    OutlinedTextField(input.two, { input.two = it.take(6); input.refused = "" }, Modifier.fillMaxWidth(), label = { Text("The same code again") }, singleLine = true,
        keyboardOptions = keys, visualTransformation = hidden)
    if (input.refused.isNotEmpty()) Text(input.refused, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
}

/** Changes a node's Bluetooth code: the connected radio, or one managed from a distance. The same card as in the PC
 *  client. The node never sends the code, only whether it has its own. */
@Composable
internal fun BleCodeCard(own: Boolean?, send: (Int) -> Unit) {
    val input = remember { CodeInput() }
    var ask by remember { mutableStateOf<Int?>(null) }
    GroupTitle("Bluetooth code")
    Card2 {
        Text("A phone or computer must type this code to use the node over Bluetooth. Write it down: the node never shows it. A forgotten code is replaced over USB, or over the network by an administrator.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(when (own) { null -> "Whether the node has its own code is not known yet."; true -> "The node has its own code."; false -> "The node still has the factory code 123456." },
            style = MaterialTheme.typography.bodySmall)
        CodeFields(input)
        TextButton(onClick = { ask = input.value() }) { Text("Save code") }
    }
    ask?.let { pin ->
        androidx.compose.material3.AlertDialog(onDismissRequest = { ask = null },
            title = { Text("Save code") },
            text = { Text("Save this Bluetooth code on the node? Other paired phones are forgotten and must type the new code.") },
            confirmButton = { TextButton(onClick = { ask = null; send(pin); input.one = ""; input.two = "" }) { Text("OK") } },
            dismissButton = { TextButton(onClick = { ask = null }) { Text("Cancel") } })
    }
}

/** A radio over Bluetooth still has the factory code: the person chooses their own now. The radio does nothing else
 *  until then. Shown over whatever screen is open. */
@Composable
internal fun OwnCodeDialog() {
    val needed by Node.codeNeeded.collectAsState()
    val send = needed ?: return
    val input = remember(send) { CodeInput() }
    androidx.compose.material3.AlertDialog(onDismissRequest = {},
        title = { Text("Choose your own Bluetooth code") },
        text = {
            androidx.compose.foundation.layout.Column {
                Text("This node still has the factory code 123456, which everyone knows. Choose your own 6-digit code and write it down: the node never shows it.")
                CodeFields(input)
            }
        },
        confirmButton = { TextButton(onClick = { input.value()?.let(send) }) { Text("Save code") } },
        dismissButton = { TextButton(onClick = { Node.codeNeeded.value = null }) { Text("Later") } })
}

/** The phone and the radio did not pair (wrong code, too late or dismissed). Shown over whatever screen is open. */
@Composable
internal fun PairingFailedDialog() {
    val failed by Node.unpaired.collectAsState()
    val f = failed?.takeIf { it.ask } ?: return
    val later = { Node.unpaired.value = f.copy(ask = false) }
    androidx.compose.material3.AlertDialog(onDismissRequest = later,
        title = { Text("The radio did not pair") },
        text = { Text("The code may be wrong, or it was typed too late. A new radio has the code 123456. If you chose your own code, type that.") },
        confirmButton = { TextButton(onClick = { Node.pairAgain() }) { Text("Try again") } },
        dismissButton = { TextButton(onClick = later) { Text("Not now") } })
}

/** Who may manage the connected node from a distance. */
@Composable
private fun AdminSection() {
    val admins by Node.admins.collectAsState()
    val conn by Node.conn.collectAsState()
    LaunchedEffect(conn.state) { Node.send(Cmd.getAdmins()) }
    var sent by remember { mutableStateOf<List<String>?>(null) }
    var refused by remember { mutableStateOf(false) }
    GroupTitle("Administrators of this node")
    Card2 {
        Text("At most 4. They can see status and change radio settings over the network. One address per line: the address of the device you manage this node from, not its own.",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        val saved = admins
        if (saved == null) {
            Text("Waiting for the node…", style = MaterialTheme.typography.bodySmall)
        } else {
            var text by remember(saved) { mutableStateOf(saved.joinToString("\n")) }
            OutlinedTextField(text, { text = it; refused = false; sent = null }, Modifier.fillMaxWidth(), label = { Text("Addresses") }, minLines = 2,
                textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false))
            if (refused) Text("Not saved: at most 4 lines, each an address of 32 characters (0-9 and a-f).", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            if (sent == saved) Text("Saved on the node.", style = MaterialTheme.typography.bodySmall)
            TextButton(onClick = {
                val list = parseAdminList(text)
                refused = list == null
                // Cleared until the node answers, so "Saved" is only shown for what it has really taken.
                if (list != null && Node.send(Cmd.setAdmins(list))) { sent = list; Node.admins.value = null }
            }) { Text("Save administrators") }
        }
    }
}

/** The node's routing role in a few words, for the Settings list. */
@Composable
internal fun roleSummary(): String {
    val ctx = LocalContext.current
    val conn by Node.conn.collectAsState()
    val stats by Node.stats.collectAsState()
    return when (conn.mode) {
        Mode.PHONE, Mode.SERVER -> when (hostRole(ctx, conn.mode == Mode.SERVER)) {
            "client" -> "Client · forwards nothing for others"
            "repeater" -> "Repeater · passes messages on for others"
            "relay" -> "Relay · passes on and carries messages where no repeater is around"
            "auto" -> autoNow(stats[7], stats[8])?.let { "Auto · $it" } ?: "Auto · a client, and a relay when no repeater is in range"
            else -> "Anchor · passes messages on and splits long paths"
        }
        Mode.BLE -> autoNow(stats[7], stats[8])?.let { "Auto · $it" }
            ?: stats[7]?.let { Names.ROLES.getOrNull(it) }?.let { "$it · your radio's role" } ?: "How your radio helps others"
        Mode.REMOTE -> "Set on the computer you follow"
    }
}

/** What a node in role Auto does right now; null for other roles. [now] is stat 8, sent only in role Auto. */
internal fun autoNow(role: Int?, now: Int?): String? = if (role != 4) null else when (now) {
    0 -> "right now a client (a repeater is near)"
    2 -> "right now a relay (no repeater near, or a neighbor needs it)"
    else -> null
}

/** The five roles by name, in the same order as [Names.ROLES] (the wire values 0-4 on a radio). */
internal val HOST_ROLES = listOf("client", "repeater", "relay", "anchor", "auto")

/** The routing role of the phone's own node: what its settings say, else the default for its kind
 *  (a phone node is a client, a server an anchor). Settings: `--role client|repeater|relay|anchor|auto`. */
internal fun hostRole(ctx: Context, server: Boolean): String {
    val lines = HostFiles.readSettings(ctx, server).lines().map { it.trim() }
    lines.firstOrNull { it.startsWith("--role ") }?.substringAfter(' ')?.trim()?.lowercase()
        ?.takeIf { it in HOST_ROLES }?.let { return it }
    if (lines.any { it == "--repeater-role" }) return "repeater"
    return if (server) "anchor" else "client"
}

/** Saves the role in the node's settings, then restarts the node. */
private fun setHostRole(ctx: Context, server: Boolean, role: String) {
    val lines = HostFiles.readSettings(ctx, server).lines()
        .filter { it.trim().isNotEmpty() && it.trim() != "--repeater-role" && !it.trim().startsWith("--role ") }
    HostFiles.writeSettings(ctx, server, (lines + "--role $role").joinToString("\n"))
    Node.restartHost()
}

// ---------- the phone's own maarse-host ----------

/** HEADING starts a group (label = title; flag is "" or the status key), MORE hides the fields after it until the person asks. */
private enum class Kind { BOOL, BOOL_OFF, TEXT, LIST, SECRET, SELECT, HEADING, MORE }
private data class Field(val flag: String, val kind: Kind, val label: String, val help: String = "", val choices: List<Pair<String, String>> = emptyList())

private val HOST_FIELDS = listOf(
    Field("--public", Kind.BOOL, "Join the open backbone", "Connects to the public servers (nj01 …)."),
    Field("--no-observe", Kind.BOOL_OFF, "Share anonymous statistics", "What a radio hears, if you use one (which packets, how strong, which repeaters; never message text, contacts, your own messages or your position) goes to the shared network, so everyone can see where coverage is good. The address that identifies a moving device is replaced by one that changes every day."),
    Field("--radio-quiet", Kind.BOOL, "Silence the radio's beeper", "A radio with a buzzer (RAK WisMesh Tag) plays a tone when a message or an alarm arrives (Radio tones). Tick this to stop it."),
    Field("--peer", Kind.LIST, "Also connect to", "host:port, one per line, e.g. a friend's host or your home PC."),
    Field("--dht", Kind.LIST, "DHT seeds", "host:port, one per line."),
    Field("--listen", Kind.TEXT, "Accept connections on", "off, or e.g. 0.0.0.0:4242 (only useful on Wi-Fi; mobile networks cannot be reached)."),
    Field("--no-post-office", Kind.BOOL_OFF, "Keep mail for others (post office)", "Copies of mail for offline people, as one of three replicas."),
    Field("--mail-quota-mb", Kind.TEXT, "Post office size (MB)", "0 = no limit."),
    Field("--mailbox", Kind.TEXT, "My mailbox", "Address of a node that stores mail for me (32 hex characters)."),
    Field("--no-relay", Kind.BOOL_OFF, "Relay for hosts behind NAT"),
    Field("--no-bordercast", Kind.BOOL_OFF, "Bordercast", "Only put path requests from the backbone on the radio when needed."),
    Field("--send-every", Kind.TEXT, "Send by itself every (hours)", "How often this node announces itself on the radio, 0.25 to 64. Empty: 6 hours for a repeater or anchor, 12 for a client. It answers scans whatever this says."),
    Field("--history-days", Kind.TEXT, "History (days)", "Default 90."),
    Field("--bulletin-key", Kind.LIST, "Trusted bulletin keys", "One per line (128 hex characters)."),
    Field("--alert-root", Kind.LIST, "Alert root keys", "Alerts signed under these roots are shown as verified."),
    // MQTT / Home Assistant: the same settings as on the PC (maarse-client, Connections).
    Field("mqtt", Kind.HEADING, "MQTT / Home Assistant"),
    Field("--mqtt", Kind.TEXT, "Broker", "host:port, empty = disabled."),
    Field("--mqtt-prefix", Kind.TEXT, "Topic prefix", "Default maarse."),
    Field("--mqtt-user", Kind.TEXT, "User name", ""),
    Field("--mqtt-pass", Kind.SECRET, "Password", "Stored unencrypted in the data folder."),
    // APRS (amateur radio) and the satellite link: the same settings as on the PC (maarse-client, Connections).
    Field("aprs", Kind.HEADING, "APRS (amateur radio)"),
    Field("--aprs-call", Kind.TEXT, "Your call sign", "Your amateur radio call sign, for example OZ1ABC-7. APRS is for licensed radio amateurs."),
    Field("--aprs-is", Kind.TEXT, "APRS internet server", "host:port, for example rotate.aprs2.net:14580. Empty = APRS is off."),
    Field("--aprs-channel", Kind.TEXT, "Channel for APRS messages", "Messages sent to your call sign appear in this channel. Text you write in it that starts with @CALL goes out to that station."),
    Field("", Kind.MORE, "More", APRS_DETAILS),
    Field("--aprs-passcode", Kind.SECRET, "Passcode", "Needed to send anything to APRS. Without it Må:rse only listens."),
    Field("--aprs-finest", Kind.SELECT, "Position detail", "How exactly a position may be shown on APRS. A position you hide in Må:rse is never sent.",
        listOf("" to "About 1 km (default)", "10km" to "About 10 km (rougher)", "precise" to "Exact (about 1 m)")),
    Field("--aprs-filter", Kind.TEXT, "What to listen for", "A server filter, for example m/50 for stations within 50 km. Empty = only messages to your call sign."),
    Field("--aprs-kiss", Kind.BOOL, "Also use my radio TNC (KISS)", "Uses a KISS TNC that is already set up (--kiss or --kiss-tcp) as an APRS radio port as well."),
    Field("satellite", Kind.HEADING, "Satellite link"),
    Field("--satellite", Kind.TEXT, "Satellite modem", "Leave empty if you have none. A satellite link is slow and costs money per message, so only urgent things cross it: alerts, direct messages and their acknowledgements. Files and channel chat never do."),
    Field("", Kind.MORE, "More", SATELLITE_DETAILS),
)

private const val APRS_DETAILS = "APRS-IS is the internet network of amateur radio position and message reports. Each Må:rse node that shares a position becomes an APRS object under your call sign (name M plus the first 8 characters of its address), at most once every 10 minutes. Messages to your call sign go into the channel above and are acknowledged on APRS. Text is limited to 67 ASCII characters per APRS message. With a KISS TNC the packets are AX.25 UI frames to APZMRS."
private const val SATELLITE_DETAILS = "Driver and options, as driver:key=value,... . Available: sim (a test satellite between two hosts: one host has role=ground,listen=host:port, the other role=device,connect=host:port; other keys period, length, offset, latency, loss, seed, budget as messages/seconds, up, down). trillium is reserved for the Trillium modem and gives an error until its driver exists. The link is never a backbone link."

private val SERVER_FIELDS = listOf(
    Field("--public-addr", Kind.TEXT, "My public address", "host:port others reach this phone at (router port forward)."),
    Field("--public", Kind.BOOL, "Join the open backbone"),
    Field("--peer", Kind.LIST, "Also connect to", "host:port, one per line."),
    Field("--no-post-office", Kind.BOOL_OFF, "Post office"),
    Field("--mail-quota-mb", Kind.TEXT, "Post office size (MB)", "0 = no limit."),
    Field("--min-peers", Kind.TEXT, "Minimum backbone links", "Default 6."),
    Field("--public-map", Kind.BOOL, "Share the public map"),
    Field("--public-traffic", Kind.BOOL, "Share live traffic", "Requires Share the public map. Publishes recent packet counts and observations of verified announces."),
    Field("--share-open-channels", Kind.BOOL, "Share open channels", "Requires Share the public map. Automatically publishes activity and new text from open channels this server can identify."),
    Field("--alert-root", Kind.LIST, "Alert root keys"),
)

/** settings.txt as (flag, value) lines, in order; unknown lines are kept. */
private fun parseSettings(t: String): List<Pair<String, String?>> = t.lines().map { it.trim() }.filter { it.isNotEmpty() && !it.startsWith("#") }.map { l ->
    val i = l.indexOfFirst { it.isWhitespace() }
    if (i < 0) l to null else l.substring(0, i) to l.substring(i).trim()
}

@Composable
internal fun HostSection(server: Boolean) {
    val ctx = LocalContext.current
    val fields = if (server) SERVER_FIELDS else HOST_FIELDS
    var raw by remember { mutableStateOf(HostFiles.readSettings(ctx, server)) }
    var saved by remember { mutableStateOf<String?>(null) }
    val lines = parseSettings(raw)
    fun set(flag: String, values: List<String?>) {
        val others = lines.filter { it.first != flag }
        raw = (others + values.map { flag to it }).joinToString("\n") { (f, v) -> if (v.isNullOrEmpty()) f else "$f $v" }
        saved = null
    }
    // What the gateways are doing now, from the host (settings page status).
    var status by remember { mutableStateOf<org.json.JSONObject?>(null) }
    LaunchedEffect(Unit) {
        Node.hostCall("GET", "/api/settings") { code, body -> if (code == 200) status = runCatching { org.json.JSONObject(body) }.getOrNull() }
    }
    val moreOpen = remember { mutableStateMapOf<String, Boolean>() }
    SectionTitle(if (server) "Server on this phone" else "Phone node (maarse-host)")
    if (server) {
        val pw = HostFiles.adminPassword(ctx)
        Hint("Dashboard: http://<this phone's address>:8080 — log in with the admin password" + (pw?.let { ": $it" } ?: " (shown after the first start)."))
    } else Hint("Settings for the host running on this phone. Saved in its settings.txt; the node restarts.")
    var group = ""
    // Fields after a "More" row stay hidden until it is opened.
    val shown = run {
        var g = ""
        var afterMore = false
        fields.map { f ->
            when (f.kind) {
                Kind.HEADING -> { g = f.flag; afterMore = false; f to true }
                Kind.MORE -> { afterMore = true; f to true }
                else -> f to (!afterMore || moreOpen[g] == true)
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) { shown.forEach { (f, visible) ->
        if (f.kind == Kind.HEADING) group = f.flag
        if (!visible) return@forEach
        when (f.kind) {
            Kind.HEADING -> {
                GroupTitle(f.label)
                gatewayStatus(f.flag, status)?.let { Hint(it) }
            }
            Kind.MORE -> Column(Modifier.padding(horizontal = 16.dp)) {
                TextButton(onClick = { moreOpen[group] = moreOpen[group] != true }) { Text(if (moreOpen[group] == true) "Less" else "More") }
                if (moreOpen[group] == true) Text(f.help, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Kind.SECRET -> OutlinedTextField(
                lines.lastOrNull { it.first == f.flag }?.second ?: "", { v -> set(f.flag, if (v.isBlank()) emptyList() else listOf(v.trim())) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp), label = { Text(f.label) }, singleLine = true,
                visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation(),
                supportingText = if (f.help.isNotEmpty()) ({ Text(f.help) }) else null,
            )
            Kind.SELECT -> Column(Modifier.padding(horizontal = 16.dp)) {
                val cur = lines.lastOrNull { it.first == f.flag }?.second ?: ""
                Text(f.label)
                if (f.help.isNotEmpty()) Text(f.help, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                f.choices.forEach { (v, t) ->
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { set(f.flag, if (v.isEmpty()) emptyList() else listOf(v)) }, verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(cur == v, { set(f.flag, if (v.isEmpty()) emptyList() else listOf(v)) })
                        Text(t)
                    }
                }
            }
            Kind.BOOL, Kind.BOOL_OFF -> {
                val present = lines.any { it.first == f.flag }
                val on = if (f.kind == Kind.BOOL) present else !present
                Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(f.label)
                        if (f.help.isNotEmpty()) Text(f.help, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Switch(on, { v -> set(f.flag, if (v == (f.kind == Kind.BOOL)) listOf(null) else emptyList()) })
                }
            }
            Kind.TEXT -> OutlinedTextField(
                lines.lastOrNull { it.first == f.flag }?.second ?: "", { v -> set(f.flag, if (v.isBlank()) emptyList() else listOf(v.trim())) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp), label = { Text(f.label) }, singleLine = true,
                supportingText = if (f.help.isNotEmpty()) ({ Text(f.help) }) else null,
            )
            Kind.LIST -> OutlinedTextField(
                lines.filter { it.first == f.flag }.joinToString("\n") { it.second ?: "" },
                { v -> set(f.flag, v.lines().map { it.trim() }.filter { it.isNotEmpty() }) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp), label = { Text(f.label) },
                supportingText = if (f.help.isNotEmpty()) ({ Text(f.help) }) else null,
            )
        }
    } }
    saved?.let { Hint(it) }
    Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button(modifier = Modifier.heightIn(min = 48.dp), onClick = {
            HostFiles.writeSettings(ctx, server, raw)
            saved = "Saved. Restarting the node…"
            Node.restartHost()
        }) { Text("Save and restart") }
    }
}

/** One plain sentence about a gateway, from the host's status (null = nothing to say). */
private fun gatewayStatus(key: String, s: org.json.JSONObject?): String? {
    if (s == null || key.isEmpty()) return null
    val g = s.optJSONObject(key)
    if (g == null) return if (key == "satellite") "Not in use." else "APRS is off."
    if (key == "satellite") {
        val pass = if (g.isNull("pass_open")) "" else if (g.optBoolean("pass_open")) " A satellite is in view now." else " No satellite in view; messages wait for the next pass."
        return (if (g.optBoolean("connected")) "Connected." else "Not connected.") + pass +
            " Waiting: ${g.optInt("queued")}. Sent: ${g.optInt("sent")}. Received: ${g.optInt("received")}." +
            (if (g.optInt("dropped") > 0) " Dropped (queue full): ${g.optInt("dropped")}." else "")
    }
    val last = g.optLong("last_report_unix").let { if (it == 0L) "none yet" else java.text.DateFormat.getDateTimeInstance().format(java.util.Date(it * 1000)) }
    return (if (g.optBoolean("connected")) "Connected to the APRS server." else "Not connected to the APRS server.") +
        " Positions sent: ${g.optInt("reports_out")}" + (if (g.optInt("hidden") > 0) " (${g.optInt("hidden")} kept back: too exact for your setting)" else "") +
        ". Last position: $last. Messages in: ${g.optInt("messages_in")}, out: ${g.optInt("messages_out")}."
}

// ---------- the app ----------

@Composable
internal fun AppSection() {
    val ctx = LocalContext.current
    var msgs by remember { mutableStateOf(Node.prefs.notifyMessages) }
    var chans by remember { mutableStateOf(Node.prefs.notifyChannels) }
    Column(verticalArrangement = Arrangement.spacedBy(0.dp)) {
        GroupTitle("Notifications")
        Group {
            SwitchRow("Direct messages", "Notify when someone writes to you", msgs) { msgs = it; Node.prefs.notifyMessages = it }
            SwitchRow("Channel messages", "Notify about new messages in your channels", chans) { chans = it; Node.prefs.notifyChannels = it }
            GroupRow("Hide the ongoing notice", "Android's setting for \"Connection\": switch it off; messages still arrive", last = true) {
                Notify.channels(ctx)
                ctx.startActivity(
                    android.content.Intent(android.provider.Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                        .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, ctx.packageName)
                        .putExtra(android.provider.Settings.EXTRA_CHANNEL_ID, Notify.CH_SERVICE),
                )
            }
        }
        Hint("Alerts always notify. Severe, actual alerts use their own loud channel; change it in Android's notification settings.")
        SoundPickers()
    }
}

/** ATAK on this phone (see [AtakBridge]). It lives in the app's own settings because it needs no radio connection. */
@Composable
internal fun AtakSection() {
    val atak by AtakBridge.state.collectAsState()
    var on by remember { mutableStateOf(Node.prefs.atak) }
    GroupTitle("ATAK")
    Group {
        SwitchRow("Connect to ATAK", atak.note.ifEmpty { "Off" }, on, last = !on) { on = it; AtakBridge.setEnabled(it) }
        if (on) GroupRow(
            if (atak.atakUid != null) "ATAK is connected" else "Waiting for ATAK",
            if (atak.atakUid != null || atak.received + atak.objectsOut + atak.objectsIn > 0) "%d messages sent to ATAK, %d from ATAK. Map objects: %d sent, %d received.".format(atak.sent, atak.received, atak.objectsOut, atak.objectsIn)
            else "It is heard as soon as ATAK sends its position or a message.",
            last = true,
        ) {}
    }
    Hint("Shows your Må:rse contacts on ATAK's map and lets you read and write direct messages from ATAK. Everything stays on this phone. Group channels are not shown in ATAK.")
    if (on) Hint("In ATAK, open Settings > Network Preferences > Network Connection Preferences > Manage Outputs, add an output named Må:rse with address 127.0.0.1, tick Advanced Options, choose TCP and set the server port to %d. Keep the input on UDP %d (ATAK has it already). Details: docs/guides/atak.md.".format(Node.prefs.atakListenPort, Node.prefs.atakInPort))
    if (on && Node.prefs.settingsAdvanced) {
        var inPort by remember { mutableStateOf(Node.prefs.atakInPort.toString()) }
        var listenPort by remember { mutableStateOf(Node.prefs.atakListenPort.toString()) }
        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(inPort, { inPort = it.filter(Char::isDigit).take(5) }, Modifier.weight(1f), label = { Text("ATAK input port") }, singleLine = true)
            OutlinedTextField(listenPort, { listenPort = it.filter(Char::isDigit).take(5) }, Modifier.weight(1f).padding(start = 8.dp), label = { Text("Må:rse listens on") }, singleLine = true)
            TextButton(onClick = {
                val a = inPort.toIntOrNull()?.takeIf { it in 1024..65535 }
                val b = listenPort.toIntOrNull()?.takeIf { it in 1024..65535 }
                if (a != null && b != null) { Node.prefs.atakInPort = a; Node.prefs.atakListenPort = b; AtakBridge.restart() }
            }) { Text("Save") }
        }
    }
}

/** Keep the connection alive with the screen off: Android's battery optimisation exemption, shown as a switch. */
@SuppressLint("BatteryLife")
@Composable
internal fun BackgroundRow(last: Boolean = false) {
    val ctx = LocalContext.current
    val pm = ctx.getSystemService(PowerManager::class.java)
    var allowed by remember { mutableStateOf(pm.isIgnoringBatteryOptimizations(ctx.packageName)) }
    // Android decides on its own screen: read the answer again when the person comes back.
    val owner = androidx.lifecycle.compose.LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val obs = androidx.lifecycle.LifecycleEventObserver { _, e ->
            if (e == androidx.lifecycle.Lifecycle.Event.ON_RESUME) allowed = pm.isIgnoringBatteryOptimizations(ctx.packageName)
        }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }
    SwitchRow("Keep running in the background", if (allowed) "Allowed. Messages arrive with the screen off." else "Android may stop the connection when the screen is off.", allowed, last) {
        ctx.startActivity(
            if (it) Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + ctx.packageName))
            else Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        )
    }
}

/** The names of the choices in the Language row: Automatic (the device's language), English, or a language file. */
private fun languageOptions() = listOf(I18n.AUTO to tr("Automatic (device language)"), "en" to "English") + I18n.languages.map { it.code to it.name }

/** Language as a row of the Me screen: the current choice on the right, a menu to change it. */
@Composable
internal fun LanguageRow(last: Boolean = false, leading: (@Composable () -> Unit)? = null) {
    val ctx = LocalContext.current
    var open by remember { mutableStateOf(false) }
    val options = languageOptions()
    val current = if (I18n.choice == I18n.AUTO) tr("Automatic") else options.firstOrNull { it.first == I18n.choice }?.second ?: options[0].second
    Column {
        ValueRow("Language", current, last, leading) { open = true }
        DropdownMenu(open, { open = false }) {
            for ((code, name) in options) DropdownMenuItem(text = { RawText(name) }, onClick = { open = false; I18n.setChoice(ctx, code) }, modifier = Modifier.heightIn(min = 48.dp))
        }
    }
}

@Composable
fun ServerPanel() {
    val ctx = LocalContext.current
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Server running", style = MaterialTheme.typography.titleMedium)
        Hint("This phone is a backbone node and post office. It stops by itself if it leaves Wi-Fi or the charger.")
        Hint("Dashboard with telemetry, connections and settings: http://<this phone's address>:8080")
        HostFiles.adminPassword(ctx)?.let { Hint("Admin password (first start): $it") }
    }
}


/** Site of a fixed node (repeater, anchor, host on a roof or mast): where it
 *  stands, how high the antenna is, its gain and who owns it. Sent in the
 *  node's announces, so maps and coverage pictures can use the real numbers. */
@SuppressLint("MissingPermission")
@Composable
private fun SiteCard() {
    val ctx = LocalContext.current
    val site by Node.site.collectAsState()
    val sharing by Node.sharing.collectAsState()
    val s = site
    var height by remember(s) { mutableStateOf(if ((s?.heightDm ?: 0) > 0) "%.1f".format(s!!.heightDm / 10.0) else "") }
    var gain by remember(s) { mutableStateOf(if (s != null && s.heightDm > 0) "%.1f".format(s.gainHdb / 2.0) else "") }
    var owner by remember(s) { mutableStateOf(s?.owner ?: "") }
    var lat by remember(sharing) { mutableStateOf(sharing?.takeIf { it.prec > 0 && it.lat != 0.0 }?.let { "%.5f".format(java.util.Locale.ROOT, it.lat) } ?: "") }
    var lon by remember(sharing) { mutableStateOf(sharing?.takeIf { it.prec > 0 && it.lon != 0.0 }?.let { "%.5f".format(java.util.Locale.ROOT, it.lon) } ?: "") }
    Text("For a radio on a roof or mast. The node sends this in its announces, so maps and coverage pictures use the real antenna height, gain and power. Everything here is public: anyone can read it.",
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (s == null) { Text("Fetching…"); return }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(height, { height = it.filter { c -> c.isDigit() || c == '.' || c == ',' }.take(6) }, Modifier.weight(1f), label = { Text("Antenna height, m") }, singleLine = true)
        OutlinedTextField(gain, { gain = it.filter { c -> c.isDigit() || c == '.' || c == ',' || c == '-' }.take(5) }, Modifier.weight(1f), label = { Text("Antenna gain, dBi") }, singleLine = true)
    }
    OutlinedTextField(owner, { owner = it.take(40) }, Modifier.fillMaxWidth(), label = { Text("Owner: name or call sign (and a contact, if you want it public)") }, singleLine = true)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(lat, { lat = it.take(12) }, Modifier.weight(1f), label = { Text("Latitude") }, singleLine = true)
        OutlinedTextField(lon, { lon = it.take(12) }, Modifier.weight(1f), label = { Text("Longitude") }, singleLine = true)
    }
    TextButton(onClick = {
        if (!Node.hasLocation(ctx)) return@TextButton
        val lm = ctx.getSystemService(android.location.LocationManager::class.java)
        lm.getProviders(true).mapNotNull { runCatching { lm.getLastKnownLocation(it) }.getOrNull() }.maxByOrNull { it.time }?.let {
            lat = "%.5f".format(java.util.Locale.ROOT, it.latitude); lon = "%.5f".format(java.util.Locale.ROOT, it.longitude)
        }
    }) { Text("Use this phone's position (stand at the mast)") }
    if ((s.txDbm) != 0 && s.heightDm > 0) Text("Transmit power ${s.txDbm} dBm (from the radio's settings).", style = MaterialTheme.typography.bodySmall)
    Row {
        TextButton(onClick = {
            val h = height.replace(',', '.').toDoubleOrNull() ?: 0.0
            val g = gain.replace(',', '.').toDoubleOrNull() ?: 0.0
            Node.send(Cmd.setSite((h * 10).toInt().coerceIn(0, 65535), (g * 2).toInt().coerceIn(-128, 127), owner.trim()))
            val la = lat.replace(',', '.').toDoubleOrNull(); val lo = lon.replace(',', '.').toDoubleOrNull()
            if (h > 0 && la != null && lo != null) {
                // A site's position is shared precisely: it is a mast, not a person.
                Node.send(Cmd.setSharing(3, (la * 1e7).toInt(), (lo * 1e7).toInt(), sharing?.telemetry ?: true, sharing?.moves ?: false, sharing?.carry ?: false))
                Node.send(Cmd.getSharing())
            }
            Node.send(Cmd.getSite()); Node.send(Cmd.announce())
        }) { Text("Save") }
        if (s.heightDm > 0) TextButton(onClick = { Node.send(Cmd.setSite(0, 0, "")); Node.send(Cmd.getSite()) }) { Text("Not a fixed node") }
    }
}
