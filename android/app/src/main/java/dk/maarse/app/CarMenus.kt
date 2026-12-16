package dk.maarse.app

import androidx.car.app.CarContext
import androidx.car.app.CarToast
import androidx.car.app.Screen
import androidx.car.app.constraints.ConstraintManager
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.Header
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.MessageTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.car.app.model.Toggle
import androidx.car.app.navigation.model.MapWithContentTemplate
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import dk.maarse.app.ui.NodeKind
import dk.maarse.app.ui.kindOf
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// The car's menus, in the same order as the phone: Contacts and You (Chats is CarMessagesScreen). The car allows six
// rows in a list and five screens on top of each other, so no list here is longer and nothing is nested deeper.

private fun header(title: String) = Header.Builder().setStartHeaderAction(Action.BACK).setTitle(title).build()

private fun limit(context: CarContext) =
    context.getCarService(ConstraintManager::class.java).getContentLimit(ConstraintManager.CONTENT_LIMIT_TYPE_LIST)

private fun toast(context: CarContext, text: String) = CarToast.makeText(context, text, CarToast.LENGTH_LONG).show()

/** A screen that is one list. [rows] is asked again every few seconds while the screen shows. */
abstract class CarListScreen(carContext: CarContext, private val title: String, private val every: Long = 5_000, private val live: Boolean = true) : Screen(carContext) {
    private var job: kotlinx.coroutines.Job? = null
    /** What the list on the screen says now. */
    private var shown = ""

    private fun signature() = rows().joinToString { it.title + it.text + it.on }

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                job = lifecycleScope.launch {
                    var first = true
                    while (true) {
                        poll()
                        // The first answer is shown soon; after that the list is looked at now and then.
                        delay(if (first) 1_000 else every)
                        first = false
                        // Only what changed is redrawn: the car counts redraws.
                        if (signature() != shown) invalidate()
                        // The car counts a list with other rows as a new screen, and allows only a few.
                        if (!live && shown.isNotEmpty()) break
                    }
                }
            }

            override fun onStop(owner: LifecycleOwner) { job?.cancel() }
        })
    }

    /** One row: [open] makes it lead on, [on] with [set] makes it a switch. */
    class Item(val title: String, val text: String = "", val on: Boolean? = null, val set: ((Boolean) -> Unit)? = null, val open: (() -> Unit)? = null)

    abstract fun rows(): List<Item>
    open fun poll() {}
    open val empty: String get() = tr("Nothing here yet")

    protected fun go(screen: Screen) = screenManager.push(screen)

    override fun onGetTemplate(): Template {
        val items = ItemList.Builder().setNoItemsMessage(empty)
        shown = signature()
        val all = rows()
        val room = limit(carContext)
        // What does not fit is said, not silently left out.
        val fits = if (all.size <= room) all else all.take(room - 1) + Item(tr("{0} more on the phone", all.size - room + 1))
        fits.forEach { item ->
            val row = Row.Builder().setTitle(item.title.ifBlank { "–" })
            if (item.text.isNotBlank()) row.addText(item.text)
            val set = item.set
            if (item.on != null && set != null) row.setToggle(Toggle.Builder { set(it); invalidate() }.setChecked(item.on).build())
            else item.open?.let { open -> row.setBrowsable(true); row.setOnClickListener { open() } }
            items.addItem(row.build())
        }
        return frame(ListTemplate.Builder().setHeader(header(title)).setSingleList(items.build()).build())
    }

    /** Where the list is put: it fills the screen unless a screen wants it beside the map. */
    protected open fun frame(list: ListTemplate): Template = list
}

private fun heard(n: NodeEntry) = if (n.lastHeard <= 0) tr("Not heard yet") else {
    val min = ((System.currentTimeMillis() - n.lastHeard) / 60_000).coerceAtLeast(0)
    when { min < 1 -> tr("Heard just now"); min < 60 -> tr("Heard {0} min ago", min); min < 1440 -> tr("Heard {0} h ago", min / 60); else -> tr("Heard {0} days ago", min / 1440) }
}

private fun name(addr: String) = CarInbox.spokenName(Node.label(addr))

private fun sensorAddresses() = Sensors.list.value.orEmpty().map { it.node }.toSet()

// ---------- Contacts ----------

class CarContactsScreen(carContext: CarContext, private val map: CarMapController) : CarListScreen(carContext, tr("Contacts")) {
    override fun poll() { Sensors.refresh() }

    override fun rows(): List<Item> {
        val nodes = Node.nodes.value.values.filter { it.addr !in sensorAddresses() }
        val repeaters = nodes.count { kindOf(it) == NodeKind.REPEATER }
        val sensors = Sensors.list.value.orEmpty()
        val alarms = sensors.count { it.alarm != null }
        return listOf(
            Item(tr("People"), tr("{0} known", nodes.size - repeaters)) { go(CarNodesScreen(carContext, map, repeaters = false)) },
            Item(tr("Repeaters"), tr("{0} known", repeaters)) { go(CarNodesScreen(carContext, map, repeaters = true)) },
            Item(tr("Sensors"), if (alarms > 0) tr("{0} with an alarm", alarms) else tr("{0} known", sensors.size)) { go(CarSensorsScreen(carContext)) },
        )
    }
}

/** People or repeaters, the named ones first, then the ones heard last. */
private class CarNodesScreen(carContext: CarContext, private val map: CarMapController, private val repeaters: Boolean) :
    CarListScreen(carContext, tr(if (repeaters) "Repeaters" else "People"), live = false) {
    override val empty get() = tr("Nobody heard yet")

    override fun rows(): List<Item> = Node.nodes.value.values
        .filter { (kindOf(it) == NodeKind.REPEATER) == repeaters && it.addr !in sensorAddresses() }
        .sortedWith(compareByDescending<NodeEntry> { Node.nicknames.value.containsKey(it.addr) }.thenByDescending { it.lastHeard })
        .map { n -> Item(name(n.addr), heard(n)) { go(CarNodeScreen(carContext, map, n.addr, repeaters)) } }
}

private class CarNodeScreen(carContext: CarContext, private val map: CarMapController, private val addr: String, private val repeater: Boolean) :
    CarListScreen(carContext, name(addr)) {
    private fun call() {
        // The car cannot ask for the microphone: the phone must have allowed it.
        if (carContext.checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != android.content.pm.PackageManager.PERMISSION_GRANTED)
            toast(carContext, tr("Allow the microphone on the phone first"))
        else { Calls.start(addr); invalidate() }
    }

    /** Call, or hang up: a car without its own call screen has no other way to end it. */
    private fun callRow(): Item? {
        val s = Calls.state.value
        if (repeater || !Calls.possible() || !CallTelecom.available) return null
        if (s.phase == Calls.Phase.IDLE || s.peer != addr) return Item(tr("Call this person"), tr("Over the internet")) { call() }
        return Item(tr("Hang up"), if (s.phase == Calls.Phase.CALLING) tr("Calling…") else "") { Calls.hangup(); invalidate() }
    }

    override fun rows(): List<Item> {
        val n = Node.nodes.value[addr] ?: return emptyList()
        return listOfNotNull(
            Item(tr("Last heard"), heard(n)),
            n.hops?.let { Item(tr("Distance in the network"), if (it == 0) tr("Direct") else if (it == 1) tr("1 hop") else tr("{0} hops", it)) },
            n.mv?.let { Item(tr("Battery"), "%.1f V".format(it / 1000.0)) },
            callRow(),
            if (repeater) Item(tr("Ping test"), tr("Loss and round trip")) { go(CarToolScreen(carContext, map, PingTool(addr))) }
            else Item(tr("Send a quick message")) { go(CarQuickReplyScreen(carContext, "dm:$addr", name(addr))) },
        )
    }
}

// ---------- sensors ----------

private fun reading(c: SensorChan) = c.value?.let { (if (it == Math.floor(it)) "%.0f".format(it) else "%.1f".format(it)) + " " + c.unit }?.trim() ?: "–"

/** How old a reading is: a number without its age can mislead. */
private fun age(t: Long): String? {
    if (t <= 0) return null
    val min = ((System.currentTimeMillis() / 1000 - t) / 60).coerceAtLeast(0)
    return when { min < 1 -> tr("just now"); min < 60 -> tr("{0} min ago", min); min < 1440 -> tr("{0} h ago", min / 60); else -> tr("{0} days ago", min / 1440) }
}

/** The sensors and what they read. With a [map] it is a panel beside the map, without one it fills the screen. */
class CarSensorsScreen(carContext: CarContext, private val map: CarMapController? = null) : CarListScreen(carContext, tr("Sensors")) {
    override val empty get() = tr("No sensors. Set one up on the phone when parked.")
    override fun poll() { Sensors.refresh() }

    override fun frame(list: ListTemplate): Template = map?.let {
        MapWithContentTemplate.Builder().setContentTemplate(list).setMapController(it.buttons()).build()
    } ?: list

    override fun rows(): List<Item> = Sensors.list.value.orEmpty()
        .sortedWith(compareByDescending<SensorInfo> { it.favourite }.thenBy { it.title })
        .map { s ->
            val values = s.channels.filter { c -> s.outputs.none { it.chan == c.chan } }.take(3).joinToString(" · ") { reading(it) }
            val text = listOfNotNull(values.ifBlank { null }, s.alarm?.let { tr("Alarm: {0}", it) } ?: if (s.quiet) tr("No news for a while") else null).joinToString(" · ")
            Item(s.title, text) { go(CarSensorScreen(carContext, s.node)) }
        }
}

/** One sensor: its alarm, its switches, its readings and the alarms it has had. */
private class CarSensorScreen(carContext: CarContext, private val node: String) :
    CarListScreen(carContext, Sensors.list.value?.firstOrNull { it.node == node }?.title ?: tr("Sensor")) {
    override fun poll() { Sensors.refresh() }

    override fun rows(): List<Item> {
        val s = Sensors.list.value?.firstOrNull { it.node == node } ?: return emptyList()
        val raised = s.alarm
        val alarm = Item(tr("Alarm"), if (raised == null) tr("None") else raised + " · " + tr("Press to mark it as seen"),
            open = if (raised == null) null else ({ Sensors.dismiss(node); toast(carContext, tr("Marked as seen")) }))
        val outputs = s.outputs.map { o ->
            val on = o.wanted ?: o.on ?: false
            Item(o.name.ifBlank { tr("Output {0}", o.output + 1) }, if (o.waiting) tr("Waiting for the sensor") else "", on = on, set = { want ->
                Sensors.setOutput(node, o.output, want, null) { error -> if (error != null) toast(carContext, error) else Sensors.refresh() }
            })
        }
        val history = Item(tr("Alarm history")) { go(CarAlarmsScreen(carContext, node)) }
        // Six rows: alarm and switches first, the history last, readings in what is left.
        val free = 6 - outputs.size - 2
        val readings = s.channels.filter { c -> s.outputs.none { it.chan == c.chan } }.take(free.coerceAtLeast(0))
            .map { Item(tr(it.name.ifBlank { "Reading" }), listOfNotNull(reading(it), age(it.t)).joinToString(" · ")) }
        return listOf(alarm) + outputs + readings + history
    }
}

private class CarAlarmsScreen(carContext: CarContext, private val node: String) : CarListScreen(carContext, tr("Alarm history")) {
    private var alarms: List<Triple<Long, Boolean, String>> = emptyList()
    override val empty get() = tr("No alarms")

    init { Sensors.alarms(node) { alarms = it; invalidate() } }

    override fun rows(): List<Item> = alarms.sortedByDescending { it.first }.map { (t, raised, text) ->
        Item(text.ifBlank { tr("Alarm") }, java.text.SimpleDateFormat("d MMM HH:mm", java.util.Locale.getDefault()).format(java.util.Date(t * 1000)) +
            " · " + tr(if (raised) "started" else "ended"))
    }
}

// ---------- You ----------

private fun networkStatus(): String {
    val conn = Node.conn.value
    return when {
        conn.state != Conn.State.ONLINE -> tr("Not connected")
        Node.offline.value -> tr("No connection")
        else -> tr("All good")
    }
}

class CarYouScreen(carContext: CarContext, private val map: CarMapController) : CarListScreen(carContext, tr("You")) {
    override fun rows(): List<Item> = listOf(
        Item(tr("Emergency message"), tr("Sends your position to #nød and your favourites")) { go(CarEmergencyScreen(carContext, map)) },
        Item(tr("Network"), networkStatus()) { go(CarNetworkScreen(carContext, map)) },
        Item(tr("Radio"), tr("Connection, battery, GPS")) { go(CarRadioScreen(carContext, map)) },
        Item(tr("Tools"), tr("Spectrum, recordings, war driving")) { go(CarToolsScreen(carContext, map)) },
        Item(tr("Are you OK?"), if (CheckIn.active) tr("It is on") else tr("A contact gets an alarm if you stop answering")) { go(CarCheckInScreen(carContext)) },
        Item(tr("Settings"), tr("Name, sounds, language, MeshCore")) { go(CarSettingsScreen(carContext)) },
    )
}

private class CarNetworkScreen(carContext: CarContext, private val map: CarMapController) : CarListScreen(carContext, tr("Network")) {
    override fun poll() {
        Node.send(Cmd.getStats())
        Node.send(Cmd.getNeighbors())
        if (Calls.possible()) Node.send(Cmd.getBackbones())
    }

    override fun rows(): List<Item> {
        val links = Node.backbones.value.size
        val role = Node.stats.value[7]?.let { tr(Names.ROLES.getOrElse(it) { "" }) } ?: "–"
        val alerts = Node.alerts.value
        return listOf(
            Item(tr("Status"), networkStatus() + " · " + if (links == 1) tr("1 internet link") else tr("{0} internet links", links)),
            Item(tr("Neighbours"), if (Node.neighbors.value.size == 1) tr("1 radio nearby") else tr("{0} radios nearby", Node.neighbors.value.size)) { go(CarNeighboursScreen(carContext)) },
            Item(tr("Role"), role, open = { toast(carContext, tr("Change the role on the phone when parked")) }),
            Item(tr("Alerts"), alerts.lastOrNull()?.text ?: tr("None received")),
            Item(tr("Ping test"), tr("Loss and round trip")) { go(CarPickNodeScreen(carContext, tr("Ping test"), repeatersOnly = false) { CarToolScreen(carContext, map, PingTool(it)) }) },
            Item(tr("Network crawl"), tr("Who hears whom")) { go(CarPickNodeScreen(carContext, tr("Network crawl"), repeatersOnly = true) { CarToolScreen(carContext, map, CrawlTool(it)) }) },
        )
    }

    override fun onGetTemplate(): Template {
        val list = super.onGetTemplate() as ListTemplate
        // "Announce now" is an action of this page, not a seventh row.
        val announce = Action.Builder().setTitle(tr("Announce")).setOnClickListener {
            Node.send(Cmd.announce()); toast(carContext, tr("Announced"))
        }.build()
        return ListTemplate.Builder().setHeader(Header.Builder().setStartHeaderAction(Action.BACK).setTitle(tr("Network")).addEndHeaderAction(announce).build())
            .setSingleList(list.singleList!!).build()
    }
}

private class CarNeighboursScreen(carContext: CarContext) : CarListScreen(carContext, tr("Neighbours"), live = false) {
    override val empty get() = tr("No radio heard nearby")
    override fun poll() { Node.send(Cmd.getNeighbors()) }
    override fun rows(): List<Item> = Node.neighbors.value.sortedBy { it.prefix }.map { Item(Node.nodes.value.keys.firstOrNull { a -> a.startsWith(it.prefix) }?.let { a -> name(a) } ?: it.prefix, tr("Signal {0} dB", it.snr)) }
}

private class CarRadioScreen(carContext: CarContext, private val map: CarMapController) : CarListScreen(carContext, tr("Radio")) {
    override fun poll() { Node.send(Cmd.getStats()) }

    override fun rows(): List<Item> {
        val s = Node.stats.value
        return listOf(
            Item(tr("Connection"), tr(Node.conn.value.text).ifBlank { networkStatus() }) { toast(carContext, tr("Change the connection on the phone when parked")) },
            Item(tr("Battery and temperature"), s[85]?.let { "$it %" } ?: "–") { go(CarToolScreen(carContext, map, PowerTool())) },
            Item(tr("GPS"), s[103]?.let { tr("{0} satellites in use", it) } ?: "–") { go(CarToolScreen(carContext, map, GpsTool(map))) },
            Item(tr("Use the phone's GPS"), tr("When the radio has no position of its own"), on = Node.prefs.usePhoneGps, set = {
                Node.setUsePhoneGps(it); map.startLocation(); map.draw()
            }),
            Item(tr("Firmware"), tr("Updated on the phone or computer, not while driving")),
        )
    }
}

private class CarToolsScreen(carContext: CarContext, private val map: CarMapController) : CarListScreen(carContext, tr("Tools")) {
    private fun tool(t: CarTool) = Item(t.title, t.about) { go(CarToolScreen(carContext, map, t)) }

    override fun rows(): List<Item> = listOf(
        tool(ScanTool()), tool(SpectrumTool()), tool(RecordingTool()), tool(SignalTool()), tool(DhtTool()),
        Item(tr("War driving"), tr("Options and report")) { go(CarWarDriveOptionsScreen(carContext)) },
    )
}

private class CarWarDriveOptionsScreen(carContext: CarContext) : CarListScreen(carContext, tr("War driving")) {
    override fun rows(): List<Item> = listOf(
        Item(tr("Save war driving report"), tr("A table in the phone's Downloads folder")) {
            val file = Mapping.save(carContext)
            toast(carContext, if (file != null) tr("Saved in Downloads: {0}", file) else tr("Nothing to save yet"))
        },
        Item(tr("Scan while war driving"), tr("Asks who is in reach; uses a little airtime"), on = Mapping.scanning(carContext), set = { Mapping.setScanning(carContext, it) }),
        Item(tr("Next repeater"), tr("Shows the next repeater ahead while driving"), on = CarSettings.nextRepeater(carContext), set = { CarSettings.setNextRepeater(carContext, it) }),
    )
}

/** "Are you OK?": answer it, end it, or start it with someone. */
private class CarCheckInScreen(carContext: CarContext) : CarListScreen(carContext, tr("Are you OK?")) {
    override val empty get() = tr("Nobody to tell yet. Add a contact on the phone.")

    override fun rows(): List<Item> {
        if (CheckIn.active) return listOf(
            Item(tr("I am OK"), tr("Starts the time again")) { CheckIn.ok(carContext); toast(carContext, tr("Good. The time starts again.")) },
            Item(tr("Stop"), tr("Turns it off")) { CheckIn.end(carContext); invalidate() },
        )
        return Node.nodes.value.values.filter { kindOf(it) != NodeKind.REPEATER && Node.nicknames.value.containsKey(it.addr) }
            .sortedByDescending { it.lastHeard }.map { n ->
                Item(name(n.addr), tr("Ask me every 30 minutes")) {
                    val why = CheckIn.blocked()
                    if (why.isNotEmpty()) toast(carContext, tr(why)) else { CheckIn.start(carContext, n.addr, 30); invalidate() }
                }
            }
    }
}

private class CarSettingsScreen(carContext: CarContext) : CarListScreen(carContext, tr("Settings")) {
    override fun rows(): List<Item> {
        val atak = Node.prefs.atak
        return listOf(
            Item(tr("Name and position"), Node.me.value?.name.orEmpty()) { go(CarPositionScreen(carContext)) },
            Item(tr("Notifications and sounds"), tr("Messages and channels")) { go(CarNotificationsScreen(carContext)) },
            Item(tr("Language"), if (I18n.choice == I18n.AUTO) tr("Automatic") else I18n.languages.firstOrNull { it.code == I18n.choice }?.name ?: "English") { go(CarLanguageScreen(carContext)) },
            Item(tr("MeshCore"), if (Node.meshcoreAccess.value.key != null) tr("Set up") else tr("Set up on the phone")),
            Item("ATAK", tr("Share with the ATAK app on the phone"), on = atak, set = { AtakBridge.setEnabled(it) }),
            Item(tr("Account and devices"), tr("Backup and new devices are done on the phone")),
        )
    }
}

private class CarNotificationsScreen(carContext: CarContext) : CarListScreen(carContext, tr("Notifications and sounds")) {
    override fun rows(): List<Item> = listOf(
        Item(tr("Direct messages"), tr("Notify when someone writes to you"), on = Node.prefs.notifyMessages, set = { Node.prefs.notifyMessages = it }),
        Item(tr("Channel messages"), tr("Notify about new messages in your channels"), on = Node.prefs.notifyChannels, set = { Node.prefs.notifyChannels = it }),
        Item(tr("Sounds"), tr("Chosen on the phone")),
    )
}

private class CarLanguageScreen(carContext: CarContext) : CarListScreen(carContext, tr("Language")) {
    override fun rows(): List<Item> =
        (listOf(I18n.AUTO to tr("Automatic"), "en" to "English") + I18n.languages.map { it.code to it.name }).map { (code, label) ->
            Item(label, if (I18n.choice == code) tr("Chosen") else "") { I18n.setChoice(carContext, code); screenManager.popToRoot() }
        }
}

/** How precisely others see where you are. The name is typed on the phone: the car has no keyboard while driving. */
private class CarPositionScreen(carContext: CarContext) : CarListScreen(carContext, tr("Name and position")) {
    override fun poll() { Node.send(Cmd.getSharing()) }

    override fun rows(): List<Item> {
        val name = Item(tr("Name"), Node.me.value?.name?.takeIf { it.isNotBlank() } ?: tr("No name yet")) { toast(carContext, tr("Change the name on the phone when parked")) }
        val s = Node.sharing.value ?: return listOf(name)
        fun send(prec: Int = s.prec, telemetry: Boolean = s.telemetry) {
            Node.send(Cmd.setSharing(prec, (s.lat * 1e7).toInt(), (s.lon * 1e7).toInt(), telemetry, s.moves, s.carry))
            Node.send(Cmd.getSharing())
        }
        return listOf(
            name,
            Item(tr("Share my position"), tr("Roughly where you are"), on = s.prec > 0, set = { send(prec = if (it) 1 else 0) }),
            Item(tr("Share battery and uptime"), tr("Helps others see if a node is healthy."), on = s.telemetry, set = { send(telemetry = it) }),
        )
    }
}

/** The bar of buttons on the car's map: the same places as the phone. */
fun carTabs(context: CarContext, push: (Screen) -> Unit, map: CarMapController, extra: Action): ActionStrip {
    fun button(icon: Int, open: () -> Screen) = Action.Builder().setIcon(carIcon(context, icon)).setOnClickListener { push(open()) }
        .apply { if (BuildConfig.CAR_NAVIGATION) setFlags(Action.FLAG_IS_PERSISTENT) }.build()
    return ActionStrip.Builder()
        .addAction(button(R.drawable.ic_message) { CarMessagesScreen(context) })
        .addAction(button(R.drawable.ic_contacts) { CarContactsScreen(context, map) })
        .addAction(button(R.drawable.ic_person) { CarYouScreen(context, map) })
        .addAction(extra)
        .build()
}
