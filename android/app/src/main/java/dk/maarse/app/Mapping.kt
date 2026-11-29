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
import dk.maarse.app.ui.NodeKind
import dk.maarse.app.ui.kindOf
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

/**
 * Coverage mapping while driving: where the radio hears someone, saved every few seconds. Listening costs
 * nothing on the air; with ping on, the nearest repeater is asked to answer every half minute.
 */
object Mapping {
    data class State(
        val active: Boolean = false,
        /** Spots saved since mapping was started. */
        val spots: Int = 0,
        /** Repeaters heard over the radio since mapping was started. */
        val heard: Set<String> = emptySet(),
        val startedAt: Long = 0,
        /** The latest repeater heard for the first time this trip, for a short message. */
        val newest: String? = null,
    )

    val state = MutableStateFlow(State())

    private const val ASK_EVERY_MS = 5_000L
    private const val PING_EVERY_MS = 30_000L
    private const val WINDOW_S = 15L

    private lateinit var app: Context
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val seen = HashMap<String, Int>()
    /** The spots of the current (or latest) trip. */
    private val trip = ArrayList<History.Spot>()
    private var location: Location? = null
    private var pinged = 0L
    private var manager: LocationManager? = null
    private val listener = LocationListener { location = it }

    private fun prefs(context: Context) = context.getSharedPreferences("car", Context.MODE_PRIVATE)

    /** Ask the nearest repeater to answer while mapping (uses airtime). Off unless chosen. */
    fun ping(context: Context) = prefs(context).getBoolean("ping", false)
    fun setPing(context: Context, on: Boolean) = prefs(context).edit().putBoolean("ping", on).apply()

    private val tick = object : Runnable {
        override fun run() {
            if (!state.value.active) return
            Node.send(Cmd.getNeighbors())
            Node.send(Cmd.getStats()) // the radio's GPS position
            val now = SystemClock.elapsedRealtime()
            if (ping(app) && CarMap.coverageTrusted(Node.prefs.mode) && now - pinged >= PING_EVERY_MS) {
                nearestRepeater()?.let { pinged = now; Node.trace(it) }
            }
            main.postDelayed(this, ASK_EVERY_MS)
        }
    }

    /** Where we are: the radio's GPS, otherwise the phone's fresh fix if it may stand in. */
    private fun here(): CarMap.Geo? {
        // An old phone position would put the signal in the wrong place.
        val phone = location?.takeIf { SystemClock.elapsedRealtimeNanos() - it.elapsedRealtimeNanos <= 10_000_000_000L }
            ?.let { CarMap.Geo(it.latitude, it.longitude) }
        return PositionSource.choose(PositionSource.radio(Node.stats.value), phone, Node.prefs.usePhoneGps)?.at
    }

    private fun nearestRepeater(): String? {
        val here = here() ?: return null
        return Node.nodes.value.values.filter { it.lat != null && it.lon != null && kindOf(it) == NodeKind.REPEATER }
            .minByOrNull { Drive.km(here, CarMap.Geo(it.lat!!, it.lon!!)) }?.addr
    }

    /** False if the phone may not give the app its position, or if this node cannot map (see [CarMap.coverageTrusted]). */
    @SuppressLint("MissingPermission")
    fun start(context: Context): Boolean {
        if (state.value.active) return true
        val phone = Node.prefs.usePhoneGps
        if (!CarMap.coverageTrusted(Node.prefs.mode) || (phone && !Node.hasLocation(context))) return false
        app = context.applicationContext
        seen.clear()
        trip.clear()
        pinged = 0
        location = null
        state.value = State(active = true, startedAt = System.currentTimeMillis())
        val m = app.getSystemService(LocationManager::class.java)
        manager = m
        val have = m.getProviders(true)
        val wanted = if (Build.VERSION.SDK_INT >= 31 && LocationManager.FUSED_PROVIDER in have) listOf(LocationManager.FUSED_PROVIDER)
        else listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).filter { it in have }
        if (phone) wanted.forEach { runCatching { m.requestLocationUpdates(it, 1000L, 0f, listener, Looper.getMainLooper()) } }
        // Keeps the position coming while another app is on the screen.
        NodeService.start(app)
        main.post(tick)
        return true
    }

    fun stop() {
        if (!state.value.active) return
        state.update { it.copy(active = false) }
        main.removeCallbacks(tick)
        manager?.removeUpdates(listener)
        manager = null
        if (Node.prefs.running) NodeService.start(app)
    }

    /** Called with every complete neighbour list. */
    fun onNeighbours(list: List<Neighbor>) {
        if (!state.value.active || !CarMap.coverageTrusted(Node.prefs.mode)) return
        val at = here() ?: return
        val best = Drive.record(list, seen, WINDOW_S) ?: return
        val spot = History.Spot(System.currentTimeMillis(), (at.lat * 1e6).toInt(), (at.lon * 1e6).toInt(), best.snr)
        History.add(spot)
        trip.add(spot)
        val repeaters = list.filter { it.rssi != 0 && it.ageS <= WINDOW_S }.mapNotNull { n ->
            Node.nodes.value.values.firstOrNull { it.addr.startsWith(n.prefix) && kindOf(it) == NodeKind.REPEATER }?.addr
        }
        state.update { s ->
            val fresh = repeaters.firstOrNull { it !in s.heard }
            s.copy(spots = s.spots + 1, heard = s.heard + repeaters, newest = fresh ?: s.newest)
        }
    }

    /**
     * Saves the current (or latest) trip's spots as a table in the phone's Downloads folder. Returns the file
     * name, or null if there is nothing to save or it could not be written.
     */
    fun save(context: Context): String? {
        val spots = trip.toList()
        if (spots.isEmpty()) return null
        val name = "maarse-coverage-" + java.text.SimpleDateFormat("yyyy-MM-dd-HHmm", java.util.Locale.ROOT).format(java.util.Date()) + ".csv"
        return runCatching {
            if (Build.VERSION.SDK_INT >= 29) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, "text/csv")
                    put(MediaStore.Downloads.RELATIVE_PATH, "Download/Maarse")
                }
                val file = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
                context.contentResolver.openOutputStream(file)!!.use { it.write(Drive.report(spots).toByteArray()) }
            } else java.io.File(context.getExternalFilesDir(null), name).writeText(Drive.report(spots))
            name
        }.getOrNull()
    }
}
