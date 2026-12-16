package dk.maarse.app

import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.flow.MutableStateFlow

/**
 * "A message's journey": which way a message to a contact takes right now, from one trace route. Plain code, so it
 * can be tested without a phone. The web client has the same rules (the trip-tools block in maarse-client/index.html).
 */
object JourneyRules {
    /** The fixed signal value a host records for what comes over the internet (TCP_SNR in maarse-host). */
    const val INTERNET_SNR = 10
    /** The first trace to a contact may need a search for the way. */
    const val TIMEOUT_MS = 45_000L
    /** Between two taps. */
    const val AGAIN_MS = 10_000L

    data class Known(val addr: String, val name: String, val geo: CarMap.Geo?)

    /** A node on the way. [addr] is null when the radio's short number does not fit exactly one node we know. */
    data class Stop(val id: String, val addr: String?, val name: String?, val geo: CarMap.Geo?)

    /** From one stop to the next: how well it was heard on the way out and back. */
    data class Leg(val out: Int?, val back: Int?, val internet: Boolean) {
        val worst: Int? get() = listOfNotNull(out, back).minOrNull()
    }

    data class Way(val stops: List<Stop>, val legs: List<Leg>)

    fun stop(id: Int, nodes: List<Known>): Stop {
        val hex = id.toString(16).padStart(4, '0')
        val match = nodes.filter { it.addr.startsWith(hex) }.distinctBy { it.addr }.singleOrNull()
        return Stop(hex, match?.addr, match?.name, match?.geo)
    }

    /**
     * The trace answer as a way from [me] to [target]. [path] are the repeaters between, [out] the signal at each
     * receiving end on the way there (the target's last), [back] on the way home (ours last). A leg that reads the
     * internet value both ways is an internet leg; [ownRadioOnly]: our own node is a radio, so our first leg is not.
     */
    fun build(me: Stop, target: Stop, path: List<Int>, out: List<Int>, back: List<Int>, nodes: List<Known>, ownRadioOnly: Boolean): Way {
        val stops = listOf(me) + path.map { stop(it, nodes) } + target
        val n = stops.size - 1
        // A list that does not have one value per leg cannot be laid on the legs.
        val there = out.takeIf { it.size == n }
        val home = back.takeIf { it.size == n }
        val legs = List(n) { i ->
            val o = there?.get(i)
            val b = home?.get(n - 1 - i)
            Leg(o, b, o == INTERNET_SNR && b == INTERNET_SNR && !(i == 0 && ownRadioOnly))
        }
        return Way(stops, legs)
    }

    enum class Line { RADIO, INTERNET, UNKNOWN_BETWEEN }

    /** What to draw: from each stop with a known position to the next such stop. */
    fun lines(way: Way): List<Triple<CarMap.Geo, CarMap.Geo, Line>> {
        val placed = way.stops.indices.filter { way.stops[it].geo != null }
        return placed.zipWithNext { a, b ->
            val kind = if (b - a > 1) Line.UNKNOWN_BETWEEN else if (way.legs[a].internet) Line.INTERNET else Line.RADIO
            Triple(way.stops[a].geo!!, way.stops[b].geo!!, kind)
        }
    }

    fun testText() = tr("Test message from Må:rse. You do not need to answer.")
}

/** Runs one look at the way: one trace route per tap. */
object Journey {
    enum class Phase { WAIT, DONE, NO_ANSWER, ERROR }

    data class View(
        val target: String, val phase: Phase, val at: Long, val way: JourneyRules.Way? = null, val error: String = "",
        /** The app's row of the test message, if one was asked for. */
        val testRow: Long? = null, val tookMs: Long = 0,
    )

    val view = MutableStateFlow<View?>(null)
    private var req = -1
    /** Where the phone is, for drawing our own end of the way when the node has no position. */
    private var phone: CarMap.Geo? = null
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val timeout = Runnable { view.value?.takeIf { it.phase == Phase.WAIT }?.let { view.value = it.copy(phase = Phase.NO_ANSWER) } }

    /** Why it cannot be used now, or "". */
    fun blocked(): String = when {
        Node.prefs.mode == Mode.SERVER -> "These tools are not available while this phone runs as a server."
        Node.conn.value.state != Conn.State.ONLINE -> "Connect to your radio first."
        else -> ""
    }

    fun reset() {
        main.removeCallbacks(timeout)
        view.value = null
        req = -1
    }

    fun look(target: String, withTest: Boolean, phonePosition: CarMap.Geo? = null) {
        phone = phonePosition
        if (blocked().isNotEmpty() || view.value?.phase == Phase.WAIT) return
        var row: Long? = null
        if (withTest) {
            val conv = "dm:$target"
            val known = Node.db.messages(conv, 100).map { it.id }.toSet()
            Node.sendText(conv, JourneyRules.testText())
            row = Node.db.messages(conv, 100).lastOrNull { it.id !in known && it.mine }?.id
        }
        req = Node.req()
        view.value = View(target, Phase.WAIT, System.currentTimeMillis(), testRow = row)
        Node.send(Cmd.traceRoute(req, target))
        main.removeCallbacks(timeout)
        main.postDelayed(timeout, JourneyRules.TIMEOUT_MS)
    }

    private fun known(): List<JourneyRules.Known> {
        val mine = Node.nodes.value.values.map { n ->
            JourneyRules.Known(n.addr, Node.label(n.addr), if (n.lat != null && n.lon != null) CarMap.Geo(n.lat, n.lon) else null)
        }
        // Fixed repeaters the shared server knows a position for.
        val shared = KnownNodes.list.value
        val placed = mine.map { m -> if (m.geo != null) m else m.copy(geo = shared.firstOrNull { it.addr == m.addr }?.let { CarMap.Geo(it.lat, it.lon) }) }
        val have = mine.map { it.addr }.toSet()
        return placed + shared.filter { it.addr !in have }.map { JourneyRules.Known(it.addr, it.name.ifBlank { Node.label(it.addr) }, CarMap.Geo(it.lat, it.lon)) }
    }

    private fun ownPosition(): CarMap.Geo? = PositionSource.radio(Node.stats.value)
        ?: Node.sharing.value?.takeIf { it.prec > 0 && (it.lat != 0.0 || it.lon != 0.0) }?.let { CarMap.Geo(it.lat, it.lon) }
        ?: phone?.takeIf { Node.prefs.usePhoneGps }

    /** True if the trace answer was ours. */
    fun onTrace(ev: Ev.Trace): Boolean {
        val v = view.value ?: return false
        if (ev.req != req) return false
        // An answer that comes after we gave up still counts.
        main.removeCallbacks(timeout)
        val nodes = known()
        val target = nodes.firstOrNull { it.addr == v.target }
        val way = JourneyRules.build(
            JourneyRules.Stop("", Node.me.value?.addr, null, ownPosition()),
            JourneyRules.Stop(v.target.take(4), v.target, Node.label(v.target), target?.geo),
            ev.path, ev.out, ev.back, nodes, Node.prefs.mode == Mode.BLE,
        )
        view.value = v.copy(phase = Phase.DONE, way = way, tookMs = System.currentTimeMillis() - v.at)
        return true
    }

    /** True if the error was ours. */
    fun onError(id: Int, text: String): Boolean {
        val v = view.value ?: return false
        if (id != req) return false
        main.removeCallbacks(timeout)
        view.value = v.copy(phase = Phase.ERROR, error = text)
        return true
    }
}
