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
 * nothing answers is saved as silent. A person starts every trip.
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
    )

    /** Whether a trip could start, and if not, what is missing. */
    enum class Start { OK, NO_RADIO_NODE, NO_SETUP, NO_LOCATION }

    val state = MutableStateFlow(State())

    private const val ASK_EVERY_MS = 5_000L

    private lateinit var app: Context
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val seen = HashMap<String, Int>()
    private var location: Location? = null
    /** The last scan of the trip: when and where it was asked, and what came of it. */
    private class Asked(val ms: Long, val at: PositionSource.Fix, val accM: Double?, val time: Long) {
        var sent = false
        var answered = false
    }
    private var asked: Asked? = null
    private var manager: LocationManager? = null
    private val listener = LocationListener { location = it }
    private var saved: TripStore? = null
    private var waiting: TripStore? = null

    /** The saved points of all trips. */
    @Synchronized fun store(context: Context): TripStore =
        saved ?: TripStore(File(context.applicationContext.filesDir, "wardriving-points.jsonl")).also { saved = it }

    /** The saved points that have not yet reached the server. */
    @Synchronized fun queue(context: Context): TripStore =
        waiting ?: TripStore(File(context.applicationContext.filesDir, "wardriving-queue.jsonl")).also { waiting = it }

    private fun prefs(context: Context) = context.getSharedPreferences("car", Context.MODE_PRIVATE)

    /** Scan while war driving (uses a little airtime). On unless switched off. */
    fun scanning(context: Context) = prefs(context).getBoolean("scan", true)
    fun setScanning(context: Context, on: Boolean) = prefs(context).edit().putBoolean("scan", on).apply()

    private val tick = object : Runnable {
        override fun run() {
            if (!state.value.active) return
            // Another kind of node cannot tell radio from internet: the trip ends.
            if (!CarMap.coverageTrusted(Node.prefs.mode)) { stop(); return }
            Node.send(Cmd.getNeighbors())
            Node.send(Cmd.getStats()) // the radio's GPS position
            // A point needs the radio's settings and, if the radio says it, its board.
            if (Node.radio.value == null) Node.send(Cmd.getRadio())
            if (Node.board.value == null) Node.send(Cmd.otaStatus())
            val now = SystemClock.elapsedRealtime()
            settle(now)
            val here = here()
            val last = asked
            if (scanning(app) && here != null && WarDrive.scanDue(last?.at?.at, last?.ms ?: 0, here.at, now) &&
                Node.send(Cmd.scan())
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

    /** A scan that went out and was not answered in time is a silent place. */
    private fun settle(now: Long) {
        val a = asked ?: return
        if (!a.sent || a.answered || now - a.ms < WarDrive.SILENT_AFTER_MS) return
        a.answered = true // settled: never saved twice
        add(a.at, a.accM, a.time, node = null, snr = null, rssi = null, snrUp = null)
    }

    /** The radio says whether the scan went out; only then can a missing answer mean anything. */
    fun onScanStarted(sent: Boolean) {
        asked?.sent = sent
    }

    /** A node answered a scan: a repeater or anchor that is not a person is a measurement, also of how it hears us. */
    fun onScanAnswer(e: Ev.ScanAnswer) {
        if (!state.value.active || !CarMap.coverageTrusted(Node.prefs.mode)) return
        // Anything that answers means the place is not silent.
        asked?.answered = true
        val at = here() ?: return
        // Who it is must be known: a person's own radio is never published.
        val node = Node.nodes.value[e.addr]?.takeIf(WarDrive::isFixed) ?: return
        if (e.rssi == 0) return
        val now = System.currentTimeMillis()
        History.add(History.Spot(now, (at.at.lat * 1e6).toInt(), (at.at.lon * 1e6).toInt(), e.snr))
        val kept = add(at, accuracy(at), now, node.addr, e.snr, e.rssi, e.upSnr)
        state.update { s ->
            s.copy(
                spots = s.spots + 1, saved = s.saved + if (kept) 1 else 0, heard = s.heard + node.addr,
                newest = if (node.addr in s.heard) s.newest else node.addr,
            )
        }
    }

    /**
     * Saves one measurement with all its facts, if they are known (nothing is made up) and the trip does not already
     * have enough of this node (or of silence) here. Says whether it was saved.
     */
    private fun add(at: PositionSource.Fix, accM: Double?, time: Long, node: String?, snr: Int?, rssi: Int?, snrUp: Int?): Boolean {
        val radio = Node.radio.value ?: return false
        val equipment = Node.prefs.equipment ?: return false
        val trip = state.value.trip
        val before = store(app).trip(trip).filter { it.node == node }
        if (!WarDrive.keep(at.at, before.map { CarMap.Geo(it.lat, it.lon) })) return false
        val point = WarDrive.Point(
            id = WarDrive.newId(), trip = trip, t = time, lat = at.at.lat, lon = at.at.lon, from = at.from, accM = accM,
            node = node, snr = snr, rssi = rssi,
            radio = WarDrive.Radio(radio.freq / 1000, radio.bw, radio.sf, radio.cr, radio.power),
            equipment = equipment.copy(board = Node.board.value), app = "android ${BuildConfig.VERSION_NAME}", snrUp = snrUp,
        )
        store(app).add(point)
        queue(app).add(point)
        return true
    }

    /** What [start] would answer now, without starting. */
    fun ready(context: Context): Start = when {
        !CarMap.coverageTrusted(Node.prefs.mode) -> Start.NO_RADIO_NODE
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
        location = null
        state.value = State(active = true, trip = WarDrive.newId(), startedAt = System.currentTimeMillis())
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
        val fixed = WarDrive.fixedNodes(list, Node.nodes.value.values)
        val best = Drive.record(fixed.keys.toList(), seen, Drive.FRESH_S) ?: return
        val now = System.currentTimeMillis()
        History.add(History.Spot(now, (at.at.lat * 1e6).toInt(), (at.at.lon * 1e6).toInt(), best.snr))
        val kept = add(at, accuracy(at), now, fixed.getValue(best), best.snr, best.rssi, null)
        val repeaters = fixed.filterKeys { it.rssi != 0 && it.ageS <= Drive.FRESH_S }.values
        state.update { s ->
            val fresh = repeaters.firstOrNull { it !in s.heard }
            s.copy(spots = s.spots + 1, saved = s.saved + if (kept) 1 else 0, heard = s.heard + repeaters, newest = fresh ?: s.newest)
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
