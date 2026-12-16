package dk.maarse.app

import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

/**
 * "Scan nearby": the radio asks, and repeaters and anchors in direct reach answer within a few seconds, saying how
 * well they heard us. A radio with older firmware does not reply at all.
 */
object ScanNearby {
    /** One node that answered. [upSnr] is how well it heard us (dB), if it answered us; [moving] if it says it moves. */
    data class Hit(val addr: String, val role: Int, val snr: Int, val rssi: Int, val upSnr: Int?, val moving: Boolean = false)

    data class State(
        val scanning: Boolean = false,
        val hits: List<Hit> = emptyList(),
        /** A word about a scan that did not go as usual (English; shown translated). */
        val note: String? = null,
    )

    val state = MutableStateFlow(State())

    /** A node answers at most every 5 s and waits up to 3 s, so everything has arrived by now. */
    const val WAIT_MS = 9_000L
    private const val NO_REPLY_MS = 3_000L

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private var replied = false

    private val done = Runnable { state.update { it.copy(scanning = false) } }
    private val silent = Runnable {
        if (!replied) {
            main.removeCallbacks(done)
            state.update { it.copy(scanning = false, note = "The radio did not reply. Its firmware may be too old to scan.") }
        }
    }

    /** One line per node, those that heard us first and best, then the others by how well we hear them. */
    fun merge(list: List<Hit>, hit: Hit): List<Hit> {
        val before = list.firstOrNull { it.addr == hit.addr }
        val now = hit.copy(upSnr = hit.upSnr ?: before?.upSnr)
        return (list.filter { it.addr != hit.addr } + now)
            .sortedWith(compareByDescending<Hit> { it.upSnr != null }.thenByDescending { it.upSnr ?: 0 }.thenByDescending { it.snr })
    }

    fun start() {
        replied = false
        main.removeCallbacks(done)
        main.removeCallbacks(silent)
        if (!Node.send(Cmd.scan())) {
            state.value = State(note = "Connect to a radio first.")
            return
        }
        state.value = State(scanning = true)
        main.postDelayed(silent, NO_REPLY_MS)
        main.postDelayed(done, WAIT_MS)
    }

    fun onStarted(sent: Boolean) {
        replied = true
        if (!sent) state.update { it.copy(note = "Not sent: the radio scanned a moment ago, or has no LoRa to ask over.") }
    }

    /** Answers are listed whoever asked: they are all nodes in reach. */
    fun onAnswer(e: Ev.ScanAnswer) = state.update { it.copy(hits = merge(it.hits, Hit(e.addr, e.role, e.snr, e.rssi, e.upSnr, e.moving))) }
}
