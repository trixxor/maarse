package dk.maarse.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Hub
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.Map
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.People
import androidx.compose.material.icons.outlined.QrCode2
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.PinDrop
import androidx.compose.material.icons.outlined.Public
import androidx.compose.material.icons.outlined.Router
import androidx.compose.material.icons.outlined.Science
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Timeline
import androidx.compose.material.icons.outlined.SettingsInputAntenna
import androidx.compose.material.icons.outlined.Smartphone
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dk.maarse.app.Cmd
import dk.maarse.app.Conn
import dk.maarse.app.HostFiles
import dk.maarse.app.Mode
import dk.maarse.app.Pairing
import dk.maarse.app.ModemBridge
import dk.maarse.app.Node
import dk.maarse.app.UsbRadio
import dk.maarse.app.PRECISION
import dk.maarse.app.PersonState
import dk.maarse.app.R
import dk.maarse.app.Sounds
import dk.maarse.app.hex
import dk.maarse.app.tr
import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.GlobalScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** The "Me" side of the app: connection choices, the Settings pages, and the first-start screens. */

// ---------- switching mode ----------

private data class ModeChoice(val mode: Mode, val icon: ImageVector, val title: String, val text: String)

private val CHOICES = listOf(
    ModeChoice(Mode.PHONE, Icons.Outlined.Smartphone, "This phone is the node", "Recommended. Works over the internet; add your radio for LoRa. Your own address and account."),
    ModeChoice(Mode.BLE, Icons.Outlined.Router, "Through my radio only", "The radio over Bluetooth or USB is the node. No internet needed; fewer features."),
    ModeChoice(Mode.REMOTE, Icons.Outlined.Computer, "My home computer", "Follow the maarse-host on your PC (on Wi-Fi or over VPN) with its access key."),
)

/** The same three ways, worded for the first start. */
private val FIRST_CHOICES = listOf(
    ModeChoice(Mode.PHONE, Icons.Outlined.Smartphone, "On this phone", "Recommended. Må:rse runs here and uses the internet. A radio can be added any time."),
    ModeChoice(Mode.BLE, Icons.Outlined.Router, "Through my radio", "A Må:rse radio and this phone work together over Bluetooth."),
    ModeChoice(Mode.REMOTE, Icons.Outlined.Computer, "Follow my computer", "Shows what runs on a computer of yours."),
)

private val SERVER_CHOICE = ModeChoice(Mode.SERVER, Icons.Outlined.Dns, "Server on this phone",
    "An old phone on Wi-Fi and a charger as a backbone node and post office. Stops when Wi-Fi or power goes.")

@Composable
private fun ModeCard(c: ModeChoice, on: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp))
            .border(BorderStroke(if (on) 2.dp else 1.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant), RoundedCornerShape(16.dp))
            .background(if (on) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer)
            .selectable(selected = on, role = Role.RadioButton, onClick = onClick).padding(14.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Box(Modifier.size(40.dp).clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.primaryContainer), contentAlignment = Alignment.Center) {
            Icon(c.icon, null, tint = MaterialTheme.colorScheme.onPrimaryContainer)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(c.title, fontWeight = FontWeight.SemiBold)
            Text(c.text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (on) Icon(Icons.Default.Check, "Chosen", tint = MaterialTheme.colorScheme.primary)
    }
}

/** The radio as a LoRa modem for a node that runs on this phone (phone node or server): one switch, or a way to choose the radio first. */
@Composable
private fun ModemRow(radio: String?, on: Boolean, onChange: (Boolean) -> Unit, choose: () -> Unit) {
    val cable = UsbRadio.isUsb(Node.prefs.bleAddress)
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            Text("Use my radio as LoRa modem")
            Text(radio?.let { "$it · " + if (cable) "over USB" else "over Bluetooth" } ?: "Choose a radio first", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (radio != null && on && !dk.maarse.app.ModemBridge.connected) Text("Radio not connected. LoRa is not used.", style = MaterialTheme.typography.bodySmall, color = Amber)
        }
        if (radio == null) TextButton(onClick = choose, modifier = Modifier.heightIn(min = 48.dp)) { Text("Choose") }
        else {
            TextButton(onClick = choose, modifier = Modifier.heightIn(min = 48.dp)) { Text("Change") }
            Switch(on, onChange)
        }
    }
}

/** The connection choices, used by the sheet and the first-start guide. `advanced` adds the server mode. */
@Composable
fun ModeChooser(advanced: Boolean = false, first: Boolean = false, onConnected: () -> Unit) {
    val ctx = LocalContext.current
    val conn by Node.conn.collectAsState()
    // First start: the recommended choice; later: what is in use.
    var mode by remember { mutableStateOf(if (!Node.prefs.onboarded || (conn.mode == Mode.SERVER && !advanced)) Mode.PHONE else conn.mode) }
    var refusal by remember { mutableStateOf<String?>(null) }
    var picking by remember { mutableStateOf(false) }
    var radio by remember { mutableStateOf(Node.prefs.bleName) }
    var remote by remember { mutableStateOf(Node.prefs.remoteAddr) }
    var key by remember { mutableStateOf(Node.prefs.remoteKey) }
    var modem by remember { mutableStateOf(ModemBridge.enabled(ctx)) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        (if (first) FIRST_CHOICES else if (advanced) CHOICES + SERVER_CHOICE else CHOICES).forEach { c ->
            ModeCard(c, mode == c.mode) { mode = c.mode }
            // The radio as a LoRa modem belongs to "this phone is the node", so it sits right under it: adding a radio
            // to the phone must not look like picking another way to connect. Not on the first start: asked once, later.
            if (c.mode == Mode.PHONE && mode == Mode.PHONE && !first) ModemRow(radio, modem, { modem = it }) { picking = true }
        }
        when (mode) {
            Mode.PHONE -> {}
            Mode.BLE -> Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(radio?.let { tr("Radio: {0}", it) } ?: "No radio chosen yet", Modifier.weight(1f))
                TextButton(onClick = { picking = true }, modifier = Modifier.heightIn(min = 48.dp)) { Text(if (radio == null) "Choose radio" else "Change radio") }
            }
            Mode.REMOTE -> PairComputer(remote, key, advanced,
                onAddress = { remote = it; Node.prefs.remoteAddr = it },
                onKey = { key = it; Node.prefs.remoteKey = it },
                onPaired = { remote = Node.prefs.remoteAddr; key = Node.prefs.remoteKey })
            Mode.SERVER -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                ModemRow(radio, modem, { modem = it }) { picking = true }
                Text("Needs Wi-Fi and a charger. The phone's own Wi-Fi address is used unless you set another under Internet and sharing. For people outside your home network, open port 4242 in the router. Admin dashboard on port 8080.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        val ready = when (mode) { Mode.BLE -> radio != null; Mode.REMOTE -> remote.isNotBlank(); else -> true }
        Button(
            onClick = {
                refusal = null
                if (mode == Mode.SERVER && !HostFiles.serverConditionsMet(ctx)) { refusal = "Server mode needs Wi-Fi and a charger."; return@Button }
                // The host reads the modem setting at start: set it first.
                val changed = (mode == Mode.PHONE || mode == Mode.SERVER) && radio != null && ModemBridge.enabled(ctx) != modem
                if (changed) ModemBridge.configure(ctx, modem)
                Node.start(mode)
                if (changed) Node.restartHost()
                onConnected()
            },
            enabled = ready, modifier = Modifier.fillMaxWidth().height(48.dp),
        ) { Text(if (conn.state != Conn.State.OFF && conn.mode == mode) "Reconnect" else "Connect") }
        refusal?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        if (conn.state != Conn.State.OFF) TextButton(onClick = { Node.stop(); onConnected() }, modifier = Modifier.align(Alignment.CenterHorizontally).heightIn(min = 48.dp)) { Text("Disconnect") }
    }
    if (picking) BlePicker { addr, name ->
        picking = false
        if (addr == null) return@BlePicker
        Node.prefs.bleAddress = addr; Node.prefs.bleName = name; radio = name
        // The way that is in use takes the chosen radio at once. A way that is not in use yet waits for "Connect":
        // choosing a radio never switches how the phone connects.
        if (Node.prefs.onboarded && mode == conn.mode) {
            // For a phone that is the node, choosing a radio means: use it as the LoRa modem.
            val turnOn = (mode == Mode.PHONE || mode == Mode.SERVER) && !ModemBridge.enabled(ctx)
            if (turnOn) { ModemBridge.configure(ctx, true); modem = true }
            Node.start(mode)
            if (turnOn) Node.restartHost()
        }
    }
}

/**
 * Links this phone to a computer that runs Må:rse. The computer is found on the network and shows a six-digit code;
 * nobody types an address or a key. The manual way stays behind "Type the address and key instead".
 * Same steps and words as the PC web client's "My devices".
 */
@Composable
private fun PairComputer(address: String, key: String, advanced: Boolean, onAddress: (String) -> Unit, onKey: (String) -> Unit, onPaired: () -> Unit) {
    val ctx = LocalContext.current
    val found by Pairing.found.collectAsState()
    val searching by Pairing.searching.collectAsState()
    var code by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }
    var manual by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    val main = remember { android.os.Handler(android.os.Looper.getMainLooper()) }
    DisposableEffect(Unit) { Pairing.start(ctx); onDispose { Pairing.stop() } }
    val paired = key.contains('.') && address.isNotBlank()
    fun link(host: String, c: String) {
        busy = true; message = null
        Pairing.enroll(host, c, android.os.Build.MODEL ?: "Phone") { r ->
            main.post {
                busy = false
                when (r) {
                    Pairing.Result.Ok -> { code = ""; message = "Linked. The computer approved this phone."; onPaired() }
                    Pairing.Result.BadCode -> message = "The code is wrong or has run out. Ask the computer for a new one."
                    Pairing.Result.Full -> message = "That computer already has as many devices as it allows. Remove one on the computer first."
                    is Pairing.Result.Failed -> message = r.reason
                }
            }
        }
    }
    val scan = androidx.activity.compose.rememberLauncherForActivityResult(com.journeyapps.barcodescanner.ScanContract()) { r ->
        r.contents?.let { text ->
            val parsed = Pairing.parseLink(text)
            if (parsed == null) message = "That is not the code of a computer."
            else { onAddress(parsed.first); link(parsed.first, parsed.second) }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (paired) Text("Linked to $address. This phone has its own key, so the computer can remove it later without touching other devices.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(if (found.isEmpty()) (if (searching) "Looking for your computer on this network…" else "No computer found on this network.") else "Found on this network",
            style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        found.forEach { f ->
            TextButton(onClick = { onAddress(f.address); message = null }, modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(f.name, fontWeight = if (address == f.address) FontWeight.Bold else FontWeight.Normal)
                    Text(f.address, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (address == f.address) Icon(Icons.Filled.Check, contentDescription = "Chosen")
            }
        }
        if (address.isNotBlank() && !paired || found.any { it.address == address }) {
            OutlinedTextField(code, { v -> code = v.filter(Char::isDigit).take(6); message = null }, Modifier.fillMaxWidth(), singleLine = true,
                label = { Text("Six-digit code shown on the computer") },
                keyboardOptions = KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.NumberPassword))
            Button(
                onClick = { link(address, code) },
                enabled = code.length == 6 && !busy, modifier = Modifier.fillMaxWidth().height(48.dp),
            ) { Text(if (busy) "Linking…" else "Link to this computer") }
        }
        TextButton(onClick = {
            scan.launch(com.journeyapps.barcodescanner.ScanOptions().setPrompt("Scan the code shown on the computer").setBeepEnabled(false).setOrientationLocked(false))
        }, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Scan the QR code on the computer") }
        message?.let { Text(it, color = if (it.startsWith("Linked")) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error) }
        TextButton(onClick = { manual = !manual }, modifier = Modifier.heightIn(min = 48.dp)) { Text(if (manual) "Hide" else "Type the address and key instead") }
        if (manual || advanced && address.isNotBlank() && !paired) {
            OutlinedTextField(address, onAddress, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Address, e.g. 192.168.1.20:8080") })
            OutlinedTextField(key, onKey, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Emergency access key (in access-key.txt on the computer)") })
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConnectionSheet(onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = MaterialTheme.colorScheme.surface) {
        // imePadding first, so the keyboard never covers the address and key fields of the home computer.
        Column(Modifier.imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("How this phone connects", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
            Text("You can change this any time. Your chats and your account stay.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(6.dp))
            ModeChooser(advanced = true, onConnected = onDismiss)
        }
    }
}

// ---------- you ----------

/** Which settings view is shown: Simple (a few settings, guided) or Advanced (every setting). Kept in the preferences. */
object SettingsView {
    var advanced by mutableStateOf(Node.prefs.settingsAdvanced)
        private set
    fun set(v: Boolean) { advanced = v; Node.prefs.settingsAdvanced = v }
}

/** The menu at the top of Settings (the three dots): choose Simple or Advanced. */
@Composable
fun SettingsViewMenu() {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }, modifier = Modifier.size(48.dp)) { Icon(Icons.Filled.MoreVert, "More options") }
        androidx.compose.material3.DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            Text("Settings view", Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
            listOf(false to ("Simple" to "A few settings, guided"), true to ("Advanced" to "Every setting")).forEach { (adv, t) ->
                androidx.compose.material3.DropdownMenuItem(
                    text = { Column { Text(t.first, fontWeight = FontWeight.SemiBold); Text(t.second, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) } },
                    leadingIcon = { if (SettingsView.advanced == adv) Icon(Icons.Filled.Check, null) else Spacer(Modifier.size(24.dp)) },
                    onClick = { SettingsView.set(adv); open = false },
                    modifier = Modifier.heightIn(min = 56.dp),
                )
            }
        }
    }
}

/**
 * Settings, Simple view: a status card that says whether all is well, then only what an ordinary person needs.
 * Everything else is under Advanced (the menu at the top).
 */
/** Kept outside the screen, so that coming back from a page does not jump to the top. */
private val meScroll = androidx.compose.foundation.ScrollState(0)

/** One row of the You place: [words] are also searched, so that "battery" or "firmware" finds Radio. */
private class YouRow(
    val title: String, val sub: String, val icon: androidx.compose.ui.graphics.vector.ImageVector, val words: String,
    val color: Long, val open: () -> Unit,
)

/**
 * The You place: me on top, then whether all is well, the things used now and then, and under "More" the rest.
 * The Simple view hides tools and the settings a person who only writes messages never needs.
 */
@Composable
fun MeScreen(nav: Nav) {
    val ctx = LocalContext.current
    val me by Node.me.collectAsState()
    val p by Node.person.collectAsState()
    val conn by Node.conn.collectAsState()
    val off by Node.offline.collectAsState()
    val advanced = SettingsView.advanced
    val hostPage = conn.mode == Mode.PHONE || conn.mode == Mode.SERVER
    val ok = conn.state == Conn.State.ONLINE && !off
    var query by remember { mutableStateOf("") }
    val myKey by Node.myKey.collectAsState()
    var showQr by remember { mutableStateOf(false) }
    val card = contactCard(me?.addr, myKey)
    if (showQr && card != null) ContactCardDialog(card) { showQr = false }
    fun page(x: MePage) = { nav.go(Screen.Page(x)) }

    val status = listOf(
        YouRow("Network", if (ok) "All good" else conn.text.ifBlank { "Not connected" }, Icons.Outlined.Hub,
            "mesh status backbone alerts neighbours troubleshooting ping traffic log role regions", color = 0xFF7FD1A5, open = page(MePage.NETHOME)),
    )
    val main = listOf(
        YouRow("Radio", connectionSummary(), Icons.Outlined.Wifi, "connection bluetooth usb firmware tones battery gps", color = 0xFF7FD1A5, open = page(MePage.RADIOHOME)),
        YouRow("Account and devices", when {
            p?.state != PersonState.MEMBER -> "One address for your phone, PC and more"
            p!!.devices.count { !it.second } == 1 -> tr("1 device")
            else -> tr("{0} devices", p!!.devices.count { !it.second })
        }, Icons.Outlined.Computer, "backup restore words link computer pair", color = 0xFF8AB4F8, open = page(MePage.ACCOUNT)),
        YouRow("Notifications and sounds", soundSummary(ctx), Icons.Outlined.Notifications, "alerts messages channels tone", color = 0xFFF2A3A3, open = page(MePage.APP)),
        YouRow("Appearance and language", "Language, keep running in the background", Icons.Outlined.Public, "sprog language battery background", color = 0xFFE0B35C, open = page(MePage.APPEARANCE)),
    )
    val more = buildList {
        if (advanced) add(YouRow("Tools", "Find radios, coverage, safety", Icons.Outlined.Science,
            "are you ok sight fox hunt antenna aiming range walk war driving spectrum recordings repeaters", color = 0xFFE0B35C, open = page(MePage.EXPERIMENTAL)))
        add(YouRow("MeshCore", "Separate identity and radio network", Icons.Outlined.SettingsInputAntenna,
            "sending settings repeater admin", color = 0xFFB3A8FF, open = page(MePage.MESHCORE)))
        if (advanced && hostPage) add(YouRow("Internet and sharing", "Backbone, peers, mail for others, keys", Icons.Outlined.Dns, "host internet", color = 0xFF8AB4F8, open = page(MePage.HOST)))
        if (advanced) add(YouRow("Your pages", "Pages others can open from this phone (repeater or anchor only)", Icons.Outlined.Public, "bbs", color = 0xFFC3CBC6, open = page(MePage.SHARE_PAGES)))
        add(YouRow("Connected apps", if (Node.prefs.atak) "ATAK: on" else "ATAK: off", Icons.Outlined.Map, "atak", color = 0xFFC3CBC6, open = page(MePage.ATAK)))
        add(YouRow("Share Må:rse with another phone", "Pass the app on, no internet needed", Icons.Outlined.Share, "apk send", color = 0xFFC3CBC6, open = page(MePage.SHARE_APP)))
    }

    @Composable
    fun rows(list: List<YouRow>, extra: (@Composable () -> Unit)? = null) {
        Group {
            list.forEachIndexed { i, r ->
                GroupRow(r.title, r.sub, last = i == list.lastIndex && extra == null, leading = { ColorIcon(r.icon, androidx.compose.ui.graphics.Color(r.color)) }) { r.open() }
            }
            extra?.invoke()
        }
    }

    Column(Modifier.fillMaxSize().verticalScroll(meScroll).imePadding().padding(bottom = 24.dp)) {
        OutlinedTextField(
            query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), singleLine = true,
            placeholder = { Text("Search settings") }, leadingIcon = { Icon(Icons.Default.Search, null) }, shape = RoundedCornerShape(24.dp),
        )
        val q = query.trim()
        if (q.isNotEmpty()) {
            val found = (status + main + more).filter { r -> "${tr(r.title)} ${r.title} ${r.words}".contains(q, ignoreCase = true) }
            if (found.isEmpty()) Hint("Nothing found.") else { Spacer(Modifier.height(8.dp)); rows(found) }
            return@Column
        }
        Row(
            Modifier.padding(horizontal = 16.dp, vertical = 4.dp).fillMaxWidth().clip(RoundedCornerShape(18.dp))
                .background(MaterialTheme.colorScheme.surfaceContainer).clickable { nav.go(Screen.Page(MePage.NODE)) }.padding(16.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            MeAvatar(56.dp) { nav.go(Screen.Page(MePage.NODE)) }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(me?.name?.takeIf { it.isNotBlank() } ?: "No name yet", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("Name and position", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (card != null) IconButton(onClick = { showQr = true }, modifier = Modifier.size(48.dp)) { Icon(Icons.Outlined.QrCode2, "My QR code") }
            else Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.outline)
        }
        Spacer(Modifier.height(8.dp))
        rows(status)
        Spacer(Modifier.height(12.dp))
        rows(main)
        GroupTitle("More")
        rows(more)
        if (!advanced) Row(Modifier.fillMaxWidth().clickable { SettingsView.set(true) }.heightIn(min = 48.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Need more control? Show all settings", color = MaterialTheme.colorScheme.primary)
        }
        Hint("Må:rse " + ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName)
    }
}

/** The Radio page: how the phone reaches its radio and everything about that radio. */
@Composable
private fun RadioHome(go: (MePage) -> Unit, onConnect: () -> Unit) {
    val conn by Node.conn.collectAsState()
    val stats by Node.stats.collectAsState()
    val tones by dk.maarse.app.Tones.state.collectAsState()
    var guide by remember { mutableStateOf(false) }
    if (guide) SetupGuideDialog { guide = false }
    val online = conn.state == Conn.State.ONLINE
    Column(
        Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth().clip(RoundedCornerShape(18.dp))
            .background(if (online) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.tertiaryContainer).padding(16.dp),
    ) {
        Text(if (online) "Connected" else "Not connected", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
        Text(if (conn.mode == Mode.BLE) "Your phone talks to the radio; the radio is the node." else "With the phone or computer as the node, a radio is only its antenna.",
            style = MaterialTheme.typography.bodyMedium)
    }
    GroupTitle(if (conn.mode == Mode.BLE) "This radio" else "Radio")
    Group {
        GroupRow("Connection", connectionSummary(), leading = { RowIcon(Icons.Outlined.Wifi) }) { onConnect() }
        GroupRow("Battery and temperature", stats[85]?.let { "$it %" } ?: "History and time left", leading = { RowIcon(Icons.Outlined.Memory) }) { go(MePage.X_POWER) }
        GroupRow("GPS", stats[103]?.let { tr("{0} satellites in use", it) } ?: "Satellites, sky view, height, speed", leading = { RowIcon(Icons.Outlined.PinDrop) }) { go(MePage.X_GPS) }
        if (tones.kinds != null) GroupRow("Radio tones", "What the radio's beeper plays", leading = { RowIcon(Icons.Outlined.Notifications) }) { go(MePage.TONES) }
        GroupRow("Firmware", "Update your radios over USB, Bluetooth or Wi-Fi", last = true, leading = { RowIcon(Icons.Outlined.Memory) }) { go(MePage.FIRMWARE) }
    }
    GroupTitle("A new radio")
    Group {
        if (conn.mode == Mode.BLE && conn.state == Conn.State.ONLINE)
            GroupRow("Set up this radio", "What it does, a name, where it stands", leading = { RowIcon(Icons.Outlined.Tune) }) { guide = true }
        GroupRow("New radio by cable", "Put Må:rse on a board in the phone's USB port", last = true, leading = { RowIcon(Icons.Outlined.Memory) }) { go(MePage.FLASH) }
    }
}

/** What belongs to MeshCore besides its setup: how it sends, and the repeaters one can log in to. */
@Composable
private fun MeshCoreMore(onNode: () -> Unit) {
    val meshcore by Node.meshcoreAccess.collectAsState()
    var sending by remember { mutableStateOf(false) }
    var repeaters by remember { mutableStateOf(false) }
    if (meshcore.key == null) return
    GroupTitle("Sending and repeaters")
    Group {
        GroupRow("Sending settings",
            tr("{0} byte path hash", meshcore.radio.hashSize) + (if (meshcore.radio.scope.isEmpty()) " · " + tr("no region") else " · " + meshcore.radio.scope.split(",").joinToString(", ") { "#$it" }),
            leading = { RowIcon(Icons.Outlined.Tune, meshcore = true) }) { sending = true }
        GroupRow("Repeater admin", "Status and settings of a repeater you can log in to", last = true,
            leading = { RowIcon(Icons.Outlined.Router, meshcore = true) }) { repeaters = true }
    }
    if (sending) SendingSheet(meshcore.radio) { sending = false }
    if (repeaters) RepeaterSheet(onNode, meshcore.nodes) { repeaters = false }
}

/** Path hash size and region scope for everything this account sends over MeshCore. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SendingSheet(radio: Node.McRadio, onDismiss: () -> Unit) {
    var size by remember { mutableIntStateOf(radio.hashSize.coerceIn(1, 3)) }
    var region by remember { mutableStateOf(radio.scope) }
    var error by remember { mutableStateOf("") }
    var saving by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = MaterialTheme.colorScheme.surface) {
        Column(Modifier.imePadding().verticalScroll(rememberScrollState()).padding(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Sending settings", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                NetworkTag()
            }
            Text("Path hash size", Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            SegmentedTabs(listOf("1 byte", "2 bytes", "3 bytes"), size - 1, { size = it + 1 })
            OutlinedTextField(
                region, { region = it.replace(" ", "").replace("#", "") }, Modifier.padding(horizontal = 16.dp).fillMaxWidth(), singleLine = true,
                label = { Text("Regions, e.g. dk,dk-nordjylland") },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            )
            Text("2 or 3 bytes need repeaters that support it. A region makes only repeaters with that region pass your messages on. With several regions, each message is sent once per region.",
                Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (error.isNotEmpty()) Text(error, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            Button(
                onClick = {
                    if (region.isNotEmpty() && (region.split(",").size > 8 || !region.split(",").all { Regex("[A-Za-z0-9-]{1,24}").matches(it) })) {
                        error = "Up to 8 regions, separated by commas. A region uses letters, digits and -, up to 24 characters."
                    } else {
                        error = ""; saving = true
                        scope.launch {
                            val answer = Node.mcCall("set-radio:$size:${region.toByteArray().hex()}")
                            saving = false
                            if (answer?.radio?.hashSize == size && answer.radio.scope == region) { Node.mcAsk("overview"); onDismiss() }
                            else error = "Not saved. The backbone server did not accept it: it probably needs updating to the newest version."
                        }
                    }
                },
                enabled = !saving, modifier = Modifier.padding(horizontal = 16.dp).fillMaxWidth().height(48.dp),
            ) { Text(if (saving) "Saving…" else "Save") }
        }
    }
}

/** The repeaters (and rooms and sensors) your MeshCore radio hears. Opening one shows its page; logging in happens there. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RepeaterSheet(onNode: () -> Unit, nodes: List<Node.McNode>, onDismiss: () -> Unit) {
    val list = nodes.filter { it.type in 2..4 }.sortedWith(compareBy({ it.hops }, { it.name }))
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = MaterialTheme.colorScheme.surface) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Repeater admin", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                NetworkTag()
            }
            Hint("Choose a repeater, room or sensor. You log in on its page with its own password; nothing is sent until you do.")
            if (list.isEmpty()) Hint("None heard yet. Repeaters your MeshCore radio hears show up here.")
            Group {
                list.forEachIndexed { i, n ->
                    GroupRow(n.name.ifBlank { n.key.take(8) },
                        tr(when (n.type) { 3 -> "Room"; 4 -> "Sensor"; else -> "Repeater" }) + " · " + (if (n.hops == 0) tr("direct") else if (n.hops == 1) tr("1 hop") else tr("{0} hops", n.hops)),
                        last = i == list.lastIndex, leading = { RowIcon(Icons.Outlined.Router, meshcore = true) },
                    ) {
                        McNav.node = n.key; McNav.nodeMode = true
                        onNode()
                        onDismiss()
                    }
                }
            }
        }
    }
}

@Composable
fun MePageContent(p: MePage, onNet: (NetPage) -> Unit = {}, onConnect: () -> Unit = {}, onRepeaterNode: () -> Unit = {}, go: (MePage) -> Unit = {}) {
    val conn by Node.conn.collectAsState()
    val me by Node.me.collectAsState()
    // The network page scrolls by itself.
    if (p == MePage.NETHOME) {
        NetworkScreen(onPage = onNet, onConnect = onConnect, onRole = { go(MePage.RADIO) }, onTrouble = { go(MePage.TROUBLE) })
        return
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).imePadding().padding(bottom = 24.dp)) {
        when (p) {
            MePage.ACCOUNT -> if (me != null) { AccountSection(); FollowersSection() } else Hint("Connect first.")
            MePage.MESHCORE -> if (me == null) Hint("Connect first.") else {
                val account by Node.person.collectAsState()
                if (account != null && account?.state != PersonState.MEMBER) {
                    // MeshCore proves access with the account: set that up first, right here.
                    Hint(Node.meshcoreAccountNote() ?: "MeshCore needs an account.")
                    AccountSection()
                } else { MeshCoreAccessSection(setup = true); MeshCoreMore(onRepeaterNode) }
            }
            MePage.NODE -> if (me != null) NodeSection() else Hint("Connect first.")
            MePage.RADIO -> if (me != null) NodeSection(radioPart = true) else Hint("Connect first.")
            MePage.APP -> {
                AppSection()
                val tones by dk.maarse.app.Tones.state.collectAsState()
                if (tones.kinds != null) {
                    GroupTitle("Radio tones")
                    Group { GroupRow("Radio tones", "What the radio's beeper plays", last = true, leading = { RowIcon(Icons.Outlined.Notifications) }) { go(MePage.TONES) } }
                }
            }
            MePage.APPEARANCE -> { GroupTitle("Appearance and language"); Group { LanguageRow(); BackgroundRow(last = true) } }
            MePage.ATAK -> AtakSection()
            MePage.FIRMWARE -> FirmwareSection()
            MePage.FLASH -> FlashSection()
            MePage.TONES -> TonesSection()
            MePage.EXPERIMENTAL -> ExperimentalMenu(go)
            MePage.RADIOHOME -> RadioHome(go, onConnect)
            MePage.TROUBLE -> TroubleMenu(go)
            MePage.NETHOME -> {}
            MePage.WARDRIVING -> WarDrivingPage(onFound = { go(MePage.WAR_FOUND) })
            MePage.WAR_FOUND -> WarFoundPage()
            MePage.X_POWER -> PowerPage()
            MePage.X_NEIGHBOURS -> NeighbourSignalPage()
            MePage.X_GPS -> GpsPage()
            MePage.X_PING -> PingPage()
            MePage.X_CRAWL -> CrawlPage()
            MePage.X_DHT -> DhtPage()
            MePage.X_SIGHT -> SightPage(go)
            MePage.X_AIM -> AimPage()
            MePage.X_WALK -> RangeWalkPage()
            MePage.X_FOX -> FoxHuntPage()
            MePage.X_OK -> AreYouOkPage()
            MePage.X_JOURNEY -> JourneyPage()
            MePage.TRAFFIC -> TrafficPage()
            MePage.BATCH -> RepeaterBatchPage()
            MePage.SHARE_PAGES -> SharePagesPage()
            MePage.SHARE_APP -> ShareAppPage()
            MePage.X_SPECTRUM -> SpectrumPage(go)
            MePage.X_RECORDINGS -> RecordingsPage()
            MePage.HOST -> when (conn.mode) {
                Mode.PHONE -> HostSection(server = false)
                Mode.SERVER -> HostSection(server = true)
                else -> Hint("Host settings are for the phone node and server mode.")
            }
        }
    }
}

// ---------- first start ----------

/** The name typed in the first-start guide, before the node is running. It is sent as soon as the node has an address. */
@OptIn(DelicateCoroutinesApi::class)
private fun sendNameWhenReady(name: String) {
    if (name.isBlank()) return
    GlobalScope.launch {
        withTimeoutOrNull(120_000) { Node.me.first { it != null } } ?: return@launch
        Node.send(Cmd.setName(name.trim())); Node.send(Cmd.getName()); Node.send(Cmd.announce())
    }
}

/** Three short steps: welcome, what to call you, how this phone connects (the recommended choice is chosen). */
@Composable
fun Welcome(nav: Nav) {
    var step by remember { mutableIntStateOf(0) }
    var name by remember { mutableStateOf("") }
    var keepFirmware by remember { mutableStateOf(Node.prefs.keepFirmware) }
    BackHandler(enabled = step > 0) { step-- }
    val title = listOf("Welcome to Må:rse", "What should we call you?", "How will you use Må:rse?")[step]
    val text = listOf(
        "With or without the internet. Må:rse uses the internet when it is there and radio when it is not.",
        "This is what others see next to your address. You need a name to continue. You can change it later.",
        "Most people choose the first one. You can change it any time.",
    )[step]
    val ctxOfApp = LocalContext.current
    fun finish() {
        Node.prefs.onboarded = true
        Node.prefs.keepFirmware = keepFirmware
        if (keepFirmware) dk.maarse.app.FirmwareLibrary.update(ctxOfApp)
        nav.home()
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        // Progress: three dots, the steps done and the current one filled.
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (i in 0..2) Box(Modifier.weight(1f).height(4.dp).clip(CircleShape).background(if (i <= step) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant))
        }
        Spacer(Modifier.height(8.dp))
        Box(Modifier.size(64.dp).clip(RoundedCornerShape(16.dp)).background(Green), contentAlignment = Alignment.Center) {
            when (step) {
                0 -> Icon(painterResource(R.drawable.ic_stat), null, Modifier.size(40.dp), tint = androidx.compose.ui.graphics.Color.White)
                1 -> Icon(Icons.Outlined.People, null, Modifier.size(34.dp), tint = androidx.compose.ui.graphics.Color.White)
                else -> Icon(Icons.Outlined.Wifi, null, Modifier.size(34.dp), tint = androidx.compose.ui.graphics.Color.White)
            }
        }
        Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Text(text, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        when (step) {
            0 -> {
                val ctx = LocalContext.current
                Text("Language", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(12.dp)).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    (listOf(dk.maarse.app.I18n.Lang("en", "English")) + dk.maarse.app.I18n.languages).forEach { l ->
                        val on = dk.maarse.app.I18n.active == l.code
                        androidx.compose.material3.Surface(Modifier.weight(1f).heightIn(min = 44.dp).clickable { dk.maarse.app.I18n.setChoice(ctx, l.code) }, shape = RoundedCornerShape(9.dp), color = if (on) MaterialTheme.colorScheme.surface else MaterialTheme.colorScheme.surfaceVariant) {
                            Box(contentAlignment = Alignment.Center) { androidx.compose.material3.Text(l.name, fontWeight = FontWeight.SemiBold, color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface) }
                        }
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f)) {
                        Text("What you can do", fontWeight = FontWeight.SemiBold)
                        for (x in listOf("Send messages without the internet", "Reach people far away through the net", "See nodes and coverage on a map")) Text("• " + tr(x), style = MaterialTheme.typography.bodySmall)
                    }
                    Column(Modifier.weight(1f)) {
                        Text("What you cannot do", fontWeight = FontWeight.SemiBold)
                        for (x in listOf("Reach someone who is out of range of every radio and has no internet", "Send large files quickly over radio")) Text("• " + tr(x), style = MaterialTheme.typography.bodySmall)
                    }
                }
                Hint("Filled in from this device's language. You can change it later.")
                Group {
                    SwitchRow("Keep radio firmware on this phone", "About 7 MB. Then a radio can be set up by cable without internet. You can change it later.", keepFirmware, last = true) { keepFirmware = it }
                }
            }
            1 -> {
                OutlinedTextField(
                    name, { name = it.take(24) }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Your name") },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next), keyboardActions = KeyboardActions(onNext = { if (name.isNotBlank()) step = 2 }),
                )
                Hint("Anyone can pick any name, so it is a hint, not a proof.")
            }
            2 -> ModeChooser(first = true, onConnected = {
                sendNameWhenReady(name)
                Node.prefs.personName = name.trim()
                finish()
                // The radio is asked once. "Through my radio" chose it right here, so open its guide at once;
                // the other ways go on to the account and then ask about a radio.
                if (Node.prefs.mode == Mode.BLE) { GuideRequest.pending = true; nav.home(Tab.YOU); nav.go(Screen.Page(MePage.NETHOME)) } else nav.go(Screen.WelcomeAccount)
            })
        }
        if (step < 2) Button(onClick = { step++ }, enabled = step != 1 || name.isNotBlank(), modifier = Modifier.fillMaxWidth().height(48.dp)) { Text(if (step == 0) "Get started" else "Continue") }
    }
}

@Composable
fun WelcomeAccount(nav: Nav) {
    val me by Node.me.collectAsState()
    val account by Node.person.collectAsState()
    // The node takes a while to start the first time: show a splash, with nothing to press, until it answers.
    if (me == null) { StartSplash(); return }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(vertical = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Your account", Modifier.padding(horizontal = 24.dp), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Text("Create your account, or link this phone to the one on your computer.",
            Modifier.padding(horizontal = 24.dp), style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (me == null) Hint("Starting the node…") else {
            // The name was asked in the first step; ask again only when it is still empty.
            if (me?.name.isNullOrBlank()) {
                var name by remember { mutableStateOf("") }
                GroupTitle("Your name")
                Card2 {
                    Text("Shown to others next to your address.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        OutlinedTextField(name, { name = it.take(24) }, Modifier.weight(1f), singleLine = true, label = { Text("Name") })
                        TextButton(onClick = { Node.send(Cmd.setName(name.trim())); Node.send(Cmd.getName()) }, modifier = Modifier.heightIn(min = 48.dp)) { Text("Save") }
                    }
                }
            }
            AccountSection(titled = false)
        }
        Spacer(Modifier.height(8.dp))
        Button(onClick = { nav.go(Screen.WelcomeShare) }, modifier = Modifier.padding(horizontal = 24.dp).fillMaxWidth().height(48.dp)) {
            Text(if (account?.state == PersonState.NONE) "Later" else "Continue")
        }
        if (account?.state == PersonState.NONE) {
            Text("You can do this later under You → Account and devices. MeshCore needs an account.",
                Modifier.padding(horizontal = 24.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** Shown while the node starts for the first time. No button: the next step opens by itself. */
@Composable
private fun StartSplash() {
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Box(Modifier.size(88.dp).clip(RoundedCornerShape(22.dp)).background(Green), contentAlignment = Alignment.Center) {
            Icon(painterResource(R.drawable.ic_stat), null, Modifier.size(56.dp), tint = androidx.compose.ui.graphics.Color.White)
        }
        Spacer(Modifier.height(24.dp))
        Text("Starting Må:rse…", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Text("This takes a moment the first time.", Modifier.padding(top = 6.dp, bottom = 20.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        androidx.compose.material3.LinearProgressIndicator(Modifier.fillMaxWidth(0.5f))
    }
}

/** First start: Help the network. On by default; off is saved as --no-observe in this phone's settings.txt. */
@Composable
fun WelcomeShare(nav: Nav) {
    val ctx = LocalContext.current
    var share by remember { mutableStateOf(true) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().verticalScroll(rememberScrollState()).padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Help the network grow", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Text("A radio hears other radios. If you use one, share simple statistics about that with the shared network, so everyone can see where coverage is good and where it is missing.",
            style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Card2 {
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(Modifier.weight(1f)) {
                    Text("Share anonymous statistics", fontWeight = FontWeight.SemiBold)
                    Text("Recommended. You can change it later under You > Internet and sharing.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                androidx.compose.material3.Switch(share, { share = it })
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(Modifier.weight(1f)) {
                Text("Sent", fontWeight = FontWeight.SemiBold)
                for (x in listOf("Which packets were heard", "Type and size", "Signal strength", "Which repeaters they passed")) Text("• " + tr(x), style = MaterialTheme.typography.bodySmall)
            }
            Column(Modifier.weight(1f)) {
                Text("Never sent", fontWeight = FontWeight.SemiBold)
                for (x in listOf("Message text", "Your contacts", "Your own messages", "Your position")) Text("• " + tr(x), style = MaterialTheme.typography.bodySmall)
            }
        }
        Hint(if (share) "On. A moving device is shown by an address that changes every day." else "Off: nothing is sent. Må:rse works exactly the same.")
        Button(onClick = {
            if (!share) {
                val now = HostFiles.readSettings(ctx, false)
                if (now.lines().none { it.trim() == "--no-observe" }) HostFiles.writeSettings(ctx, false, now.trimEnd() + (if (now.isBlank()) "" else "\n") + "--no-observe\n")
            }
            nav.go(Screen.WelcomeRadio)
        }, modifier = Modifier.fillMaxWidth().height(48.dp)) { Text("Continue") }
    }
}

/** Last step of the first start: is there a radio? Yes opens the radio guide (over Bluetooth); not now goes to the chats. */
@Composable
fun WelcomeRadio(nav: Nav) {
    val ctx = LocalContext.current
    var yes by remember { mutableStateOf(true) }
    var picking by remember { mutableStateOf(false) }
    var radio by remember { mutableStateOf(Node.prefs.bleName) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Do you have a Må:rse radio?", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Text("A small LoRa radio, for example a Heltec or a WisMesh. With one, Må:rse also works where there is no internet.", style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        ModeCard(ModeChoice(Mode.BLE, Icons.Outlined.Router, "Yes, use it with this phone", "Recommended. The radio becomes this phone's antenna and the phone stays the node. Plug it in with a cable or choose it over Bluetooth."), yes) { yes = true }
        ModeCard(ModeChoice(Mode.PHONE, Icons.Outlined.Smartphone, "Not now", "Start with chats. You can set up a radio later under You › Radio."), !yes) { yes = false }
        if (yes) Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(radio?.let { tr("Radio: {0}", it) } ?: "No radio chosen yet", Modifier.weight(1f))
            TextButton(onClick = { picking = true }, modifier = Modifier.heightIn(min = 48.dp)) { Text(if (radio == null) "Choose radio" else "Change") }
        }
        Button(
            onClick = {
                if (yes) {
                    // The phone stays the node, so the radio is only its LoRa modem and has no role to choose here.
                    // (A stand-alone repeater is set up under Settings, with "Through my radio only".)
                    if (!ModemBridge.enabled(ctx)) { ModemBridge.configure(ctx, true); Node.restartHost() }
                }
                nav.home()
            },
            enabled = !yes || radio != null, modifier = Modifier.fillMaxWidth().height(48.dp),
        ) { Text(if (yes) "Use this radio" else "Open Må:rse") }
    }
    if (picking) BlePicker { addr, name ->
        picking = false
        if (addr != null) { Node.prefs.bleAddress = addr; Node.prefs.bleName = name; radio = name }
    }
}

/** One line for the Notifications row in Me: which kinds notify, the tones live on the page behind it. */
private fun soundSummary(ctx: android.content.Context): String {
    val on = listOf(Node.prefs.notifyMessages, Node.prefs.notifyChannels).count { it }
    return if (on == 2) tr("Direct and channels on") else if (on == 0) tr("Messages off") else tr("Some messages off")
}
