package dk.maarse.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

/**
 * One change on several repeaters, one repeater at a time (at most [MAX]). Each repeater gets its own status.
 * A repeater that does not answer is not queued: it is marked as not answering and the person decides what to do.
 * Only one repeater is on the air at a time, so a long list never floods the radio.
 */
object RemoteBatch {
    const val MAX = 10
    /** How long one repeater has to answer (a LoRa hop or two plus its reply). */
    const val WAIT_MS = 30_000L

    enum class Status { WAITING, SENDING, DONE, NO_ANSWER, REFUSED }
    data class Row(val addr: String, val name: String, val status: Status = Status.WAITING, val note: String = "")

    val rows = MutableStateFlow<List<Row>>(emptyList())
    val running = MutableStateFlow(false)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var job: Job? = null

    private fun set(i: Int, row: Row) { rows.value = rows.value.toMutableList().also { it[i] = row } }

    /** Sets the regions on every target, one after the other. */
    fun setRegions(targets: List<Pair<String, String>>, strict: Boolean, names: String) {
        if (running.value || targets.isEmpty()) return
        val picked = targets.take(MAX)
        rows.value = picked.map { (addr, name) -> Row(addr, name) }
        running.value = true
        job = scope.launch {
            val wanted = names.trim()
            for ((i, t) in picked.withIndex()) {
                set(i, rows.value[i].copy(status = Status.SENDING))
                RemoteAdmin.open(t.first)
                RemoteAdmin.regions.value = null
                RemoteAdmin.message.value = ""
                RemoteAdmin.setRegions(strict, wanted)
                var waited = 0L
                while (waited < WAIT_MS && RemoteAdmin.regions.value == null && RemoteAdmin.message.value.isEmpty()) { delay(500); waited += 500 }
                val got = RemoteAdmin.regions.value
                set(i, when {
                    got != null && got.strict == strict && got.names.trim() == wanted -> rows.value[i].copy(status = Status.DONE, note = "Changed")
                    got != null -> rows.value[i].copy(status = Status.REFUSED, note = "It answered with different regions")
                    RemoteAdmin.message.value.isNotEmpty() -> rows.value[i].copy(status = Status.REFUSED, note = RemoteAdmin.message.value)
                    else -> rows.value[i].copy(status = Status.NO_ANSWER, note = "No answer. Nothing is queued: try again when it can be reached.")
                })
            }
            running.value = false
        }
    }

    fun clear() { job?.cancel(); running.value = false; rows.value = emptyList() }
}
