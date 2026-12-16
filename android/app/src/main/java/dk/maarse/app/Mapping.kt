package dk.maarse.app

import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import java.io.File

/**
 * War driving: where the radio hears a repeater or anchor, saved every few seconds. While the car moves the radio
 * also scans (a short question that repeaters and anchors answer, saying how well they heard us), and a place where
 * nothing answers is grey on our own map, and published as silent after two in a row. With the phone as node only the scans count (see
 * [CarMap.warDriving]). Our own repeaters and ones that move are left out. A person starts every trip.
 */
object Mapping {
    data class State(
        val active: Boolean = false,
        /** Places added to the map since the trip was started. */
        val spots: Int = 0,
        /** Points of this trip saved with all their facts (what a report and, later, an upload is made of). */
        val saved: Int = 0,
        /** The trip's ID; stays after stopping. */
        val trip: String = "",
        /** Repeaters and anchors heard over the radio since the trip was started. */
        val heard: Set<String> = emptySet(),
        val startedAt: Long = 0,
        /** The latest repeater heard for the first time this trip, for a short message. */
        val newest: String? = null,
        /** The settings of the radio, as it told with the latest scan. */
        val radio: WarDrive.Radio? = null,
        /** The latest scan did not go out: there is no radio to ask with. */
        val noRadio: Boolean = false,
        /** The route driven this trip, one position about every 15 m; stays after stopping until the next trip. */
        val track: List<CarMap.Geo> = emptyList(),
        /** What the trip found, per repeater. */
        val found: Map<String, WarFound.Found> = emptyMap(),
        /** Repeaters this phone had heard before this trip started: the others are new to it. */
        val before: Set<String> = emptySet(),
        /** Places of this trip where nothing answered (snr is [CarMap.SILENT]). */
        val quiet: List<History.Spot> = emptyList(),
        /** Metres along [track]. */
        val distanceM: Double = 0.0,
        /** The last answer of each repeater this trip: signal (dB) and when. */
        val latest: Map<String, Pair<Int, Long>> = emptyMap(),
    )

    /** The state of the trip in one short line: distance, time, cells and repeaters. Empty before the first trip. */
    fun tripLine(s: State, cells: Int, now: Long = System.currentTimeMillis()): String {
        if (s.startedAt == 0L) return ""
        val km = "%.1f km".format(s.distanceM / 1000)
        val minutes = (now - s.startedAt).coerceAtLeast(0) / 60_000
        val time = if (s.active) "${minutes / 60}:${"%02d".format(minutes % 60)}" else ""
        return listOfNotNull(km, time.ifEmpty { null }, tr("{0} cells", cells), tr("{0} repeaters", s.heard.size)).joinToString(" · ")
    }

    /** Whether a trip could start, and if not, what is missing. */
    enum class Start { OK, NO_RADIO, NO_SETUP, NO_LOCATION }

    val state = MutableStateFlow(State())

    private const val ASK_EVERY_MS = 5_250L

    private lateinit var app: Context
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val seen = HashMap<String, Int>()
    private var location: Location? = null
    /** The last scan of the trip: when and where it was asked, and what came of it. */
    private class Asked(val ms: Long, val at: PositionSource.Fix, val accM: Double?, val time: Long) {
        var sent = false
        var answered = false
    }
    private var silence = WarDrive.Silence<Asked>()
    private var asked: Asked? = null
    /** The name the trip's scans go under, so that our address is not repeated along the route. */
    private var alias = ""
    /** Nodes that have said during the trip that they move. */
    private val moving = HashSet<String>()
    private var manager: LocationManager? = null
    private val listener = LocationListener { location = it }
    private var saved: TripStore? = null
    private var waiting: TripStore? = null

    /** The saved points of all trips. */
    private var unanswered: TripStore? = null

    /** Every unanswered scan, for our own map only: never uploaded, not in the report. */
    @Synchronized fun missed(context: Context): TripStore =
        unanswered ?: TripStore(File(context.applicationContext.filesDir, "wardriving-missed.jsonl")).also { unanswered = it }

    @Synchronized fun store(context: Context): TripStore =
        saved ?: TripStore(File(context.applicationContext.filesDir, "wardriving-points.jsonl")).also { saved = it }

    /** The saved points that have not yet reached the server. */
    @Synchronized fun queue(context: Context): TripStore =
        waiting ?: TripStore(File(context.applicationContext.filesDir, "wardriving-queue.jsonl")).also { waiting = it }

    private fun prefs(context: Context) = context.getSharedPreferences("car", Context.MODE_PRIVATE)

    /** Scan while war driving (uses a little airtime). On unless switched off. */
    fun scanning(context: Context) = prefs(context).getBoolean("scan", true)
    fun setScanning(context: Context, on: Boolean) = prefs(context).edit().putBoolean("scan", on).apply()

    /** Every repeater this phone has heard on a trip, kept so that a trip can say which ones are new. */
    fun ever(context: Context): Set<String> = prefs(context).getStringSet("ever", null)?.toSet() ?: emptySet()
    private fun remember(addr: String) {
        if (addr !in ever(app)) prefs(app).edit().putStringSet("ever", ever(app) + addr).apply()
    }

    /** Where a repeater stands, from what the radio heard or what the shared server knows. */
    private fun repeaterAt(addr: String): CarMap.Geo? =
        Node.nodes.value[addr]?.let { n -> if (n.lat != null && n.lon != null) CarMap.Geo(n.lat!!, n.lon!!) else null }
            ?: KnownNodes.list.value.firstOrNull { it.addr == addr }?.let { CarMap.Geo(it.lat, it.lon) }

    private fun found(s: State, addr: String, snr: Int?, from: CarMap.Geo, now: Long, point: Boolean): State {
        val to = repeaterAt(addr)
        remember(addr)
        return s.copy(found = WarFound.record(s.found, addr, snr, to?.let { History.distanceM(from.lat, from.lon, it.lat, it.lon) }, now, point))
    }

    /** Our own repeaters: what they answer is not coverage. */
    fun own(context: Context): Set<String> = prefs(context).getStringSet("own", null)?.toSet() ?: emptySet()
    fun setOwn(context: Context, addr: String, ours: Boolean) =
        prefs(context).edit().putStringSet("own", if (ours) own(context) + addr else own(context) - addr).apply()
    fun clearOwn(context: Context) = prefs(context).edit().remove("own").apply()

    /** Is there a radio of our own to war drive with, as the app is set up? */
    private fun hasRadio(context: Context) = CarMap.warDriving(Node.prefs.mode, ModemBridge.enabled(context))

    private val tick = object : Runnable {
        override fun run() {
            if (!state.value.active) return
            // Without a radio of our own nothing can be believed: the trip ends.
            if (!hasRadio(app)) { stop(); return }
            val radioIsNode = CarMap.coverageTrusted(Node.prefs.mode)
            Node.send(Cmd.getStats()) // the radio's GPS position
            if (radioIsNode) {
                Node.send(Cmd.getNeighbors())
                // A point needs the radio's settings and, if the radio says it, its board.
                if (Node.radio.value == null) Node.send(Cmd.getRadio())
                if (Node.board.value == null) Node.send(Cmd.otaStatus())
            }
            val now = SystemClock.elapsedRealtime()
            settle(now)
            val here = here()
            here?.let { addTrack(it.at) }
            val last = asked
            // With the phone as node the scans are the only source, so they are on.
            if ((scanning(app) || !radioIsNode) && here != null && WarDrive.scanDue(last?.at?.at, last?.ms ?: 0, here.at, now) &&
                Node.send(Cmd.scan(alias))
            ) asked = Asked(now, here, accuracy(here), System.currentTimeMillis())
            WarSync.due(app)
            main.postDelayed(this, ASK_EVERY_MS)
        }
    }

    /** The phone's fix, if it is recent enough to belong to a signal heard now. */
    private fun phoneFix(): Location? =
        location?.takeIf { SystemClock.elapsedRealtimeNanos() - it.elapsedRealtimeNanos <= Drive.FRESH_POSITION_S * 1_000_000_000 }

    /** Where we are: the radio's GPS, otherwise the phone's fresh fix if it may stand in. */
    private fun here(): PositionSource.Fix? = PositionSource.choose(
        PositionSource.radio(Node.stats.value), phoneFix()?.let { CarMap.Geo(it.latitude, it.longitude) }, Node.prefs.usePhoneGps,
    )

    private fun accuracy(at: PositionSource.Fix): Double? =
        if (at.from == PositionSource.From.PHONE) phoneFix()?.takeIf { it.hasAccuracy() }?.accuracy?.toDouble() else null

    /** A scan that went out and was not answered in time: grey on our own map at once, published only after two. */
    private fun settle(now: Long) {
        val a = asked ?: return
        if (!a.sent || a.answered || now - a.ms < WarDrive.SILENT_AFTER_MS) return
        a.answered = true // settled: never counted twice
        state.update { s -> s.copy(quiet = s.quiet + History.Spot(a.time, (a.at.at.lat * 1e6).toInt(), (a.at.at.lon * 1e6).toInt(), CarMap.SILENT)) }
        add(a.at, a.accM, a.time, node = null, snr = null, rssi = null, snrUp = null, localOnly = true)
        silence.missed(a).forEach { add(it.at, it.accM, it.time, node = null, snr = null, rssi = null, snrUp = null) }
    }

    /** Adds a place to the route once the position has moved 15 m. */
    private fun addTrack(at: CarMap.Geo) = state.update { s ->
        val last = s.track.lastOrNull()
        val step = if (last == null) 0.0 else History.distanceM(last.lat, last.lon, at.lat, at.lon)
        if (last != null && step < 15.0) s else s.copy(track = s.track + at, distanceM = s.distanceM + step)
    }

    /** The node says whether the scan went out (only then can a missing answer mean anything) and with what radio. */
    fun onScanStarted(sent: Boolean, radio: RadioCfg?) {
        asked?.sent = sent
        state.update { s ->
            s.copy(noRadio = !sent, radio = radio?.let { WarDrive.Radio(it.freq / 1000, it.bw, it.sf, it.cr, it.power) } ?: s.radio)
        }
    }

    /** A node answered a scan: a repeater or anchor that is not a person is a measurement, also of how it hears us. */
    fun onScanAnswer(e: Ev.ScanAnswer) {
        if (!state.value.active || !hasRadio(app)) return
        if (e.moving) moving.add(e.addr)
        // Our own repeaters and moving ones say nothing about the place, not even that it is covered.
        if (!WarDrive.counts(e.addr, e.addr in moving, own(app))) return
        // Anything else that answers means the place is not silent.
        asked?.answered = true
        silence.answered()
        val at = here() ?: return
        // Who it is must be known: a person's own radio is never published.
        val node = Node.nodes.value[e.addr]?.takeIf(WarDrive::isFixed) ?: return
        val now = System.currentTimeMillis()
        History.add(History.Spot(now, (at.at.lat * 1e6).toInt(), (at.at.lon * 1e6).toInt(), e.snr))
        // A phone node's radio gives no signal strength in dBm: 0 stands for unknown.
        val kept = add(at, accuracy(at), now, node.addr, e.snr, e.rssi.takeIf { it != 0 }, e.upSnr)
        state.update { s ->
            s.copy(
                spots = s.spots + 1, saved = s.saved + if (kept) 1 else 0, heard = s.heard + node.addr,
                newest = if (node.addr in s.heard) s.newest else node.addr,
                latest = s.latest + (node.addr to (e.snr to now)),
            ).let { found(it, node.addr, e.snr, at.at, now, kept) }
        }
    }

    /**
     * Saves one measurement with all its facts, if they are known (nothing is made up) and the trip does not already
     * have enough of this node (or of silence) here. Says whether it was saved.
     */
    private fun add(at: PositionSource.Fix, accM: Double?, time: Long, node: String?, snr: Int?, rssi: Int?, snrUp: Int?, localOnly: Boolean = false): Boolean {
        // With the phone as node, what the app knows about a radio of its own may be from another time.
        val radioIsNode = CarMap.coverageTrusted(Node.prefs.mode)
        val radio = (if (radioIsNode) Node.radio.value?.let { WarDrive.Radio(it.freq / 1000, it.bw, it.sf, it.cr, it.power) } else null)
            ?: state.value.radio ?: return false
        val equipment = Node.prefs.equipment ?: return false
        val trip = state.value.trip
        val kept = if (localOnly) missed(app) else store(app)
        val before = kept.trip(trip).filter { it.node == node }
        if (!WarDrive.keep(at.at, before.map { CarMap.Geo(it.lat, it.lon) })) return false
        val point = WarDrive.Point(
            id = WarDrive.newId(), trip = trip, t = time, lat = at.at.lat, lon = at.at.lon, from = at.from, accM = accM,
            node = node, snr = snr, rssi = rssi,
            radio = radio,
            equipment = equipment.copy(board = if (radioIsNode) Node.board.value else null), app = "android ${BuildConfig.VERSION_NAME}", snrUp = snrUp,
        )
        kept.add(point)
        // A single unanswered scan stays on this phone.
        if (!localOnly) queue(app).add(point)
        return true
    }

    /** What [start] would answer now, without starting. */
    fun ready(context: Context): Start = when {
        !hasRadio(context) || (Node.prefs.mode == Mode.PHONE && !ModemBridge.connected) -> Start.NO_RADIO
        Node.prefs.equipment == null -> Start.NO_SETUP
        Node.prefs.usePhoneGps && !Node.hasLocation(context) -> Start.NO_LOCATION
        else -> Start.OK
    }

    /** Starts a new trip. Call it only after the person has accepted the warning. */
    @SuppressLint("MissingPermission")
    fun start(context: Context): Start {
        if (state.value.active) return Start.OK
        val ready = ready(context)
        if (ready != Start.OK) return ready
        app = context.applicationContext
        store(app)
        seen.clear()
        asked = null
        silence = WarDrive.Silence()
        alias = WarDrive.newId()
        moving.clear()
        location = null
        state.value = State(active = true, trip = WarDrive.newId(), startedAt = System.currentTimeMillis(), before = ever(app))
        val m = app.getSystemService(LocationManager::class.java)
        manager = m
        val have = m.getProviders(true)
        val wanted = if (Build.VERSION.SDK_INT >= 31 && LocationManager.FUSED_PROVIDER in have) listOf(LocationManager.FUSED_PROVIDER)
        else listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).filter { it in have }
        if (Node.prefs.usePhoneGps) wanted.forEach { runCatching { m.requestLocationUpdates(it, 1000L, 0f, listener, Looper.getMainLooper()) } }
        // Keeps the position coming while another app is on the screen.
        NodeService.start(app)
        main.post(tick)
        return Start.OK
    }

    fun stop() {
        if (!state.value.active) return
        state.update { it.copy(active = false) }
        main.removeCallbacks(tick)
        manager?.removeUpdates(listener)
        manager = null
        if (Node.prefs.running) NodeService.start(app)
        WarSync.due(app, now = true)
    }

    /** Called with every complete neighbour list. */
    fun onNeighbours(list: List<Neighbor>) {
        if (!state.value.active || !CarMap.coverageTrusted(Node.prefs.mode)) return
        val at = here() ?: return
        val ours = own(app)
        val fixed = WarDrive.fixedNodes(list, Node.nodes.value.values).filterValues { WarDrive.counts(it, it in moving, ours) }
        val best = Drive.record(fixed.keys.toList(), seen, Drive.FRESH_S) ?: return
        val now = System.currentTimeMillis()
        History.add(History.Spot(now, (at.at.lat * 1e6).toInt(), (at.at.lon * 1e6).toInt(), best.snr))
        val kept = add(at, accuracy(at), now, fixed.getValue(best), best.snr, best.rssi, null)
        val repeaters = fixed.filterKeys { it.rssi != 0 && it.ageS <= Drive.FRESH_S }.values
        state.update { s ->
            val fresh = repeaters.firstOrNull { it !in s.heard }
            var next = s.copy(spots = s.spots + 1, saved = s.saved + if (kept) 1 else 0, heard = s.heard + repeaters, newest = fresh ?: s.newest)
            for ((n, addr) in fixed) if (n.rssi != 0 && n.ageS <= Drive.FRESH_S) next = found(next, addr, n.snr, at.at, now, kept && addr == fixed.getValue(best))
            next
        }
    }

    /**
     * Saves the current (or latest) trip's points as a table in the phone's Downloads folder. Returns the file
     * name, or null if there is nothing to save or it could not be written.
     */
    fun save(context: Context): String? {
        val store = store(context)
        val trip = state.value.trip.ifEmpty { store.all().lastOrNull()?.trip ?: return null }
        val points = store.trip(trip)
        if (points.isEmpty()) return null
        val name = "maarse-wardriving-" + java.text.SimpleDateFormat("yyyy-MM-dd-HHmm", java.util.Locale.ROOT).format(java.util.Date()) + ".csv"
        return runCatching {
            if (Build.VERSION.SDK_INT >= 29) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, "text/csv")
                    put(MediaStore.Downloads.RELATIVE_PATH, "Download/Maarse")
                }
                val file = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
                context.contentResolver.openOutputStream(file)!!.use { it.write(Drive.report(points).toByteArray()) }
            } else java.io.File(context.getExternalFilesDir(null), name).writeText(Drive.report(points))
            name
        }.getOrNull()
    }
}
