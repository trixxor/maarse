package dk.maarse.app

import android.annotation.SuppressLint
import android.content.ContentValues
import android.content.Context
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.media.AudioManager
import android.media.ToneGenerator
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File

/**
 * Runs antenna aiming, range walk and fox hunt with the rules of [SignalRules]. Only one runs at a time, a page
 * starts it and leaving the page stops it: nothing is sent while no tool page is open.
 */
object SignalTools {
    /** The meter as a screen shows it. */
    data class MeterView(
        val kind: SignalRules.Kind, val target: String, val method: SignalRules.Method, val phase: SignalRules.Phase,
        val running: Boolean, val reading: SignalRules.Reading?, val best: Int?, val trend: SignalRules.Trend, val misses: Int,
        val asks: Int, val answers: Int, val sf: Int, val mute: Boolean, val refused: Boolean, val error: String,
        val nextInS: Int, val startedAt: Long,
    )

    data class WalkView(
        val target: String, val startedAt: Long, val running: Boolean, val timeUp: Boolean, val mute: Boolean,
        val dots: List<SignalRules.WalkDot>, val hasPosition: Boolean, val saved: Boolean,
    )

    /** The bearing sweep of Sight as its screen shows it. [from] is where it was started. */
    data class SweepView(
        val target: String, val running: Boolean, val cells: List<SightRules.Cell?>, val pending: Int?,
        val estimate: SightRules.Estimate, val mute: Boolean, val error: String, val from: CarMap.Geo,
    )

    val sweep = MutableStateFlow<SweepView?>(null)
    /** The way the phone faces (degrees from true north), told by the compass of Sight while it is open. */
    var heading: Double? = null
    private var sw: SightRules.Sweep? = null
    private var sweepOn = false
    private var sweepFrom: CarMap.Geo? = null
    val meter = MutableStateFlow<MeterView?>(null)
    val walk = MutableStateFlow<WalkView?>(null)
    val saved = MutableStateFlow<List<SignalRules.Saved>>(emptyList())
    /** Why the last tool stopped by itself (English; shown translated). */
    val note = MutableStateFlow("")

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private var app: Context? = null
    private var m: SignalRules.Meter? = null
    private var meterOn = false
    private var w: SignalRules.Walk? = null
    private var walkSaved = false
    private var req = -1
    private var sound = false
    private var tone: ToneGenerator? = null
    private var location: Location? = null
    private var manager: LocationManager? = null
    private val listener = LocationListener { location = it }
    private var polled = 0L

    private fun now() = System.currentTimeMillis()

    /** Why a tool cannot be used now, or "". Aiming also works for a radio elsewhere (somebody holds the phone on the roof). */
    fun blocked(context: Context, walking: Boolean): String = when {
        Node.prefs.mode == Mode.SERVER -> "These tools are not available while this phone runs as a server."
        Node.conn.value.state != Conn.State.ONLINE -> "Connect to your radio first."
        Mapping.state.value.active -> "Stop war driving first: it uses the radio the same way."
        walking && !radioIsHere(context) -> "This needs a radio that goes with you: connect it to this phone over Bluetooth or USB."
        else -> ""
    }

    /** Is the radio that is asked the one in our hand or pocket? */
    fun radioIsHere(context: Context) = CarMap.warDriving(Node.prefs.mode, ModemBridge.enabled(context)) &&
        (Node.prefs.mode != Mode.PHONE || ModemBridge.connected)

    /** Is this radio a repeater or anchor, which answers scans? */
    fun isFixed(addr: String) = Node.nodes.value[addr]?.role in 1..3

    private val tick = object : Runnable {
        override fun run() {
            val context = app ?: return
            val t = now()
            val walking = w?.running == true
            if (!walking && !meterOn && !sweepOn) return
            val problem = blocked(context, walking || sweepOn || m?.kind == SignalRules.Kind.FOX)
            if (problem.isNotEmpty()) { stop(); note.value = problem; return }
            if (walking) {
                // The status is asked of the radio itself and uses no airtime.
                if (t - polled >= 3000) { polled = t; Node.send(Cmd.getStats()) }
                send(w!!.tick(t, position()?.at))
                if (w?.running == false) end()
            } else if (sweepOn) {
                if (Node.appVisible) {
                    send(sw!!.tick(t, heading))
                    if (sw?.over == true) end()
                }
            } else if (Node.appVisible) { // nothing is sent while nobody looks
                send(m!!.tick(t))
                if (m?.live == false) end()
            }
            publish()
            if (w?.running == true || meterOn || sweepOn) main.postDelayed(this, 1000)
        }
    }

    private val beeper = object : Runnable {
        override fun run() {
            val meter = m
            if (!meterOn || !sound || meter == null) return
            val r = meter.reading
            val on = r != null && meter.misses == 0 && meter.phase == SignalRules.Phase.RUN && Node.appVisible
            if (on) {
                if (tone == null) tone = runCatching { ToneGenerator(AudioManager.STREAM_MUSIC, 80) }.getOrNull()
                tone?.startTone(ToneGenerator.TONE_PROP_BEEP, 60)
            }
            main.postDelayed(this, if (on) SignalRules.beepMs(r!!.pct) else 500)
        }
    }

    private fun send(action: SignalRules.Send?) {
        when (action) {
            is SignalRules.Send.Scan -> Node.send(Cmd.scan(action.alias))
            is SignalRules.Send.Trace -> {
                req = Node.req()
                Node.send(Cmd.traceRoute(req, if (sweepOn) sw!!.target else m!!.target, action.via))
            }
            null -> {}
        }
    }

    private fun publish() {
        sweep.value = sw?.let { SweepView(it.target, sweepOn, it.cells, it.pending, it.estimate(), it.mute, it.error, sweepFrom!!) }
        meter.value = m?.let {
            MeterView(
                it.kind, it.target, it.method, it.phase, meterOn, it.reading, it.best, it.trend, it.misses, it.asks, it.answers,
                it.sf, it.mute, it.refused, it.error, ((it.nextAt - now() + 999) / 1000).coerceAtLeast(0).toInt(), it.startedAt,
            )
        }
        walk.value = w?.let { WalkView(it.target, it.startedAt, it.running, it.timeUp, it.mute, it.dots, !it.running || position() != null, walkSaved) }
    }

    /** Stops what is sent and listened to; what was measured stays on the screen. */
    private fun end() {
        meterOn = false
        sweepOn = false
        w?.stop()
        main.removeCallbacks(tick)
        main.removeCallbacks(beeper)
        tone?.release(); tone = null
        manager?.removeUpdates(listener); manager = null
    }

    fun stop() {
        end()
        publish()
    }

    /** Stops and leaves the meter, so that its page is back at its start. */
    fun resetMeter() {
        if (meterOn) end()
        m = null
        note.value = ""
        publish()
    }

    /** Forgets the walk on the screen (saved walks stay). */
    fun resetWalk() {
        if (w?.running == true) end()
        w = null
        note.value = ""
        publish()
    }

    /** Starts collecting the signal per sector while the person turns (Sight, "Take a bearing"). */
    fun startSweep(context: Context, target: String, from: CarMap.Geo) {
        val problem = blocked(context, true)
        if (problem.isNotEmpty()) { note.value = problem; return }
        end()
        app = context.applicationContext
        note.value = ""
        sweepFrom = from
        sw = SightRules.Sweep(target, if (isFixed(target)) SignalRules.Method.SCAN else SignalRules.Method.TRACE, now())
        sweepOn = true
        main.post(tick)
    }

    /** Stops the sweep and forgets what it collected. */
    fun resetSweep() {
        if (sweepOn) end()
        sw = null
        note.value = ""
        publish()
    }

    /** [hit] is what the repeater list just measured, [foundAt] when it asked. */
    fun startMeter(context: Context, kind: SignalRules.Kind, target: String, withSound: Boolean, hit: ScanNearby.Hit? = null, foundAt: Long = 0) {
        val problem = blocked(context, kind == SignalRules.Kind.FOX)
        if (problem.isNotEmpty()) { note.value = problem; return }
        end()
        app = context.applicationContext
        note.value = ""
        val t = now()
        val method = if (kind == SignalRules.Kind.AIM || isFixed(target)) SignalRules.Method.SCAN else SignalRules.Method.TRACE
        m = SignalRules.Meter(kind, target, method, t).also {
            if (hit != null && t - foundAt < SignalRules.EVERY_MS) it.seed(hit.snr, hit.upSnr, hit.rssi, foundAt)
        }
        meterOn = true
        sound = withSound
        main.post(tick)
        if (sound) main.post(beeper)
    }

    fun setSound(on: Boolean) {
        sound = on
        main.removeCallbacks(beeper)
        if (on && meterOn) main.post(beeper)
    }

    /** Where we are: the radio's GPS, otherwise a fresh and good fix of the phone if it may stand in. */
    private fun position(): PositionSource.Fix? {
        val phone = location?.takeIf {
            SystemClock.elapsedRealtimeNanos() - it.elapsedRealtimeNanos <= 15_000_000_000L && (!it.hasAccuracy() || it.accuracy <= 50f)
        }
        return PositionSource.choose(PositionSource.radio(Node.stats.value), phone?.let { CarMap.Geo(it.latitude, it.longitude) }, Node.prefs.usePhoneGps)
    }

    @SuppressLint("MissingPermission")
    fun startWalk(context: Context, target: String) {
        val problem = blocked(context, true)
        if (problem.isNotEmpty()) { note.value = problem; return }
        end()
        app = context.applicationContext
        note.value = ""
        location = null
        walkSaved = false
        polled = 0
        w = SignalRules.Walk(target, WarDrive.newId(), now())
        if (Node.prefs.usePhoneGps && Node.hasLocation(context)) {
            val lm = context.getSystemService(LocationManager::class.java)
            manager = lm
            val have = lm.getProviders(true)
            val wanted = if (Build.VERSION.SDK_INT >= 31 && LocationManager.FUSED_PROVIDER in have) listOf(LocationManager.FUSED_PROVIDER)
            else listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).filter { it in have }
            wanted.forEach { runCatching { lm.requestLocationUpdates(it, 2000L, 0f, listener, Looper.getMainLooper()) } }
        }
        // Keeps the position coming when the screen goes dark in a pocket.
        NodeService.start(context.applicationContext)
        main.post(tick)
    }

    // ---------- what comes back from the radio ----------

    fun onScanStarted(sent: Boolean, radio: RadioCfg?) {
        if (w?.running == true) w?.onScanStarted(sent, now(), radio?.sf)
        else if (sweepOn) sw?.onScanStarted(sent, now(), radio?.sf)
        else if (meterOn) m?.onScanStarted(sent, now(), radio?.sf)
        else return
        publish()
    }

    fun onScanAnswer(e: Ev.ScanAnswer) {
        if (w?.running == true) w?.onAnswer(e.addr, e.snr, e.upSnr, e.rssi, now())
        else if (sweepOn) sw?.onAnswer(e.addr, e.snr, e.upSnr, e.rssi, now(), heading)
        else if (meterOn) m?.onAnswer(e.addr, e.snr, e.upSnr, e.rssi, now())
        else return
        publish()
    }

    private fun isOurs(id: Int) = id == req &&
        ((meterOn && m?.method == SignalRules.Method.TRACE) || (sweepOn && !isFixed(sw!!.target)))

    /** True if the trace answer was ours. */
    fun onTrace(ev: Ev.Trace): Boolean {
        if (!isOurs(ev.req)) return false
        if (sweepOn) sw?.onTrace(ev.path, ev.out, ev.back, now(), heading) else m?.onTrace(ev.path, ev.out, ev.back, now())
        publish()
        return true
    }

    /** True if the error was ours. */
    fun onError(id: Int, text: String): Boolean {
        if (!isOurs(id)) return false
        if (sweepOn) sw?.onError(text) else m?.onError(text)
        publish()
        return true
    }

    // ---------- saved walks ----------

    private fun file(context: Context) = File(context.applicationContext.filesDir, "range-walks.json")

    fun load(context: Context) {
        saved.value = runCatching { SignalRules.parseSaved(file(context).readText()) }.getOrDefault(emptyList())
    }

    private fun keep(context: Context, list: List<SignalRules.Saved>) {
        saved.value = list
        runCatching { file(context).writeText(SignalRules.savedJson(list)) }
    }

    fun saveWalk(context: Context) {
        val walk = w ?: return
        val record = SignalRules.Saved(walk.startedAt, walk.target, Node.label(walk.target), walk.dots)
        keep(context, (listOf(record) + saved.value.filter { it.at != record.at }).take(20))
        walkSaved = true
        publish()
    }

    fun delete(context: Context, at: Long) = keep(context, saved.value.filter { it.at != at })

    /** Shows a saved walk on the map again. */
    fun show(record: SignalRules.Saved) {
        end()
        w = SignalRules.Walk(record.target, "", record.at, record.dots).also { it.stop() }
        walkSaved = true
        publish()
    }

    /** Writes a walk as a table in the phone's Downloads folder; the file name, or null if it could not be written. */
    fun export(context: Context, at: Long, target: String, dots: List<SignalRules.WalkDot>): String? {
        val name = "maarse-range-walk-" + java.text.SimpleDateFormat("yyyy-MM-dd-HHmm", java.util.Locale.ROOT).format(java.util.Date(at)) + ".csv"
        val text = SignalRules.csv(target, dots)
        return runCatching {
            if (Build.VERSION.SDK_INT >= 29) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, "text/csv")
                    put(MediaStore.Downloads.RELATIVE_PATH, "Download/Maarse")
                }
                val uri = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
                context.contentResolver.openOutputStream(uri)!!.use { it.write(text.toByteArray()) }
            } else File(context.getExternalFilesDir(null), name).writeText(text)
            name
        }.getOrNull()
    }
}
