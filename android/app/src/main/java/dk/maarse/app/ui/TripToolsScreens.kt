package dk.maarse.app.ui

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text as RawText
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dk.maarse.app.CarMap
import dk.maarse.app.CheckIn
import dk.maarse.app.CheckInRules
import dk.maarse.app.Conn
import dk.maarse.app.Journey
import dk.maarse.app.JourneyRules
import dk.maarse.app.KnownNodes
import dk.maarse.app.Node
import dk.maarse.app.PositionSource
import dk.maarse.app.SignalRules
import dk.maarse.app.tr
import kotlinx.coroutines.delay

// "Are you OK?" and "A message's journey" (Settings > Experimental). One sentence, one big button, details folded away.
// The same pages and words as the web client.

@Composable
private fun TripLead(text: String) = Text(text, Modifier.padding(horizontal = 20.dp, vertical = 8.dp), style = MaterialTheme.typography.bodyLarge)

@Composable
private fun TripMuted(text: String) =
    Text(text, Modifier.padding(horizontal = 20.dp, vertical = 2.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
private fun TripWarn(text: String) = Text(text, Modifier.padding(horizontal = 20.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.error)

@Composable
private fun TripHead(text: String, colour: Color = Color.Unspecified) = Text(
    text, Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 4.dp), color = colour, fontSize = 28.sp, lineHeight = 34.sp,
    fontWeight = FontWeight.Bold, textAlign = TextAlign.Center,
)

@Composable
private fun TripButton(text: String, enabled: Boolean = true, height: Int = 60, onClick: () -> Unit) {
    Button(onClick, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).heightIn(min = height.dp), enabled = enabled, colors = ButtonDefaults.buttonColors()) {
        Text(text, style = MaterialTheme.typography.titleLarge)
    }
}

@Composable
private fun TripSecond(text: String, onClick: () -> Unit) {
    OutlinedButton(onClick, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp).heightIn(min = 48.dp)) { Text(text) }
}

/** The people we can write to: those we know as people, have named, chosen as favourite or have a chat with. */
@Composable
private fun People(onPick: (String) -> Unit) {
    val nodes by Node.nodes.collectAsState()
    val nicknames by Node.nicknames.collectAsState()
    val me by Node.me.collectAsState()
    val person by Node.person.collectAsState()
    var search by rememberSaveable { mutableStateOf("") }
    val chats = remember { Node.db.lastPerConv().filter { it.conv.startsWith("dm:") }.map { it.conv.substringAfter(":") } }
    val favourites = Node.prefs.favUsers
    val own = buildSet { me?.addr?.let { add(it) }; person?.let { p -> add(p.person); p.devices.forEach { add(it.first) } } }
    val all = (favourites + chats + nicknames.keys + nodes.values.filter { isPerson(it) }.map { it.addr })
        .distinct().filter { it !in own && nodes[it]?.let { n -> kindOf(n) != NodeKind.REPEATER } != false }
        .sortedWith(compareBy({ it !in favourites }, { it !in chats }, { Node.label(it).lowercase() }))
    if (all.size > 8) OutlinedTextField(search, { search = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp), label = { Text("Search by name") }, singleLine = true)
    val want = search.trim().lowercase()
    val shown = all.filter { want.isEmpty() || Node.label(it).lowercase().contains(want) || it.startsWith(want) }
    shown.take(30).forEach { addr ->
        Row(
            Modifier.padding(horizontal = 16.dp, vertical = 3.dp).fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(14.dp))
                .background(MaterialTheme.colorScheme.surfaceContainer).clickable { onPick(addr) }.padding(horizontal = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) { RawText(friendlyName(Node.label(addr)), fontWeight = FontWeight.SemiBold) }
    }
    if (shown.isEmpty()) TripMuted("No contacts yet. Write to somebody first, or add them under Nodes.")
}

private fun mmss(ms: Long): String {
    val s = (ms.coerceAtLeast(0) + 999) / 1000
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

/** A value that is read again each time the person comes back to the app (after a trip to Android's settings). */
@Composable
private fun resumed(read: () -> Boolean): Boolean {
    var value by remember { mutableStateOf(read()) }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val observer = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) value = read() }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer) }
    }
    return value
}

/** What in Android's settings would make the warning late or silent, with a button for each. */
@Composable
private fun PhoneChecks() {
    val context = LocalContext.current
    val notify = resumed { CheckIn.notificationsAllowed(context) }
    val exact = resumed { CheckIn.exactAllowed(context) }
    val free = resumed { context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName) }
    val packageUri = Uri.parse("package:" + context.packageName)
    val open = { i: Intent -> runCatching { context.startActivity(i) }; Unit }
    if (!notify) {
        TripWarn("Notifications are off, so the phone cannot warn you.")
        TripSecond("Open notification settings") {
            open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
        }
    }
    if (!free) {
        TripWarn("Battery saving may stop Må:rse in the background. Let it run to be safe.")
        TripSecond("Let Må:rse run in the background") { open(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, packageUri)) }
    }
    if (!exact && android.os.Build.VERSION.SDK_INT >= 31) {
        TripWarn("Android may ring some minutes late.")
        TripSecond("Allow alarms on the minute") { open(Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, packageUri)) }
    }
}

@Composable
private fun HonestNote() {
    Card2(Modifier.padding(top = 10.dp)) {
        Text("This is not an emergency service.", fontWeight = FontWeight.SemiBold)
        Text("It only works while this phone is on, has battery and can send a message. In danger, call the emergency number (112 in Europe).", style = MaterialTheme.typography.bodyMedium)
    }
}

/** How the alarm is doing, from the status of its message. */
private fun alarmState(t: CheckInRules.Trip): String {
    val rows = Node.db.messages("dm:${t.contact}", 100).filter { it.id in t.rows }.map { it.status }
    return when {
        rows.any { it == "delivered" } -> "The alarm has arrived."
        rows.any { it == "mailbox" || it == "carried" } -> "The alarm is waiting for them in a post office."
        rows.any { it == "queued" } -> "The alarm is still on this phone: there is no connection. It goes out as soon as there is."
        else -> "The alarm is sent, but nobody has confirmed it yet."
    }
}

@Composable
fun AreYouOkPage() {
    val context = LocalContext.current
    val trip by CheckIn.trip.collectAsState()
    val conn by Node.conn.collectAsState()
    Node.nodes.collectAsState().value
    Node.msgVersion.collectAsState().value
    var contact by rememberSaveable { mutableStateOf("") }
    var every by rememberSaveable { mutableIntStateOf(60) }
    var ending by remember { mutableStateOf(false) }
    var refused by remember { mutableStateOf(false) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { CheckIn.load(context); while (true) { now = System.currentTimeMillis(); delay(1000) } }
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        refused = !CheckIn.notificationsAllowed(context)
        if (!refused) CheckIn.start(context, contact, every)
    }
    val start = {
        val wanted = buildList {
            if (android.os.Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            if (Node.prefs.usePhoneGps && !Node.hasLocation(context)) { add(Manifest.permission.ACCESS_FINE_LOCATION); add(Manifest.permission.ACCESS_COARSE_LOCATION) }
        }
        // Already granted permissions answer at once.
        permissions.launch(wanted.toTypedArray())
    }
    val t = trip
    Column(Modifier.fillMaxWidth()) {
        if (t == null) {
            TripLead("Going somewhere alone? Pick a person who gets an alarm if you stop answering.")
            val problem = CheckIn.blocked()
            if (problem.isNotEmpty()) TripWarn(problem)
            if (contact.isEmpty()) {
                GroupTitle("Who should get the alarm?")
                People { contact = it }
            } else {
                TripHead(friendlyName(Node.label(contact)))
                GroupTitle("Ask me every")
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    CheckInRules.CHOICES.forEach { m ->
                        FilterChip(selected = every == m, onClick = { every = m }, label = { RawText(CheckInRules.interval(m), maxLines = 1) })
                    }
                }
                TripButton("Start", enabled = problem.isEmpty()) { start() }
                TripSecond("Choose another") { contact = "" }
                if (refused) TripWarn("Notifications are off, so the phone cannot warn you.")
                TripMuted("They are told when it starts and when it ends.")
                if (PositionSource.radio(Node.stats.value) == null && !(Node.prefs.usePhoneGps && Node.hasLocation(context)))
                    TripMuted("The alarm can carry your position if you allow location or use a radio with GPS.")
                PhoneChecks()
            }
        } else {
            val name = friendlyName(Node.label(t.contact))
            when (t.phase) {
                CheckInRules.Phase.RUN -> {
                    TripLead(tr("It is on. {0} gets an alarm if you do not answer in time.", name))
                    RawText(mmss(t.due - now), Modifier.fillMaxWidth(), fontSize = 56.sp, lineHeight = 64.sp, fontWeight = FontWeight.ExtraBold, textAlign = TextAlign.Center)
                    TripMuted(tr("Answer before {0}", CheckInRules.clock(t.due, now)))
                }
                CheckInRules.Phase.WARN -> {
                    TripHead("Are you OK?", MaterialTheme.colorScheme.error)
                    TripLead(tr("Tap the button, or {0} gets an alarm in {1}.", name, mmss(t.warnedAt + CheckInRules.GRACE_MS - now)))
                }
                CheckInRules.Phase.ALARM -> {
                    TripHead("The alarm has been sent", MaterialTheme.colorScheme.error)
                    TripLead(tr(alarmState(t)))
                }
            }
            TripButton("I am OK", height = 96) { CheckIn.ok(context) }
            TripSecond("End the trip") { ending = true }
            if (conn.state != Conn.State.ONLINE) TripWarn("No connection right now. Nothing can be sent until it is back.")
            PhoneChecks()
            TripMuted(
                t.pos?.let { tr("Last position {0} at {1}.", CheckInRules.coords(it), CheckInRules.clock(it.at, now)) }
                    ?: tr("No position yet. The alarm is sent without one."),
            )
        }
        HonestNote()
        Fold2("Details") {
            TripMuted("The warning rings with the alarm volume. If you do not answer within 5 minutes, the alarm is sent as an ordinary message. Without a confirmation it is sent again, 3 times in all.")
            TripMuted("It keeps working with the screen off. It stops working if the phone is off or out of battery, if Må:rse is force stopped, or if there is no connection to your contact.")
            TripMuted("After the phone has restarted, open Må:rse once to be sure that the connection is back.")
        }
        if (ending) AlertDialog(
            onDismissRequest = { ending = false }, text = { Text("End the trip? Your contact is told that you are fine.") },
            confirmButton = { TextButton({ CheckIn.end(context); contact = ""; ending = false }) { Text("End the trip") } },
            dismissButton = { TextButton({ ending = false }) { Text("Cancel") } },
        )
    }
}

@Composable
private fun Fold2(title: String, content: @Composable () -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    TextButton({ open = !open }, Modifier.padding(horizontal = 12.dp)) { Text(tr(title) + if (open) " ▴" else " ▾") }
    if (open) content()
}

/** The warning on top of whatever the app shows. */
@Composable
fun CheckInDialog() {
    val context = LocalContext.current
    val trip by CheckIn.trip.collectAsState()
    var hidden by remember { mutableStateOf<CheckInRules.Phase?>(null) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val t = trip ?: return
    if (t.phase == CheckInRules.Phase.RUN) { hidden = null; return }
    LaunchedEffect(t.phase) { while (true) { now = System.currentTimeMillis(); delay(1000) } }
    if (hidden == t.phase) return
    val name = friendlyName(Node.label(t.contact))
    AlertDialog(
        onDismissRequest = { hidden = t.phase },
        title = { Text(if (t.phase == CheckInRules.Phase.WARN) "Are you OK?" else "The alarm has been sent") },
        text = {
            Text(
                if (t.phase == CheckInRules.Phase.WARN) tr("Tap the button, or {0} gets an alarm in {1}.", name, mmss(t.warnedAt + CheckInRules.GRACE_MS - now))
                else tr("Tap I am OK to tell {0} that you are fine", name),
            )
        },
        confirmButton = { Button({ CheckIn.ok(context) }, Modifier.heightIn(min = 56.dp)) { Text("I am OK", style = MaterialTheme.typography.titleLarge) } },
        dismissButton = { TextButton({ hidden = t.phase }) { Text("Close") } },
    )
}

// ---------- a message's journey ----------

private fun legText(leg: JourneyRules.Leg, sf: Int): String = when {
    leg.internet -> tr("over the internet")
    leg.worst == null -> tr("by radio, signal not known")
    else -> tr("by radio: {0}", tr(SignalRules.word(SignalRules.percent(leg.worst!!, sf))))
}

private fun stopName(way: JourneyRules.Way, i: Int): String = when {
    i == 0 -> tr("You")
    else -> way.stops[i].name?.let { friendlyName(it) } ?: tr("Unknown stop")
}

private fun summary(way: JourneyRules.Way): String = when (val between = way.stops.size - 2) {
    0 -> tr("Straight to them")
    1 -> tr("Through 1 stop")
    else -> tr("Through {0} stops", between)
}

@Composable
private fun WayView(v: Journey.View, way: JourneyRules.Way) {
    val radio by Node.radio.collectAsState()
    val sf = radio?.sf ?: SignalRules.SF
    TripHead(summary(way))
    val internet = way.legs.count { it.internet }
    if (internet == way.legs.size) TripLead("The whole way goes over the internet.")
    else if (internet > 0) TripLead("Part of the way goes over the internet.")
    way.legs.filter { !it.internet }.mapNotNull { it.worst }.minOrNull()?.let {
        TripLead(tr("Weakest radio part: {0}", tr(SignalRules.word(SignalRules.percent(it, sf)))))
    }
    val placed = way.stops.indices.filter { way.stops[it].geo != null }
    val missing = way.stops.size - placed.size
    if (placed.size >= 2) {
        val names = placed.map { "${it + 1} ${stopName(way, it)}" to way.stops[it].geo!! }
        val ends = setOf(0, way.stops.lastIndex).filter { it in placed }.map { "${it + 1} ${stopName(way, it)}" }.toSet()
        JourneyMap(names, ends, JourneyRules.lines(way), Modifier.fillMaxWidth().height(300.dp))
        if (missing > 0) TripMuted(if (missing == 1) tr("1 stop has no known position and is not on the map.") else tr("{0} stops have no known position and are not on the map.", missing))
    } else TripMuted("Too few positions are known to draw a map.")
    way.stops.indices.forEach { i ->
        Row(
            Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(14.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            RawText("${i + 1}", fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
            Column(Modifier.weight(1f)) {
                RawText(stopName(way, i), fontWeight = FontWeight.SemiBold)
                if (way.stops[i].geo == null) TextSmall("Position not known")
            }
        }
        way.legs.getOrNull(i)?.let { leg ->
            RawText("↓ " + legText(leg, sf), Modifier.padding(start = 34.dp, top = 4.dp, bottom = 4.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun TextSmall(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
fun JourneyPage() {
    val context = LocalContext.current
    val view by Journey.view.collectAsState()
    Node.conn.collectAsState().value
    Node.nodes.collectAsState().value
    Node.msgVersion.collectAsState().value
    val phone = rememberPhonePosition()?.let { CarMap.Geo(it.latitude, it.longitude) }
    var target by rememberSaveable { mutableStateOf(view?.target ?: "") }
    var test by rememberSaveable { mutableStateOf(false) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { KnownNodes.refresh(context); while (true) { now = System.currentTimeMillis(); delay(1000) } }
    Column(Modifier.fillMaxWidth()) {
        TripLead("See which way a message to someone takes right now.")
        val problem = Journey.blocked()
        if (problem.isNotEmpty()) TripWarn(problem)
        if (target.isEmpty()) {
            GroupTitle("Who?")
            People { Journey.reset(); target = it }
            return@Column
        }
        val v = view?.takeIf { it.target == target }
        TripHead(friendlyName(Node.label(target)))
        val waiting = v?.phase == Journey.Phase.WAIT
        // After no answer the node's own search may still be running: not asked again at once.
        val wait = if (v == null) 0 else if (v.phase == Journey.Phase.NO_ANSWER) v.at + 60_000 - now else v.at + JourneyRules.AGAIN_MS - now
        TripButton(if (waiting) "Looking for the way…" else "Show the way", enabled = problem.isEmpty() && !waiting && wait <= 0) { Journey.look(target, test, phone) }
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Also send them a short test message they can read", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Switch(test, { test = it })
        }
        TripSecond("Choose another") { Journey.reset(); target = "" }
        if (v != null) {
            when (v.phase) {
                Journey.Phase.WAIT -> TripMuted("This can take half a minute.")
                Journey.Phase.NO_ANSWER -> { TripHead("No answer"); TripLead("They may be switched off or out of reach right now. A message can still wait for them in a post office.") }
                Journey.Phase.ERROR -> { TripHead("That did not work"); TripLead(v.error) }
                Journey.Phase.DONE -> v.way?.let { WayView(v, it) }
            }
            v.testRow?.let { row ->
                val status = Node.db.messages("dm:$target", 100).firstOrNull { it.id == row }?.status
                if (status != null) TripMuted(
                    tr(
                        "Test message: {0}",
                        tr(
                            when {
                                status == "delivered" -> "delivered"
                                status == "mailbox" -> "waiting in a post office"
                                status == "queued" -> "waiting to be sent"
                                status.startsWith("error") -> "not sent"
                                else -> "sent, not confirmed yet"
                            },
                        ),
                    ),
                )
            }
        }
        Fold2("Details") {
            TripMuted("One small test packet is sent each time you tap. The first look at a contact may also search the network once for the way. Nothing appears in their chat.")
            TripMuted("This is the way right now. The next message can go another way, and mail kept in a post office takes another path.")
            TripMuted("A part is shown as internet when both ways report exactly +10 dB, the fixed value for internet links. A very good radio link can by chance read the same.")
            v?.way?.let { way ->
                way.legs.forEachIndexed { i, leg ->
                    TripMuted("${i + 1} → ${i + 2}: ${leg.out?.let { "$it dB" } ?: "–"} / ${leg.back?.let { "$it dB" } ?: "–"}" + way.stops[i + 1].id.let { if (it.isEmpty()) "" else "  ($it)" })
                }
                TripMuted(tr("Answer after {0} s", "%.1f".format(v.tookMs / 1000.0)))
            }
        }
    }
}
