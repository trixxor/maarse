package dk.maarse.app

import androidx.car.app.CarContext
import androidx.car.app.Screen
import androidx.car.app.constraints.ConstraintManager
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.Header
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.Pane
import androidx.car.app.model.PaneTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.car.app.navigation.model.MapWithContentTemplate
import androidx.car.app.navigation.model.NavigationTemplate
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import dk.maarse.app.ui.NodeKind
import dk.maarse.app.ui.kindOf
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * One experimental tool on the car screen: what its page shows, what it asks the node while it is open, and its
 * start/stop button if it has one. The same data as the phone's Experimental pages.
 */
abstract class CarTool(val title: String, val about: String) {
    /** Is it measuring or asking now? Null for a tool that has nothing to start. */
    open fun running(): Boolean? = null
    open fun startOrStop(context: CarContext) {}
    /** Called while the page is open, every [every] milliseconds. */
    open fun poll() {}
    open val every: Long = 5000
    /** Called when the page is closed. */
    open fun close() {}
    abstract fun board(): CarBoard
}

private fun level(snr: Int) = if (snr >= 0) 1 else if (snr >= -10) 2 else 3

private fun name(prefix: String): String {
    val address = Node.nodes.value.keys.firstOrNull { it.startsWith(prefix) }
    return CarInbox.spokenName(address?.let { Node.label(it) } ?: prefix)
}

private fun ago(seconds: Long) = if (seconds < 60) "$seconds s" else if (seconds < 3600) "${seconds / 60} min" else "${seconds / 3600} h"

private fun needsRadio() = tr("Needs a radio connected to the phone")

/** Is the power source in these status values a radio's? Yes if the node is the radio, or a battery value came with it. */
fun radioReportsPower(s: Map<Int, Int>, mode: Mode) = mode == Mode.BLE || s[85] != null || (s[49] ?: 0) > 0

private class SpectrumTool : CarTool(tr("Spectrum scanner"), tr("Who is on the air around you")) {
    private var live = false
    private var until = 0L
    override fun running() = live
    override val every = 500L

    override fun startOrStop(context: CarContext) {
        live = !live
        if (live) {
            Node.clearSweeps()
            until = System.currentTimeMillis() + 120_000
            Node.send(Cmd.sweep(863_000, 110, 64, 255))
        } else Node.send(Cmd.sweep(0, 0, 0, 0))
    }

    // The radio stops by itself after two minutes.
    override fun poll() { if (live && System.currentTimeMillis() > until) live = false }
    override fun close() { if (live) Node.send(Cmd.sweep(0, 0, 0, 0)); live = false }

    override fun board(): CarBoard {
        val sweeps = Node.sweeps.value.filter { it.startKhz == 863_000L }
        val r = SpectrumReading.of(sweeps)
        val numbers = r?.let { tr("noise {0} dBm · strongest {1} MHz at {2} dBm", it.noiseDbm.toInt(), "%.1f".format(it.strongestMhz), it.strongestDbm.toInt()) }
        val note = when {
            live && sweeps.isEmpty() -> needsRadio()
            numbers != null -> numbers
            else -> tr("The radio hears no messages while it measures")
        }
        return CarBoard(title, note = note, picture = CarBoard.spectrum(sweeps, live))
    }
}

private class RecordingTool : CarTool(tr("Spectrum recording"), tr("Record two minutes and play it back on the phone")) {
    override fun running() = SweepRecording.active.value != null
    override val every = 1000L
    override fun startOrStop(context: CarContext) { if (SweepRecording.active.value == null) SweepRecording.start(120) else SweepRecording.finish() }

    override fun board(): CarBoard {
        val active = SweepRecording.active.value
        val saved = SweepStore.items.value
        val rows = mutableListOf(
            CarBoard.Row(tr("State"), if (active != null) tr("Recording") else tr("Stopped"), if (active != null) 1 else 0),
        )
        if (active != null) {
            val seconds = SweepRecording.elapsedMs.value / 1000
            rows += CarBoard.Row(tr("Time"), "$seconds / ${active.durationS} s", bar = seconds / active.durationS.toFloat())
            rows += CarBoard.Row(tr("Sweeps"), "${active.rec.sweeps}")
        }
        rows += CarBoard.Row(tr("Saved recordings"), "${saved.size}")
        return CarBoard(title, rows, SweepRecording.message.value.ifEmpty { needsRadio() }.let { tr(it) })
    }
}

private class SignalTool : CarTool(tr("Signal per neighbour"), tr("How well each neighbour is heard")) {
    override fun poll() { Node.send(Cmd.getNeighbors()) }

    override fun board(): CarBoard {
        val rows = Node.neighbors.value.sortedByDescending { it.snr }.map { n ->
            val radio = n.rssi != 0
            CarBoard.Row(name(n.prefix), (if (radio) "${n.snr} dB · ${n.rssi} dBm" else tr("internet link")) + " · " + ago(n.ageS),
                if (radio) level(n.snr) else 0, if (radio) (n.snr + 20) / 30f else null)
        }
        return CarBoard(title, rows.ifEmpty { listOf(CarBoard.Row(tr("Neighbours"), tr("None heard yet"))) })
    }
}

/** "Scan nearby": who answers now, and how well they hear us. */
private class ScanTool : CarTool(tr("Scan nearby"), tr("Who can be reached from here")) {
    private var asked = false
    override val every = 1000L
    override fun poll() {
        if (!asked) { asked = true; ScanNearby.start() }
    }

    override fun board(): CarBoard {
        val scan = ScanNearby.state.value
        val rows = scan.hits.map { hit ->
            val name = Node.nodes.value[hit.addr]?.let { Node.label(hit.addr) } ?: hit.addr.take(8)
            val up = hit.upSnr?.let { " · " + tr("It hears us {0} dB", it) } ?: ""
            CarBoard.Row(CarInbox.spokenName(name), tr("We hear it {0} dB", hit.snr) + up, level(hit.upSnr ?: hit.snr))
        }
        val empty = scan.note?.let { tr(it) } ?: tr(if (scan.scanning) "Scanning…" else "Nothing answered")
        return CarBoard(title, rows.ifEmpty { listOf(CarBoard.Row(title, empty)) })
    }
}

private class GpsTool(private val map: CarMapController) : CarTool(tr("GPS"), tr("Satellites, height and speed")) {
    override val every = 2000L
    override fun poll() { Node.send(Cmd.getGps()); Node.send(Cmd.getStats()) }

    /** The phone's own position, when it stands in for the radio's. */
    private fun phone(): CarBoard? {
        val l = map.location?.takeIf { Node.prefs.usePhoneGps } ?: return null
        val rows = mutableListOf(
            CarBoard.Row(tr("Source"), tr("The phone's GPS"), 1),
            CarBoard.Row(tr("Position"), "%.5f, %.5f".format(java.util.Locale.ROOT, l.latitude, l.longitude)),
        )
        if (l.hasAccuracy()) rows += CarBoard.Row(tr("Accuracy"), "± %.0f m".format(l.accuracy))
        if (l.hasAltitude()) rows += CarBoard.Row(tr("Height"), "%.0f m".format(l.altitude))
        if (l.hasSpeed()) rows += CarBoard.Row(tr("Speed"), "%.0f km/h".format(l.speed * 3.6))
        return CarBoard(title, rows, tr("The radio has no position of its own"))
    }

    override fun board(): CarBoard {
        val g = Node.gps.value
        val state = g?.state ?: Node.stats.value[105]
        if (state == null || (state != 3 && Node.prefs.usePhoneGps)) phone()?.let { return it }
        if (state == null) return CarBoard(title, listOf(CarBoard.Row(tr("State"), tr("No GPS reported"))), tr("Only a radio with a GPS module answers"))
        val rows = mutableListOf(CarBoard.Row(tr("State"), tr(GPS_STATES.getOrElse(state) { "$state" }), if (state == 3) 1 else 2))
        if (g != null) {
            rows += CarBoard.Row(tr("Satellites"), "${g.used} / ${g.view}")
            rows += CarBoard.Row(tr("Height"), g.altDm?.let { "%.0f m".format(it / 10.0) } ?: "–")
            rows += CarBoard.Row(tr("Speed"), "%.0f km/h".format(g.speedCms * 0.036))
            rows += CarBoard.Row(tr("Accuracy"), if (g.hdopX10 > 0) "± %.0f m".format(g.hdopX10 / 10.0 * 2.5) else "–")
            if (g.latE7 != 0 || g.lonE7 != 0) rows += CarBoard.Row(tr("Position"), "%.5f, %.5f".format(java.util.Locale.ROOT, g.latE7 / 1e7, g.lonE7 / 1e7))
        }
        val note = if (state == 0) tr("The GPS is on only while the radio shares its position") else ""
        return CarBoard(title, rows, note, g?.sats?.takeIf { it.isNotEmpty() }?.let { CarBoard.sky(it) })
    }
}

private class PowerTool : CarTool(tr("Battery and temperature"), tr("The radio's battery, use and temperature")) {
    override fun poll() { Node.send(Cmd.getStats()) }

    override fun board(): CarBoard {
        val s = Node.stats.value
        val rows = mutableListOf<CarBoard.Row>()
        s[85]?.let { rows += CarBoard.Row(tr("Radio battery"), "$it %", if (it < 20) 3 else if (it < 50) 2 else 1, it / 100f) }
        s[49]?.takeIf { it > 0 }?.let { rows += CarBoard.Row(tr("Voltage"), "%.2f V".format(it / 1000.0)) }
        // A phone or computer as the node reports mains power for itself; that says nothing about a radio.
        s[82]?.takeIf { radioReportsPower(s, Node.prefs.mode) }?.let { rows += CarBoard.Row(tr("Power"), if (it == 1) tr("charging or on USB power") else tr("on battery")) }
        s[119]?.takeIf { s[82] != 1 }?.let { rows += CarBoard.Row(tr("Time left"), "${it / 60} h ${it % 60} min") }
        val total = (121..124).sumOf { s[it] ?: 0 }
        if (total > 0) rows += CarBoard.Row(tr("Current"), tr("about {0} mA", "%.1f".format(total / 10.0)))
        s[86]?.let { rows += CarBoard.Row(tr("Chip temperature"), "%.1f °C".format(it / 10.0)) }
        if (rows.isEmpty()) return CarBoard(title, listOf(CarBoard.Row(tr("Radio battery"), tr("No value from a radio yet"))), needsRadio())
        return CarBoard(title, rows)
    }
}

private class PingTool(private val dest: String) : CarTool(tr("Ping test"), tr("Loss and round trip to one node")) {
    override fun running() = PingTest.run.value?.let { !it.finished } == true
    override val every = 1000L
    override fun startOrStop(context: CarContext) { if (running()) PingTest.stop() else PingTest.start(context, dest, 10, 10, true) }

    override fun board(): CarBoard {
        val rows = mutableListOf(CarBoard.Row(tr("To"), CarInbox.spokenName(Node.label(dest))))
        val run = PingTest.run.value?.takeIf { it.dest == dest }
        if (run != null) {
            val s = PingTest.summary(run, Node.nodes.value[dest]?.let { n -> n.lat?.let { lat -> n.lon?.let { lat to it } } })
            rows += CarBoard.Row(tr("Sent"), "${s.sent} / ${run.count}", bar = s.sent / run.count.toFloat())
            rows += CarBoard.Row(tr("Answered"), "${s.answered}", if (s.answered > 0) 1 else 0)
            rows += CarBoard.Row(tr("Lost"), "${s.lost} (${s.lossPct} %)", if (s.lossPct > 30) 3 else if (s.lossPct > 0) 2 else 1)
            s.avgMs?.let { rows += CarBoard.Row(tr("Round trip"), "%.1f s".format(it / 1000.0)) }
            s.farthestM?.let { rows += CarBoard.Row(tr("Farthest"), "%.1f km".format(it / 1000.0)) }
            run.pings.lastOrNull { it.path.isNotEmpty() }?.let { rows += CarBoard.Row(tr("Last route"), it.path) }
        }
        return CarBoard(title, rows, tr("Ten pings, ten seconds apart; each one uses airtime"))
    }
}

private class CrawlTool(private val start: String) : CarTool(tr("Network crawl"), tr("Who hears whom, asked of the repeaters")) {
    override fun running() = Crawl.run.value?.let { !it.finished } == true
    override val every = 1000L
    override fun startOrStop(context: CarContext) { if (running()) Crawl.stop() else Crawl.start(start, 20, 3, 15) }

    override fun board(): CarBoard {
        val rows = mutableListOf(CarBoard.Row(tr("From"), CarInbox.spokenName(Node.label(start))))
        Crawl.run.value?.takeIf { it.start == start }?.let { run ->
            val s = Crawl.summary(run)
            rows += CarBoard.Row(tr("Asked"), "${s.asked}")
            rows += CarBoard.Row(tr("Answered"), "${s.answered}", if (s.answered > 0) 1 else 0)
            rows += CarBoard.Row(tr("No answer"), "${s.silent}", if (s.silent > 0) 2 else 0)
            rows += CarBoard.Row(tr("Links"), "${s.links}")
            rows += CarBoard.Row(tr("Uneven links"), "${s.odd}", if (s.odd > 0) 2 else 0)
            rows += CarBoard.Row(tr("Unknown nodes"), "${s.unknown}")
            run.nodes.takeLast(3).forEach { rows += CarBoard.Row(CarInbox.spokenName(Node.label(it.addr)), tr("{0} heard", it.items.size)) }
        }
        return CarBoard(title, rows, tr("Only repeaters you administer answer; it uses airtime"))
    }
}

private class DhtTool : CarTool(tr("DHT check"), tr("Does the backbone DHT work")) {
    override fun running() = DhtCheck.run.value?.let { !it.done } == true
    override val every = 1000L
    override fun startOrStop(context: CarContext) { if (!running()) DhtCheck.start() }

    override fun board(): CarBoard {
        val lines = DhtCheck.run.value?.lines.orEmpty()
        val rows = lines.map { CarBoard.Row(tr(DhtCheck.LEVELS.getOrElse(it.level) { "Info" }), it.text, when (it.level) { 1 -> 1; 2 -> 2; 3 -> 3; else -> 0 }) }
        val note = if (running()) tr("Checking…") else tr("Uses a little internet, no airtime")
        return CarBoard(title, rows.ifEmpty { listOf(CarBoard.Row(tr("State"), tr("Press the start button"))) }, note)
    }
}

private fun back(title: String) = Header.Builder().setStartHeaderAction(Action.BACK).setTitle(title).build()

/** The experimental tools. The car limits how long a list may be, so there can be a second page. */
class CarExperimentsScreen(carContext: CarContext, private val map: CarMapController, private val from: Int = 0) : Screen(carContext) {
    private class Entry(val title: String, val about: String, val open: () -> Screen)

    private fun tool(t: CarTool) = Entry(t.title, t.about) { CarToolScreen(carContext, map, t) }

    private fun entries(): List<Entry> {
        val ping = PingTool("")
        val crawl = CrawlTool("")
        return listOf(
            tool(ScanTool()), tool(SpectrumTool()), tool(RecordingTool()), tool(SignalTool()), tool(GpsTool(map)), tool(PowerTool()),
            Entry(ping.title, ping.about) { CarPickNodeScreen(carContext, ping.title, repeatersOnly = false) { CarToolScreen(carContext, map, PingTool(it)) } },
            Entry(crawl.title, crawl.about) { CarPickNodeScreen(carContext, crawl.title, repeatersOnly = true) { CarToolScreen(carContext, map, CrawlTool(it)) } },
            tool(DhtTool()),
        )
    }

    override fun onGetTemplate(): Template {
        val limit = carContext.getCarService(ConstraintManager::class.java).getContentLimit(ConstraintManager.CONTENT_LIMIT_TYPE_LIST)
        val rest = entries().drop(from)
        val more = rest.size > limit
        val items = ItemList.Builder()
        rest.take(if (more) limit - 1 else limit).forEach { e ->
            items.addItem(Row.Builder().setTitle(e.title).addText(e.about).setBrowsable(true).setOnClickListener { screenManager.push(e.open()) }.build())
        }
        if (more) items.addItem(Row.Builder().setTitle(tr("More tools")).setBrowsable(true)
            .setOnClickListener { screenManager.push(CarExperimentsScreen(carContext, map, from + limit - 1)) }.build())
        return ListTemplate.Builder().setHeader(back(tr("Experimental"))).setSingleList(items.build()).build()
    }
}

/** Choose the node a tool works with: repeaters first, then people. */
private class CarPickNodeScreen(
    carContext: CarContext, private val title: String, private val repeatersOnly: Boolean, private val next: (String) -> Screen,
) : Screen(carContext) {
    override fun onGetTemplate(): Template {
        val limit = carContext.getCarService(ConstraintManager::class.java).getContentLimit(ConstraintManager.CONTENT_LIMIT_TYPE_LIST)
        val items = ItemList.Builder().setNoItemsMessage(tr("No known node to choose"))
        Node.nodes.value.values.filter { !repeatersOnly || kindOf(it) == NodeKind.REPEATER }
            .sortedWith(compareByDescending<NodeEntry> { kindOf(it) == NodeKind.REPEATER }.thenByDescending { it.lastHeard })
            .take(limit).forEach { n ->
                items.addItem(Row.Builder().setTitle(CarInbox.spokenName(Node.label(n.addr))).setBrowsable(true)
                    .setOnClickListener { screenManager.push(next(n.addr)) }.build())
            }
        return ListTemplate.Builder().setHeader(back(title)).setSingleList(items.build()).build()
    }
}

/** A tool's page: drawn on the car's surface, with a button back and, for some, start and stop. */
private class CarToolScreen(carContext: CarContext, private val map: CarMapController, private val tool: CarTool) : Screen(carContext) {
    private var job: Job? = null
    private var shown: Boolean? = null

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                map.board = { tool.board() }
                job = lifecycleScope.launch {
                    var asked = 0L
                    while (true) {
                        val now = System.currentTimeMillis()
                        if (now - asked >= tool.every) { asked = now; tool.poll() }
                        map.draw()
                        if (tool.running() != shown) invalidate()
                        delay(250)
                    }
                }
            }

            override fun onStop(owner: LifecycleOwner) {
                job?.cancel()
                map.board = null
                map.draw()
            }

            override fun onDestroy(owner: LifecycleOwner) = tool.close()
        })
    }

    override fun onGetTemplate(): Template {
        shown = tool.running()
        fun button(icon: Int, onClick: () -> Unit) = Action.Builder().setIcon(carIcon(carContext, icon)).setOnClickListener { onClick() }
            .apply { if (BuildConfig.CAR_NAVIGATION) setFlags(Action.FLAG_IS_PERSISTENT) }.build()
        val actions = ActionStrip.Builder().addAction(button(R.drawable.ic_back) { screenManager.pop() })
        shown?.let { running -> actions.addAction(button(if (running) R.drawable.ic_stop else R.drawable.ic_record) { tool.startOrStop(carContext); invalidate() }) }
        if (BuildConfig.CAR_NAVIGATION) return NavigationTemplate.Builder().setActionStrip(actions.build()).build()
        val panel = PaneTemplate.Builder(Pane.Builder().addRow(Row.Builder().setTitle("Må:rse").addText(tool.title).build()).build()).build()
        return MapWithContentTemplate.Builder().setContentTemplate(panel).setActionStrip(actions.build()).build()
    }
}
