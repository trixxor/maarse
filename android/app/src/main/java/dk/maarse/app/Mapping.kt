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
 * War driving: where the radio hears a repeater or anchor, saved every few seconds. Listening costs nothing on the
 * air; with ping on, the nearest repeater is asked to answer after the car has moved on. A person starts every trip.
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
    private const val PING_EVERY_MS = 30_000L

    private lateinit var app: Context
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val seen = HashMap<String, Int>()
    private var location: Location? = null
    private var pinged = 0L
    private var pingedAt: CarMap.Geo? = null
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

    /** Ask the nearest repeater to answer while war driving (uses airtime). Off unless chosen. */
    fun ping(context: Context) = prefs(context).getBoolean("ping", false)
    fun setPing(context: Context, on: Boolean) = prefs(context).edit().putBoolean("ping", on).apply()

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
            val here = here()?.at
            if (ping(app) && here != null && now - pinged >= PING_EVERY_MS && WarDrive.pingDue(pingedAt, here)) {
                nearestRepeater(here)?.let { pinged = now; pingedAt = here; Node.trace(it) }
            }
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

    private fun nearestRepeater(here: CarMap.Geo): String? =
        Node.nodes.value.values.filter { it.lat != null && it.lon != null && WarDrive.isFixed(it) }
            .minByOrNull { Drive.km(here, CarMap.Geo(it.lat!!, it.lon!!)) }?.addr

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
        pinged = 0
        pingedAt = null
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
        // Saved with all its facts only when they are known: nothing is made up.
        val radio = Node.radio.value
        val equipment = Node.prefs.equipment
        val trip = state.value.trip
        val kept = radio != null && equipment != null &&
            WarDrive.keep(at.at, store(app).trip(trip).map { CarMap.Geo(it.lat, it.lon) })
        if (kept && radio != null && equipment != null) {
            val point = WarDrive.Point(
                id = WarDrive.newId(), trip = trip, t = now, lat = at.at.lat, lon = at.at.lon, from = at.from,
                accM = if (at.from == PositionSource.From.PHONE) phoneFix()?.takeIf { it.hasAccuracy() }?.accuracy?.toDouble() else null,
                node = fixed.getValue(best), snr = best.snr, rssi = best.rssi,
                radio = WarDrive.Radio(radio.freq / 1000, radio.bw, radio.sf, radio.cr, radio.power),
                equipment = equipment.copy(board = Node.board.value), app = "android ${BuildConfig.VERSION_NAME}",
            )
            store(app).add(point)
            queue(app).add(point)
        }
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
