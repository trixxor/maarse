package dk.maarse.app.ui

import android.Manifest
import android.content.Context
import android.net.wifi.WifiManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.background
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.Sensors
import androidx.compose.material.icons.outlined.Wifi
import androidx.compose.material.icons.outlined.WifiOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.foundation.text.KeyboardOptions
import dk.maarse.app.Cmd
import dk.maarse.app.Conn
import dk.maarse.app.Node
import dk.maarse.app.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.material3.Text as RawText
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.material.icons.outlined.Group
import androidx.compose.material.icons.outlined.Laptop
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material3.Checkbox
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import dk.maarse.app.Ev
import dk.maarse.app.RegionLookup
import dk.maarse.app.CarMap
import dk.maarse.app.MapTiles
import dk.maarse.app.OfflineMap
import android.graphics.PointF
import android.view.MotionEvent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material3.HorizontalDivider
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.viewinterop.AndroidView
import org.maplibre.android.camera.CameraUpdateFactory
import org.maplibre.android.geometry.LatLng
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.min

/**
 * Set up a radio: the guided setup of the radio attached over Bluetooth. Ten steps in five phases, then the run with
 * read-back checks. The same steps and words as the web client (maarse-client, `<setup-guide>`).
 * The technical options stay in Settings > Radios ("Advanced").
 */
/** Set by the first start ("Yes, set it up now"): the Mesh screen opens the guide as soon as a radio is connected over Bluetooth. */
object GuideRequest { var pending by mutableStateOf(false) }

private enum class Step { ROLE, NAME, OWNER, PLACE, MAST, REGION, LINK, WIFI, SECURE, REVIEW, RUN, DONE, FAIL }

private val PHASES = listOf("Purpose", "Who it is", "Where it stands", "Connection", "Protect and finish")
private val REGION_NAMES = listOf("dk", "nordjylland", "midtjylland", "syddanmark", "sjaelland", "hovedstaden")

/** The connection choices for a role (first = recommended); the same rules as the web client's wzLinkOffer. */
internal fun guideLinkOffers(role: String, canWifi: Boolean): List<String> =
    if (role == "own" || role == "auto") (if (canWifi) listOf("here", "wifi", "none") else listOf("here", "none"))
    else (if (canWifi) listOf("wifi", "none") else listOf("none"))

private class Item(val text: String, state: String = "wait") { var state by mutableStateOf(state); var note by mutableStateOf("") }

private class Guide {
    var step by mutableStateOf(Step.ROLE)
    var role by mutableStateOf("repeater") // repeater, own, auto, relay
    var name by mutableStateOf("")
    var who by mutableStateOf("me")
    var meName by mutableStateOf("")
    var owner by mutableStateOf("")
    var contact by mutableStateOf("")
    val admins = mutableStateMapOf<String, Boolean>()
    var place by mutableStateOf("hidden")
    var moves by mutableStateOf(false)
    var lat by mutableStateOf("")
    var lon by mutableStateOf("")
    var ht by mutableStateOf("8")
    var gain by mutableStateOf("3")
    val skipped = mutableStateListOf<Step>()
    val regions = mutableStateListOf<String>()
    var regionsTouched by mutableStateOf(false)
    var linkChoice by mutableStateOf("wifi") // wifi, here, none
    var linkPicked by mutableStateOf(false)

    /**
     * The ways to reach the network depend on the role. A repeater stands alone (on a roof, say), so it is not offered as an
     * antenna for this phone; the first one in the list is the recommended one.
     */
    fun linkOffer(): List<String> = guideLinkOffers(role, Node.wifi.value != null)

    /** An untouched choice follows the role; a choice the role no longer offers goes back to the recommended one. */
    val link: String get() = linkOffer().let { if (!linkPicked || linkChoice !in it) it[0] else linkChoice }
    var ssid by mutableStateOf("")
    var pw by mutableStateOf("")
    var server by mutableStateOf("nj01.dk.eu.maarse.dk:4242")
    var b1 by mutableStateOf("")
    var b2 by mutableStateOf("")
    var keep by mutableStateOf(false)
    var msg by mutableStateOf("")
    var hint by mutableStateOf("")
    var joinFail by mutableStateOf(false)
    var running by mutableStateOf(false)
    val items = mutableStateListOf<Item>()

    val order: List<Step>
        get() = buildList {
            add(Step.ROLE); add(Step.NAME); add(Step.OWNER); add(Step.PLACE)
            if (!carried) add(Step.MAST)
            add(Step.REGION); add(Step.LINK)
            if (link == "wifi") add(Step.WIFI)
            add(Step.SECURE); add(Step.REVIEW)
        }
    val prec get() = when (place) { "exact" -> 3; "around" -> 2; else -> 0 }
    val roleCode get() = when (role) { "repeater" -> 1; "relay" -> 2; "auto" -> 4; else -> 0 }
    /** A radio that is carried around: no mast, and it may be the phone's antenna. */
    val carried get() = role == "own" || role == "auto"
    fun latV() = lat.replace(',', '.').toDoubleOrNull()
    fun lonV() = lon.replace(',', '.').toDoubleOrNull()
    fun placeSet() = latV()?.let { it in -90.0..90.0 } == true && lonV()?.let { it in -180.0..180.0 } == true && (latV() != 0.0 || lonV() != 0.0)
    fun placeOk() = place == "hidden" || placeSet()
    fun htV() = ht.replace(',', '.').toDoubleOrNull()
    fun gainV() = gain.replace(',', '.').toDoubleOrNull()
    fun mastOk() = (htV()?.let { it > 0 && it <= 6553 } == true) && (gainV()?.let { it in -64.0..63.0 } == true)
    fun ownerText(): String = (if (who == "me") meName else owner).trim() + (if (contact.isNotBlank()) ", " + contact.trim() else "")
    fun has(s: Step) = s !in skipped
    fun codeState(own: Boolean?): Pair<String, String> = when {
        keep -> "bad" to (if (own == true) "" else "Anyone nearby who knows the factory code can use this radio.")
        b1.isEmpty() -> "muted" to ""
        b1 == "123456" -> "bad" to "Choose a code other than 123456."
        !b1.all { it.isDigit() } -> "bad" to "Digits only."
        b1.length < 6 -> "muted" to "6 digits."
        b2.length < 6 -> "muted" to "Now type it again."
        b1 != b2 -> "bad" to "The two codes are not the same."
        else -> "ok" to "Code accepted."
    }
    fun need(s: Step, wifi: Ev.Wifi?, own: Boolean?): Boolean = when (s) {
        Step.NAME -> name.isNotBlank() && name.trim().toByteArray().size <= 24
        Step.OWNER -> (if (who == "me") meName.isNotBlank() else owner.isNotBlank()) && ownerText().toByteArray().size <= 40
        Step.PLACE -> placeOk()
        Step.MAST -> mastOk()
        Step.WIFI -> ssid.isNotBlank() && (pw.isNotEmpty() || (wifi?.enabled == true && wifi.ssid == ssid))
        Step.SECURE -> keep || codeState(own).first == "ok"
        else -> true
    }
}

private class AdminRow(val addr: String, val title: String, val sub: String)

private fun adminRows(g: Guide): List<AdminRow> {
    val own = Node.prefs.ownDevices
    val radio = Node.me.value?.addr
    val rows = mutableListOf<AdminRow>()
    val seen = mutableSetOf<String>()
    for (a in own?.devices.orEmpty()) if (a != radio && seen.add(a)) {
        val here = a == own?.me
        rows += AdminRow(a, if (here) tr("This phone") else Node.nodes.value[a]?.name ?: tr("Another device"), if (here) g.meName else tr("Linked to your account"))
    }
    for (a in Node.admins.value.orEmpty()) if (a != radio && seen.add(a)) rows += AdminRow(a, tr("Another administrator"), a.take(8) + "…")
    return rows
}

private fun adminText(g: Guide): String {
    val rows = adminRows(g)
    if (rows.isEmpty()) return tr("Not changed")
    return rows.filter { g.admins[it.addr] == true }.joinToString(", ") { if (it.title == tr("Another device") || it.title == tr("Another administrator")) it.title + " " + it.addr.take(8) + "…" else it.title }.ifEmpty { tr("None") }
}

private fun regionTitle(r: String) = when (r) { "sjaelland" -> "Sjælland"; "dk" -> "Denmark"; else -> r.replaceFirstChar { it.uppercase() } }

private fun placeText(p: String) = when (p) { "exact" -> "Exact spot"; "around" -> "Around here (about 1 km)"; else -> "Hidden" }

@Composable
fun SetupGuideDialog(onClose: () -> Unit) {
    val g = remember { Guide() }
    Dialog(onDismissRequest = { if (!g.running) onClose() }, properties = DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false)) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) { SetupGuide(g, onClose) }
    }
}

@Composable
private fun SetupGuide(g: Guide, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val sharing by Node.sharing.collectAsState()
    val wifi by Node.wifi.collectAsState()
    val conn by Node.conn.collectAsState()
    val ble by Node.blePin.collectAsState()
    val siteNow by Node.site.collectAsState()
    val regionsNow by Node.regions.collectAsState()
    val adminsNow by Node.admins.collectAsState()
    val nodes by Node.nodes.collectAsState()
    val me by Node.me.collectAsState()
    val scope = rememberCoroutineScope()
    // What the radio has now; ask for it once and fill in what the person has not touched.
    LaunchedEffect(Unit) {
        for (c in listOf(Cmd.getWifi(), Cmd.getSharing(), Cmd.getStats(), Cmd.getName(), Cmd.getSite(), Cmd.getRegions(), Cmd.getAdmins(), Cmd.getBlePin())) { Node.send(c); delay(120) }
        delay(1200)
        g.meName = Node.prefs.personName.ifBlank { Node.prefs.ownDevices?.name.orEmpty() }
        if (g.name.isBlank()) g.name = Node.me.value?.name.orEmpty()
        Node.wifi.value?.let { if (g.ssid.isBlank()) g.ssid = it.ssid; if (it.peer.isNotBlank()) g.server = it.peer }
        Node.sharing.value?.let { g.moves = g.moves || it.moves; if (g.lat.isBlank() && it.lat != 0.0) { g.lat = "%.5f".format(java.util.Locale.ROOT, it.lat); g.lon = "%.5f".format(java.util.Locale.ROOT, it.lon) } }
        Node.site.value?.let {
            if (it.heightDm > 0) { g.ht = (it.heightDm / 10.0).toString().removeSuffix(".0"); g.gain = (it.gainHdb / 2.0).toString().removeSuffix(".0") }
            if (it.owner.isNotBlank() && it.owner != g.meName) { g.who = "other"; g.owner = it.owner }
        }
        Node.regions.value?.let { if (it.names.isNotBlank()) { g.regions.clear(); g.regions.addAll(it.names.split(",").filter { n -> n.isNotBlank() }); g.regionsTouched = true } }
        val current = Node.admins.value.orEmpty()
        for (r in adminRows(g)) g.admins[r.addr] = r.addr in current || current.isEmpty()
    }
    val canWifi = wifi != null
    val flow = g.step in g.order
    val at = g.order.indexOf(g.step)
    val phase = if (g.step in listOf(Step.RUN, Step.DONE, Step.FAIL)) 4 else when (g.step) { Step.ROLE -> 0; Step.NAME, Step.OWNER -> 1; Step.PLACE, Step.MAST, Step.REGION -> 2; Step.LINK, Step.WIFI -> 3; else -> 4 }
    Column(Modifier.fillMaxSize()) {
        // Header
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (flow && g.step != Step.ROLE) IconButton({ g.step = g.order[at - 1] }) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, tr("Back")) }
            else Spacer(Modifier.size(12.dp))
            Text(
                when (g.step) { Step.RUN -> "Setting up…"; Step.DONE -> "Done"; Step.FAIL -> "Could not finish"; else -> "Set up a radio" },
                Modifier.weight(1f), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold,
            )
            if (flow) Text(tr("Step %1\$d of %2\$d", at + 1, g.order.size), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
            IconButton({ onClose() }, enabled = !g.running) { Icon(Icons.Outlined.Close, tr("Close")) }
        }
        if (flow) Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            g.order.forEachIndexed { i, _ -> Box(Modifier.weight(1f).height(4.dp).background(if (i <= at) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(2.dp))) }
        }
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp)) {
            if (flow) Text(tr(PHASES[phase]).uppercase(), color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, modifier = Modifier.padding(top = 4.dp))
            when (g.step) {
                Step.ROLE -> {
                    SgHeading("What should this radio do?", "You can change this later.")
                    SgOption(Icons.Outlined.Sensors, "Repeater", "Stands in one place and passes messages on, so people around it can reach the network. Good for a roof, a mast or a hilltop.", g.role == "repeater", "Recommended") { g.role = "repeater" }
                    SgOption(Icons.Outlined.Person, "My own radio", "Travels with you and works together with your phone or computer.", g.role == "own") { g.role = "own" }
                    SgOption(Icons.Outlined.Share, "Automatic, for a radio you carry", "Like your own radio near repeaters, and passes messages on by itself where there are none. For a car, a backpack or a pocket.", g.role == "auto") { g.role = "auto" }
                    var more by remember { mutableStateOf(g.role == "relay") }
                    TextButton({ more = !more }) { Text("More roles") }
                    if (more) SgOption(Icons.Outlined.Share, "Relay", "Passes messages on where there are no repeaters: in a forest or at sea. Uses more battery.", g.role == "relay") { g.role = "relay" }
                }
                Step.NAME -> {
                    SgHeading("What is this radio called?", "Others see this name on the map and in the node list.")
                    OutlinedTextField(g.name, { g.name = it.take(24) }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true, placeholder = { Text("E.g. Repeater Aalborg") })
                    val n = g.name.trim()
                    val taken = n.isNotEmpty() && nodes.values.any { it.addr != me?.addr && it.name?.trim()?.equals(n, ignoreCase = true) == true }
                    if (n.isNotEmpty()) SgLive(if (taken) "bad" else "ok", if (taken) tr("A radio called “%1\$s” is already on the network. Add the place or a number.", n) else tr("No other radio with this name has been heard nearby."))
                    SgHint("Add the place, for example “Repeater Aalborg”. Two radios with the same name are hard to tell apart.")
                }
                Step.OWNER -> OwnerStep(g)
                Step.PLACE -> PlaceStep(g)
                Step.MAST -> {
                    SgHeading("How is the antenna mounted?", "Others use this to see how far your repeater reaches. You can skip it.")
                    SgChips(listOf("On a house roof, 8 m" to ("8" to "3"), "On a mast, 15 m" to ("15" to "5"), "Indoors by a window, 2 m" to ("2" to "2")).map { it.first }, emptySet(), emptySet()) { i ->
                        val p = listOf("8" to "3", "15" to "5", "2" to "2")[i]; g.ht = p.first; g.gain = p.second
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(g.ht, { g.ht = it.take(7) }, Modifier.weight(1f), label = { Text("Height above ground (m)") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
                        OutlinedTextField(g.gain, { g.gain = it.take(6) }, Modifier.weight(1f), label = { Text("Antenna gain (dBi)") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
                    }
                    SgHint("Height above the ground where the mast stands, in metres. Not above sea level. A roof of a two-storey house with a short mast is about 10 m.")
                    SgHint("The gain tells how strongly the antenna focuses the signal. It is printed on the antenna or its box; 2 to 5 dBi is common. Everything here is public.")
                }
                Step.REGION -> RegionStep(g)
                Step.LINK -> {
                    SgHeading("How should it reach the network?", "The network is how far-away places hear your radio.")
                    if (!canWifi) SgNote("This radio has no Wi-Fi. Only ESP32 boards (such as the Heltec V4) can join a Wi-Fi network.")
                    val offers = g.linkOffer()
                    for (k in offers) {
                        val tag = if (k == offers[0]) "Recommended" else null
                        when (k) {
                            "wifi" -> SgOption(Icons.Outlined.Wifi, "Wi-Fi", "The radio joins your Wi-Fi and connects by itself. Afterwards you can unplug it from this phone and put it anywhere with power.", g.link == "wifi", tag) { g.linkChoice = "wifi"; g.linkPicked = true }
                            "here" -> SgOption(Icons.Outlined.PhoneAndroid, "Antenna for this phone", "The radio stays connected to this phone and gives it radio reach. This phone provides the internet.", g.link == "here", tag) { g.linkChoice = "here"; g.linkPicked = true }
                            else -> SgOption(Icons.Outlined.WifiOff, "Radio only", "No internet. It only talks to other radios nearby.", g.link == "none", tag) { g.linkChoice = "none"; g.linkPicked = true }
                        }
                    }
                }
                Step.WIFI -> WifiStep(g, wifi)
                Step.SECURE -> {
                    SgHeading("Protect the radio", "Choose a 6-digit code. A phone or computer must type it to use the radio over Bluetooth.")
                    OutlinedTextField(g.b1, { g.b1 = it.filter(Char::isDigit).take(6) }, Modifier.fillMaxWidth(), label = { Text("New code") }, singleLine = true, enabled = !g.keep,
                        visualTransformation = PasswordVisualTransformation(), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword))
                    OutlinedTextField(g.b2, { g.b2 = it.filter(Char::isDigit).take(6) }, Modifier.fillMaxWidth().padding(top = 8.dp), label = { Text("The same code again") }, singleLine = true, enabled = !g.keep,
                        visualTransformation = PasswordVisualTransformation(), keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword))
                    g.codeState(ble).let { (k, t) -> if (t.isNotEmpty()) SgLive(k, t) }
                    SgNote("Write the code down. The radio never shows it again. A forgotten code is replaced over USB.")
                    TextButton({ g.keep = !g.keep }) { Text(if (g.keep) "Choose my own code instead" else if (ble == true) "Keep the code the radio has now" else "Keep the factory code 123456 (not recommended)") }
                }
                Step.REVIEW -> {
                    SgHeading("Ready to set up", "Check that this is right. Tap Change to fix a row.")
                    val rows = mutableListOf(Triple("Does", tr(when (g.role) { "repeater" -> "Repeater"; "relay" -> "Relay"; "auto" -> "Automatic"; else -> "My own radio" }), Step.ROLE),
                        Triple("Name", g.name, Step.NAME), Triple("Looked after by", g.ownerText(), Step.OWNER), Triple("Managed from", adminText(g), Step.OWNER), Triple("Place", tr(placeText(g.place)), Step.PLACE))
                    if (!g.carried) rows += Triple("Antenna", if (g.has(Step.MAST)) "${g.ht} m · ${g.gain} dBi" else tr("Not set"), Step.MAST)
                    rows += Triple("Regions", if (g.regions.isNotEmpty() && g.has(Step.REGION)) g.regions.joinToString(" ") { "#$it" } else tr("None (passes everything on)"), Step.REGION)
                    rows += Triple("Connects by", when (g.link) { "wifi" -> tr("Wi-Fi “%1\$s”", g.ssid); "here" -> tr("Antenna for this phone"); else -> tr("Radio only") }, Step.LINK)
                    rows += Triple("Protected by", if (g.keep) (if (ble == true) tr("Own code (unchanged)") else tr("Factory code (not recommended)")) else tr("Own code (6 digits)"), Step.SECURE)
                    SgSummary(rows.map { Triple(tr(it.first), it.second, it.third) }) { g.step = it }
                    if (g.role == "repeater" && !g.has(Step.MAST) && g.ownerText().isNotBlank()) SgHint("Others see who looks after the radio only once the antenna height is set.")
                    SgNote(if (g.link == "wifi" || (g.link != "wifi" && wifi?.enabled == true)) "The radio restarts once. Keep it connected. This takes about a minute." else "This takes a few seconds.")
                }
                Step.RUN -> { SgHeading("Setting up your radio", "Please keep the radio connected."); SgChecks(g); if (g.msg.isNotBlank()) SgHint(g.msg) }
                Step.DONE -> {
                    val wf = g.link == "wifi"
                    SgBig("✓", false, if (wf) "Your radio is on the network" else "Your radio is set up",
                        if (wf) (if (g.place == "hidden") tr("“%1\$s” joined the network. It can take a few minutes before the others see it.", g.name) else tr("“%1\$s” joined the network. It can take a few minutes before the others see it and it shows on the map.", g.name)) else tr("“%1\$s” was saved on the radio.", g.name))
                    SgChecks(g)
                    SgNote(tr(if (wf) "Now put the radio where it should stand. Any USB charger will power it. Check the antenna points up." else "You can put the radio away now.") + " " + tr("Keep the Bluetooth code somewhere safe."))
                }
                Step.FAIL -> {
                    SgBig("!", true, g.msg.ifBlank { "Could not finish" }, if (g.joinFail) "Everything else was saved on the radio. Wi-Fi is the only step left." else "What worked is saved on the radio.")
                    SgChecks(g)
                    if (g.joinFail) SgNote(tr("Try this:") + "\n1. " + tr("Check the password.") + "\n2. " + tr("Use a 2.4 GHz network. 5 GHz networks do not work.") + "\n3. " + tr("Move the radio closer to the router while setting up."), bad = true)
                    else SgNote(g.hint.ifBlank { "Try again. If it repeats, use Advanced." }, bad = true)
                }
            }
        }
        // Footer
        Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            fun nextStep() { g.skipped.remove(g.step); g.step = g.order[at + 1] }
            when (g.step) {
                Step.ROLE, Step.NAME, Step.OWNER, Step.PLACE, Step.LINK, Step.WIFI, Step.SECURE -> SgPrimary("Continue", g.need(g.step, wifi, ble)) { nextStep() }
                Step.MAST, Step.REGION -> {
                    OutlinedButton({ if (g.step !in g.skipped) g.skipped.add(g.step); if (g.step == Step.REGION) g.regions.clear(); g.step = g.order[at + 1] }, Modifier.heightIn(min = 48.dp), shape = RoundedCornerShape(12.dp)) { Text("Skip") }
                    SgPrimary("Continue", g.need(g.step, wifi, ble)) { nextStep() }
                }
                Step.REVIEW -> SgPrimary("Set up the radio", conn.state == Conn.State.ONLINE) { scope.launch { runSetup(g) } }
                Step.RUN -> {}
                Step.DONE -> SgPrimary(if (g.place == "hidden" || g.link != "wifi") "Done" else "Close", true) { onClose() }
                Step.FAIL -> SgPrimary("Change and try again", true) { g.pw = ""; g.step = if (g.joinFail) Step.WIFI else Step.REVIEW }
            }
        }
    }
}

@Composable
private fun SgLive(kind: String, text: String) {
    val c = when (kind) { "ok" -> MaterialTheme.colorScheme.primary; "bad" -> MaterialTheme.colorScheme.error; else -> MaterialTheme.colorScheme.onSurfaceVariant }
    Text(text, color = c, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 6.dp))
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SgChips(labels: List<String>, selected: Set<Int>, suggested: Set<Int>, raw: Boolean = false, onClick: (Int) -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp), modifier = Modifier.padding(vertical = 8.dp)) {
        labels.forEachIndexed { i, l ->
            val on = i in selected
            Surface(Modifier.heightIn(min = 40.dp).clickable { onClick(i) }, shape = RoundedCornerShape(20.dp), color = if (on) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
                border = BorderStroke(1.5.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant)) {
                Row(Modifier.padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (raw) RawText(l, fontWeight = FontWeight.SemiBold, color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                    else Text(l, fontWeight = FontWeight.SemiBold, color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                    if (i in suggested) Text(" · " + tr("suggested"), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
private fun OwnerStep(g: Guide) {
    SgHeading("Who looks after it?", "Shown on the radio's page, so people know who to ask.")
    SgOption(Icons.Outlined.Person, "Me", if (g.meName.isNotBlank()) g.meName + " · " + tr("your account") else tr("Your name"), g.who == "me", "Recommended") { g.who = "me" }
    SgOption(Icons.Outlined.Group, "Someone else or a group", "A person, a club or a company.", g.who == "other") { g.who = "other" }
    if (g.who == "me" && g.meName.isBlank()) OutlinedTextField(g.meName, { g.meName = it.take(24) }, Modifier.fillMaxWidth(), label = { Text("Your name") }, singleLine = true)
    if (g.who == "other") OutlinedTextField(g.owner, { g.owner = it.take(40) }, Modifier.fillMaxWidth(), label = { Text("Name or call sign") }, singleLine = true, placeholder = { Text("E.g. Aalborg Radio Club") })
    var contact by remember { mutableStateOf(g.contact.isNotBlank()) }
    TextButton({ contact = !contact }) { Text("Public contact (optional)") }
    if (contact) { OutlinedTextField(g.contact, { g.contact = it.take(40) }, Modifier.fillMaxWidth(), label = { Text("E-mail or phone") }, singleLine = true); SgHint("Everyone in the network can read this.") }
    if (g.ownerText().toByteArray().size > 40) SgLive("bad", "Too long: at most 40 letters in all.")
    Text(tr("Who may manage it from a distance?"), fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 14.dp))
    SgHint("They can see its status and change settings over the network. At most 4.")
    val rows = adminRows(g)
    rows.forEach { r ->
        val on = g.admins[r.addr] == true
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable { if (on || g.admins.values.count { it } < 4) g.admins[r.addr] = !on }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Checkbox(on, null)
            Column { Text(r.title, fontWeight = FontWeight.SemiBold); Text(r.sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
    }
    if (rows.isEmpty()) SgHint("No other device of yours is known yet. Make an account under You › Account and devices; your devices then show here, and the radio's administrators stay as they are.")
}

@Composable
private fun RegionStep(g: Guide) {
    val ctx = LocalContext.current
    val found = if (g.placeSet()) RegionLookup.regionOf(ctx, g.latV()!!, g.lonV()!!) else null
    val sug = if (found != null) listOf("dk", found) else emptyList()
    // Pre-select the suggestion until the person has touched the chips.
    LaunchedEffect(found, g.regionsTouched) { if (!g.regionsTouched) { g.regions.clear(); g.regions.addAll(sug) } }
    SgHeading("Which regions does it serve?", "Channel messages marked with a region only travel where radios have that region. You can skip it.")
    val all = REGION_NAMES + g.regions.filter { it !in REGION_NAMES }
    SgChips(all, all.indices.filter { all[it] in g.regions }.toSet(), all.indices.filter { all[it] in sug }.toSet(), raw = true) { i ->
        g.regionsTouched = true; val r = all[i]; if (r in g.regions) g.regions.remove(r) else g.regions.add(r)
    }
    if (sug.isNotEmpty()) SgLive("ok", "Found from the place you chose, on this device. Nothing is sent anywhere.")
    else if (g.placeSet()) SgLive("muted", "No region is suggested for this place. Choose any that fit, or skip.")
    var more by remember { mutableStateOf(false) }
    var extra by remember { mutableStateOf("") }
    TextButton({ more = !more }) { Text("Add another region") }
    if (more) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(extra, { extra = it.take(24) }, Modifier.weight(1f), label = { Text("Region name") }, singleLine = true, placeholder = { Text("E.g. a name you and your neighbours agree on") })
            OutlinedButton({
                val n = extra.trim().lowercase().filter { it.isLetterOrDigit() && it.code < 128 || it == '_' || it == '-' }
                if (n.isNotEmpty() && g.regions.size < 8 && n !in g.regions) { g.regions.add(n); g.regionsTouched = true; extra = "" }
            }, Modifier.heightIn(min = 48.dp)) { Text("Add") }
        }
        SgHint("Only for special cases. Radios that should share messages must spell the name the same way.")
    }
    SgHint("With none selected, the radio passes everything on.")
}


@Composable
private fun androidx.compose.foundation.layout.RowScope.SgPrimary(label: String, enabled: Boolean, onClick: () -> Unit) {
    Button(onClick, Modifier.weight(1f).heightIn(min = 48.dp), enabled = enabled, shape = RoundedCornerShape(12.dp)) { Text(label) }
}

@Composable
private fun SgHeading(title: String, sub: String) {
    Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 8.dp))
    Text(sub, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp, bottom = 16.dp))
}

@Composable
private fun SgHint(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 6.dp))

@Composable
private fun SgNote(text: String, bad: Boolean = false) {
    val bg = if (bad) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer
    Box(Modifier.fillMaxWidth().padding(vertical = 12.dp).background(bg, RoundedCornerShape(12.dp)).padding(12.dp)) { Text(text, style = MaterialTheme.typography.bodyMedium) }
}

@Composable
private fun SgOption(icon: ImageVector, title: String, text: String, on: Boolean, tag: String? = null, onClick: () -> Unit) {
    val primary = MaterialTheme.colorScheme.primary
    Surface(
        Modifier.fillMaxWidth().padding(bottom = 10.dp).heightIn(min = 64.dp).clickable(onClick = onClick),
        shape = RoundedCornerShape(14.dp), color = if (on) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.5.dp, if (on) primary else MaterialTheme.colorScheme.outlineVariant),
    ) {
        Row(Modifier.padding(14.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(40.dp).background(if (on) primary else MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(10.dp)), contentAlignment = Alignment.Center) {
                Icon(icon, null, tint = if (on) MaterialTheme.colorScheme.onPrimary else primary)
            }
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(title, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.titleSmall)
                    if (tag != null) Text(tag, color = primary, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                }
                Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
            }
            androidx.compose.material3.RadioButton(on, null)
        }
    }
}

@Composable
private fun SgSummary(rows: List<Triple<String, String, Step>>, onChange: (Step) -> Unit) {
    Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp), border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), color = MaterialTheme.colorScheme.surface) {
        Column {
            rows.forEach { (k, v, s) ->
                Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(k, Modifier.width(90.dp), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
                    RawText(v, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                    TextButton({ onChange(s) }) { Text("Change") }
                }
            }
        }
    }
}

@Composable
private fun SgChecks(g: Guide) {
    Column(Modifier.padding(vertical = 8.dp)) {
        g.items.forEach { it ->
            Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                val color = when (it.state) { "done" -> MaterialTheme.colorScheme.primary; "bad" -> MaterialTheme.colorScheme.error; else -> MaterialTheme.colorScheme.outlineVariant }
                Box(Modifier.size(26.dp).background(if (it.state == "done" || it.state == "bad") color else MaterialTheme.colorScheme.surface, CircleShape).padding(2.dp), contentAlignment = Alignment.Center) {
                    if (it.state == "run") androidx.compose.material3.CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
                    else Text(when (it.state) { "done" -> "✓"; "bad" -> "!"; else -> "" }, color = MaterialTheme.colorScheme.onPrimary, fontWeight = FontWeight.Bold)
                }
                Column {
                    Text(it.text, color = if (it.state == "wait") MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
                    if (it.note.isNotBlank()) Text(it.note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
private fun SgBig(mark: String, bad: Boolean, title: String, sub: String) {
    Column(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(72.dp).background(if (bad) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer, CircleShape), contentAlignment = Alignment.Center) {
            Text(mark, style = MaterialTheme.typography.headlineMedium, color = if (bad) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
        }
        Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 12.dp))
        Text(sub, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp, bottom = 8.dp))
    }
}

/** Wi-Fi networks this phone sees (2.4 GHz first); empty without the location permission. */
@Composable
private fun WifiStep(g: Guide, wifi: dk.maarse.app.Ev.Wifi?) {
    val ctx = LocalContext.current
    var nets by remember { mutableStateOf(listOf<Pair<String, Boolean>>()) }
    var ask by remember { mutableStateOf(false) }
    fun scan() {
        runCatching {
            val wm = ctx.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            @Suppress("DEPRECATION") wm.startScan()
            nets = wm.scanResults.filter { it.SSID.isNotBlank() }.sortedByDescending { it.level }
                .map { it.SSID to (it.frequency < 3000) }.distinctBy { it.first }.take(8)
        }
    }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> if (ok) scan() }
    LaunchedEffect(Unit) { if (Node.hasLocation(ctx)) scan() else ask = true }
    SgHeading("Join your Wi-Fi", if (nets.isNotEmpty()) "Pick the network the radio will use. This phone sees these:" else "Type the name of your Wi-Fi network and its password.")
    nets.forEach { (ssid, ghz24) ->
        val on = g.ssid == ssid
        Surface(Modifier.fillMaxWidth().padding(bottom = 8.dp).heightIn(min = 56.dp).clickable(enabled = ghz24) { g.ssid = ssid },
            shape = RoundedCornerShape(12.dp), color = if (on) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
            border = BorderStroke(1.5.dp, if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant)) {
            Column(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), verticalArrangement = Arrangement.Center) {
                Text(ssid, fontWeight = FontWeight.SemiBold, color = if (ghz24) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
                Text(if (ghz24) "2.4 GHz" else "5 GHz: not for the radio", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    if (ask && nets.isEmpty()) TextButton({ launcher.launch(Manifest.permission.ACCESS_FINE_LOCATION) }) { Text("Show Wi-Fi networks near me") }
    OutlinedTextField(g.ssid, { g.ssid = it.take(32) }, Modifier.fillMaxWidth().padding(top = 8.dp), label = { Text("Wi-Fi network name") }, singleLine = true)
    var show by remember { mutableStateOf(false) }
    OutlinedTextField(g.pw, { g.pw = it.take(64) }, Modifier.fillMaxWidth().padding(top = 8.dp), singleLine = true,
        label = { Text(if (wifi != null && wifi.ssid == g.ssid && wifi.enabled) "Wi-Fi password (empty = keep the saved one)" else "Wi-Fi password") },
        visualTransformation = if (show) VisualTransformation.None else PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        trailingIcon = { TextButton({ show = !show }) { Text(if (show) "Hide" else "Show") } })
    SgHint("The radio only works on 2.4 GHz. If your router has one network for both, that is fine.")
    var more by remember { mutableStateOf(false) }
    TextButton({ more = !more }) { Text("Advanced") }
    if (more) {
        OutlinedTextField(g.server, { g.server = it.take(64) }, Modifier.fillMaxWidth(), label = { Text("Må:rse server") }, singleLine = true)
        SgHint("Filled in with the default server. Change it only if you run your own.")
    }
}

// ---- the small map of Denmark: the region borders as an outline, a tap puts the pin (same drawing as the web client) ----
private const val MAP_LON0 = 7.9
private const val MAP_LON1 = 15.3
private const val MAP_LAT0 = 54.5
private const val MAP_LAT1 = 57.85

private class MapFit(val w: Float, val h: Float) {
    private val k = cos(56 * PI / 180)
    private val s = min(w / ((MAP_LON1 - MAP_LON0) * k), h / (MAP_LAT1 - MAP_LAT0)).toFloat()
    private val ox = (w - ((MAP_LON1 - MAP_LON0) * k * s).toFloat()) / 2
    private val oy = (h - ((MAP_LAT1 - MAP_LAT0) * s).toFloat()) / 2
    fun xy(lat: Double, lon: Double) = Offset(ox + ((lon - MAP_LON0) * k * s).toFloat(), oy + ((MAP_LAT1 - lat) * s).toFloat())
    fun latLon(p: Offset) = (MAP_LAT1 - (p.y - oy) / s) to (MAP_LON0 + (p.x - ox) / (k * s))
}

@Composable
private fun DenmarkMap(g: Guide, modifier: Modifier = Modifier.fillMaxWidth().aspectRatio(400f / 330f)) {
    val ctx = LocalContext.current
    val data = remember { RegionLookup.load(ctx) }
    val found = if (g.placeSet()) RegionLookup.regionOf(ctx, g.latV()!!, g.lonV()!!) else null
    val land = MaterialTheme.colorScheme.surface
    val edge = MaterialTheme.colorScheme.onSurfaceVariant
    val hi = MaterialTheme.colorScheme.primary
    Box(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(14.dp)).padding(4.dp)) {
        Canvas(modifier.pointerInput(Unit) {
            detectTapGestures { p ->
                val (la, lo) = MapFit(size.width.toFloat(), size.height.toFloat()).latLon(p)
                g.lat = "%.5f".format(java.util.Locale.ROOT, la); g.lon = "%.5f".format(java.util.Locale.ROOT, lo)
            }
        }) {
            val fit = MapFit(size.width, size.height)
            data?.regions?.forEach { (name, polys) ->
                polys.forEach { ring ->
                    val path = Path()
                    ring.forEachIndexed { i, (lo, la) -> val o = fit.xy(la, lo); if (i == 0) path.moveTo(o.x, o.y) else path.lineTo(o.x, o.y) }
                    path.close()
                    drawPath(path, land)
                    drawPath(path, if (name == found) hi else edge, style = Stroke(width = if (name == found) 3f else 1.5f))
                }
            }
            if (g.place != "hidden" && g.placeSet()) {
                val o = fit.xy(g.latV()!!, g.lonV()!!)
                if (g.place == "around") drawCircle(hi.copy(alpha = 0.18f), 34f, o)
                drawCircle(hi, 9f, o)
                drawCircle(land, 3.5f, o)
            }
        }
    }
}


/**
 * The street map of the place step: the app's own map component (MapBackground through rememberPhoneTiles, the same as the Map
 * tab), so the same source: the downloaded map file if there is one, else OpenFreeMap over the internet (that server sees
 * this phone's address and the area on screen). Pinch and double-tap zoom come with the map view; + and - buttons are added.
 * Without a map (no internet and no file, or the online map turned off) the outline of Denmark stays, and a hint says so.
 */
@Composable
private fun PlaceMap(g: Guide) {
    val offline by OfflineMap.state.collectAsState()
    val outline = "The street map could not be loaded, so only the outline of Denmark is shown. Tap it to place the pin."
    if (offline.installed == null && !offline.onlineOn) {
        DenmarkMap(g)
        SgHint(outline)
        return
    }
    fun fmt(v: Double) = "%.5f".format(java.util.Locale.ROOT, v)
    var tapped by remember { mutableStateOf("") }
    val ref = remember { arrayOfNulls<PhoneTiles>(1) }
    val tiles = rememberPhoneTiles { _, x, y ->
        ref[0]?.library?.projection?.fromScreenLocation(PointF(x, y))?.let { at -> g.lat = fmt(at.latitude); g.lon = fmt(at.longitude); tapped = g.lat + "," + g.lon }
    }
    ref[0] = tiles
    var box by remember { mutableStateOf(IntSize.Zero) }
    // The first view: the place if there is one, else the whole of Denmark (until the person moves the map).
    LaunchedEffect(tiles.ready, box) {
        if (!tiles.ready || tiles.moved || box.width == 0) return@LaunchedEffect
        val (la, lo, mpp) = if (g.placeSet()) Triple(g.latV()!!, g.lonV()!!, 6000.0 / box.width) else Triple(56.2, 10.4, 520_000.0 / box.width)
        tiles.map.look(CarMap.View(CarMap.Geo(la, lo), mpp, box.width / 2f, box.height / 2f), 0f, 0f, 0f, 0f)
    }
    // A place that was typed or found moves the view; a tap does not.
    LaunchedEffect(g.lat, g.lon, tiles.ready) {
        if (!tiles.ready || !g.placeSet() || g.lat + "," + g.lon == tapped) return@LaunchedEffect
        val lib = tiles.library ?: return@LaunchedEffect
        lib.animateCamera(CameraUpdateFactory.newLatLngZoom(LatLng(g.latV()!!, g.lonV()!!), maxOf(lib.cameraPosition.zoom, 12.0)))
    }
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { delay(15_000); late = true }
    val showing = remember(tiles.changes) { tiles.map.showing }
    val source = remember(tiles.changes, offline) { OfflineMap.source() }
    val hi = MaterialTheme.colorScheme.primary
    val height = (LocalConfiguration.current.screenHeightDp * 0.5f).coerceAtLeast(280f).dp
    Box(Modifier.fillMaxWidth().height(height).clip(RoundedCornerShape(14.dp)).onSizeChanged { box = it }) {
        // The map view keeps its own dragging and zooming; the page must not scroll while a finger is on it.
        AndroidView({ tiles.map.view.also { v -> v.setOnTouchListener { view, e -> view.parent?.requestDisallowInterceptTouchEvent(e.actionMasked != MotionEvent.ACTION_UP && e.actionMasked != MotionEvent.ACTION_CANCEL); false } } }, Modifier.fillMaxSize())
        val camera = tiles.camera
        if (showing && camera != null) {
            Canvas(Modifier.fillMaxSize()) {
                if (g.place != "hidden" && g.placeSet()) {
                    val o = Offset(camera.x(g.lonV()!!), camera.y(g.latV()!!))
                    if (g.place == "around") drawCircle(hi.copy(alpha = 0.18f), (1000.0 / camera.metresPerPixel).toFloat(), o)
                    drawCircle(Color.White, 15f, o)
                    drawCircle(hi, 11f, o)
                    drawCircle(Color.White, 4f, o)
                }
            }
            val credit = tiles.map.credit()
            if (credit.isNotEmpty()) Surface(Modifier.align(Alignment.BottomStart).padding(6.dp), shape = RoundedCornerShape(6.dp), color = MaterialTheme.colorScheme.surface.copy(alpha = 0.8f)) {
                RawText(credit, Modifier.padding(horizontal = 6.dp, vertical = 2.dp), style = MaterialTheme.typography.labelSmall)
            }
            Surface(Modifier.align(Alignment.TopEnd).padding(8.dp), shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surface, shadowElevation = 3.dp) {
                Column {
                    IconButton({ tiles.library?.animateCamera(CameraUpdateFactory.zoomIn()) }, Modifier.size(48.dp)) { Icon(Icons.Outlined.Add, tr("Zoom in")) }
                    HorizontalDivider()
                    IconButton({ tiles.library?.animateCamera(CameraUpdateFactory.zoomOut()) }, Modifier.size(48.dp)) { Icon(Icons.Outlined.Remove, tr("Zoom out")) }
                }
            }
        } else if (late || source == MapTiles.Source.GRID) {
            // No tiles (yet): the outline covers the empty map view.
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surface)) { DenmarkMap(g, Modifier.fillMaxSize()) }
        }
    }
    SgHint(
        if (showing) "Use + and − or pinch to zoom in, then tap to place the pin. " + (if (source == MapTiles.Source.FILE) "The map comes from the map file on this phone." else "The map comes from the internet (OpenFreeMap): the area you look at is requested from there.")
        else if (late || source == MapTiles.Source.GRID) outline else "Loading the street map…"
    )
}

@Composable
private fun PlaceStep(g: Guide) {
    val ctx = LocalContext.current
    SgHeading("Where does it stand?", "Tap the map, or use the place of this phone.")
    PlaceMap(g)
    val found = if (g.placeSet()) RegionLookup.regionOf(ctx, g.latV()!!, g.lonV()!!) else null
    if (g.placeSet()) SgLive(if (found != null) "ok" else "muted", if (found != null) tr("In %1\$s, Denmark", regionTitle(found)) else tr("Outside Denmark: the map shows Denmark only; the coordinates are used as they are."))
    TextButton({
        if (!Node.hasLocation(ctx)) { g.msg = tr("Allow the phone's location first (You > Name and position)."); return@TextButton }
        val lm = ctx.getSystemService(android.location.LocationManager::class.java)
        lm.getProviders(true).mapNotNull { runCatching { lm.getLastKnownLocation(it) }.getOrNull() }.maxByOrNull { it.time }?.let {
            g.lat = "%.5f".format(java.util.Locale.ROOT, it.latitude); g.lon = "%.5f".format(java.util.Locale.ROOT, it.longitude); g.msg = ""
        } ?: run { g.msg = tr("The phone has no position yet.") }
    }) { Text("Use my place") }
    if (g.msg.isNotBlank()) SgHint(g.msg)
    Text(tr("Who can see the place?"), fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 12.dp, bottom = 6.dp))
    Row(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceVariant, RoundedCornerShape(12.dp)).padding(4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        listOf("exact" to "Exact spot", "around" to "Around here", "hidden" to "Hidden").forEach { (k, label) ->
            val on = g.place == k
            Surface(Modifier.weight(1f).heightIn(min = 44.dp).clickable { g.place = k }, shape = RoundedCornerShape(9.dp), color = if (on) MaterialTheme.colorScheme.surface else MaterialTheme.colorScheme.surfaceVariant) {
                Box(contentAlignment = Alignment.Center) { Text(label, fontWeight = FontWeight.SemiBold, color = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface) }
            }
        }
    }
    SgHint(when (g.place) { "around" -> "Shown as an area of about 1 km. Good for a home."; "exact" -> "Everyone in the network can see the exact spot. Good for a mast or a hilltop."; else -> "Not shown on the map. The radio still works." })
    Row(Modifier.fillMaxWidth().padding(top = 12.dp).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("This radio moves (car, bike, backpack)", Modifier.weight(1f))
        Switch(g.moves, { g.moves = it })
    }
    SgHint("Always counted as on the way, with or without GPS. Leave off for a radio that stays put.")
    var more by remember { mutableStateOf(false) }
    TextButton({ more = !more }) { Text("Type coordinates") }
    if (more) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(g.lat, { g.lat = it.take(12) }, Modifier.weight(1f), label = { Text("Latitude") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
        OutlinedTextField(g.lon, { g.lon = it.take(12) }, Modifier.weight(1f), label = { Text("Longitude") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal))
    }
}

/** What the guide sends, as plain data (also used by the checks after the restart). */
private class Plan(val role: Int, val name: String, val prec: Int, val lat: Int, val lon: Int, val heightDm: Int, val gainHdb: Int, val owner: String, val regions: String, val admins: List<String>?, val pin: Int?, val moves: Boolean)

private fun planOf(g: Guide): Plan {
    val mast = !g.carried && g.has(Step.MAST)
    val rows = adminRows(g)
    return Plan(
        g.roleCode, g.name.trim(), g.prec, ((g.latV() ?: 0.0) * 1e7).toInt(), ((g.lonV() ?: 0.0) * 1e7).toInt(),
        if (mast) Math.round((g.htV() ?: 0.0) * 10).toInt() else 0, if (mast) Math.round((g.gainV() ?: 0.0) * 2).toInt() else 0, g.ownerText(),
        if (g.has(Step.REGION)) g.regions.take(8).joinToString(",") else "",
        if (rows.isEmpty()) null else rows.filter { g.admins[it.addr] == true }.map { it.addr }.take(4),
        if (g.keep) null else g.b1.toIntOrNull(), g.moves,
    )
}

private fun seenSince(type: Class<*>, t0: Long) = (Node.seen[type.simpleName] ?: 0L) >= t0

/** The values the radio reports after the setup, against what was sent. Only answers that came after [t0] count. */
private fun check(p: Plan, g: Guide, t0: Long, wifi: Boolean, off: Boolean): List<String> {
    val wrong = mutableListOf<String>()
    if (!seenSince(Ev.Name::class.java, t0) || Node.me.value?.name?.trim() != p.name) wrong.add(tr("the name"))
    val site = Node.site.value
    if (!seenSince(Ev.Site::class.java, t0) || site == null || site.owner.trim() != p.owner.trim()) wrong.add(tr("the owner"))
    if (!seenSince(Ev.Site::class.java, t0) || site == null || site.heightDm != p.heightDm || (p.heightDm > 0 && site.gainHdb != p.gainHdb)) wrong.add(tr("the antenna"))
    val sh = Node.sharing.value
    if (!seenSince(Ev.Sharing::class.java, t0) || sh == null || sh.prec != p.prec || sh.moves != p.moves || (p.prec > 0 && (Math.abs(Math.round(sh.lat * 1e7) - p.lat) > 2000 || Math.abs(Math.round(sh.lon * 1e7) - p.lon) > 2000))) wrong.add(tr("the place"))
    val rg = Node.regions.value
    if (!seenSince(Ev.Regions::class.java, t0) || rg == null || rg.names.split(",").filter { it.isNotBlank() }.sorted() != p.regions.split(",").filter { it.isNotBlank() }.sorted()) wrong.add(tr("the regions"))
    if (p.admins != null && (!seenSince(Ev.Admins::class.java, t0) || Node.admins.value.orEmpty().sorted() != p.admins.sorted())) wrong.add(tr("the administrators"))
    if (p.pin != null && (!seenSince(Ev.BlePin::class.java, t0) || Node.blePin.value != true)) wrong.add(tr("the Bluetooth code"))
    val role = Node.stats.value[7]
    if (role == null || (role != p.role && !(p.role == 1 && role == 4))) wrong.add(tr("the role"))
    if (wifi && !(Node.wifi.value?.enabled == true && Node.wifi.value?.ssid == g.ssid.trim())) wrong.add(tr("the Wi-Fi"))
    if (off && Node.wifi.value?.enabled == true) wrong.add(tr("the Wi-Fi setting"))
    return wrong
}

/** The whole setup, one check at a time; the radio is read back at the end to see that it kept every value. */
private suspend fun runSetup(g: Guide) {
    g.running = true; g.msg = ""; g.hint = ""; g.joinFail = false
    val wifi = g.link == "wifi"
    val off = g.link != "wifi" && Node.wifi.value?.enabled == true
    val restart = wifi || off
    val p = planOf(g)
    val labels = listOf(tr("Saving the settings on the radio")) + (if (restart) listOf(tr("Restarting the radio"), tr("Reconnecting to the radio")) else emptyList()) +
        listOf(tr("Checking what the radio kept")) + (if (wifi) listOf(tr("Joining Wi-Fi “%1\$s”", g.ssid), tr("Connecting to the Må:rse network")) else emptyList())
    g.items.clear(); labels.forEach { g.items.add(Item(it)) }
    var k = 0
    fun run(i: Int) { g.items.getOrNull(i)?.state = "run"; g.step = Step.RUN }
    fun fail(i: Int, msg: String, hint: String, join: Boolean = false) { g.items.getOrNull(i)?.state = "bad"; g.msg = msg; g.hint = hint; g.joinFail = join; g.running = false; g.step = Step.FAIL }
    try {
        run(k)
        suspend fun send(c: ByteArray) { Node.send(c); delay(400) }
        send(Cmd.setRole(p.role))
        send(Cmd.setName(p.name))
        send(Cmd.setSharing(p.prec, if (p.prec > 0) p.lat else 0, if (p.prec > 0) p.lon else 0, Node.sharing.value?.telemetry ?: false, p.moves, Node.sharing.value?.carry ?: false))
        send(Cmd.setSite(p.heightDm, p.gainHdb, p.owner))
        send(Cmd.setRegions(Node.regions.value?.strict ?: false, p.regions))
        p.admins?.let { send(Cmd.setAdmins(it)) }
        p.pin?.let { send(Cmd.setBlePin(it)); delay(800) }
        if (wifi) Node.send(Cmd.setWifi(true, g.ssid.trim(), g.pw, g.server.trim(), false))
        else if (off) Node.wifi.value?.let { Node.send(Cmd.setWifi(false, it.ssid, "", it.peer.ifBlank { g.server.trim() }, false)) }
        if (restart) {
            g.items[k].state = "done"; k++; run(k)
            // The radio restarts: the Bluetooth link ends by itself and comes back (the app retries).
            var n = 0; while (Node.conn.value.state == Conn.State.ONLINE && n++ < 40) delay(500)
            g.items[k].state = "done"; k++; run(k)
            n = 0; while (Node.conn.value.state != Conn.State.ONLINE && n++ < 120) delay(500)
            if (Node.conn.value.state != Conn.State.ONLINE) return fail(k, tr("Could not reconnect to the radio"), tr("Open the app's connection settings and connect to the radio again."))
            g.items[k].state = "done"; k++
        } else { g.items[k].state = "done"; k++ }
        run(k); g.items[k].note = tr("Name, owner, place, antenna, regions, code")
        delay(1500)
        val t0 = System.currentTimeMillis()
        for (c in listOf(Cmd.getName(), Cmd.getSharing(), Cmd.getStats(), Cmd.getWifi(), Cmd.getSite(), Cmd.getRegions(), Cmd.getAdmins(), Cmd.getBlePin())) { Node.send(c); delay(300) }
        delay(1500)
        val wrong = check(p, g, t0, wifi, off)
        if (wrong.isNotEmpty()) return fail(k, tr("The radio did not keep %1\$s", wrong.joinToString(", ")), tr("The settings were sent but are not on the radio. Try again, and if it repeats, use Advanced and tell us which value is lost."))
        g.items[k].state = "done"; g.items[k].note = ""; k++
        if (wifi) {
            run(k)
            var joined = false; var linked = false; var n = 0
            while (n++ < 40) {
                Node.send(Cmd.getWifi()); delay(2000)
                val w = Node.wifi.value?.state ?: 0
                if (w >= 2 && !joined) { joined = true; g.items[k].state = "done"; Node.wifi.value?.ip?.takeIf { it != "0.0.0.0" }?.let { g.items[k].note = "IP $it" }; k++; run(k) }
                if (w == 3) { linked = true; break }
            }
            if (!joined) return fail(k, tr("The radio could not join “%1\$s”", g.ssid), tr("Check the password, use a 2.4 GHz network (5 GHz does not work), and move the radio closer to the router while setting up."), join = true)
            if (!linked) return fail(k, tr("The radio joined the Wi-Fi but could not reach the Må:rse server"), tr("The server address is %1\$s. Check that the router lets the radio out to the internet.", g.server))
            g.items[k].state = "done"
        }
        g.running = false; g.pw = ""; g.b1 = ""; g.b2 = ""; g.step = Step.DONE
    } catch (e: Exception) {
        fail(minOf(k, g.items.size - 1), tr("Something went wrong: %1\$s", e.message ?: ""), tr("Try again. If it repeats, use Advanced."))
    }
}
