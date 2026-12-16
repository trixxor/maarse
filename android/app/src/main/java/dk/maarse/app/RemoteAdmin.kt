package dk.maarse.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Managing another Må:rse node (a repeater in the field) as one of its administrators, over LoRa or the internet.
 * No login: every command is signed by us. Over the air every byte costs airtime, so the default is a short status
 * (a few numbers in one reply); the full status and the neighbour list are asked for only when you press their buttons.
 *
 * A radio change is a trial: the node uses the new settings but saves them only when we confirm. If the confirmation
 * does not reach it in time it goes back to its old settings. Our own radio must be able to hear it on the new
 * settings for the confirmation to arrive (change ours too, or reach the node over the internet).
 */
object RemoteAdmin {
    /** Uptime, role, traffic, errors, queue, signal, noise, battery, temperature, crashes and the radio trial left. */
    val SHORT = listOf(1, 7, 10, 11, 12, 13, 14, 32, 33, 40, 41, 44, 34, 35, 80, 49, 85, 82, 86, 90, 118)
    const val TRIAL_MINUTES = 5

    /** The trial: the settings tried, when it ends, and how far it is: applied, confirming, saved or expired. */
    data class Trial(val target: String, val cfg: RadioCfg, val until: Long, val phase: String)

    val target = MutableStateFlow("")
    val full = MutableStateFlow(false)
    val stats = MutableStateFlow<Map<Int, Int>>(emptyMap())
    val neighbors = MutableStateFlow<List<Neighbor>?>(null)
    val radio = MutableStateFlow<RadioCfg?>(null)
    val trial = MutableStateFlow<Trial?>(null)
    /** Whether the node has its own Bluetooth code; known once it has answered a change. */
    val blePin = MutableStateFlow<Boolean?>(null)
    val message = MutableStateFlow("")
    /** What the node says about itself, once asked with [readSettings]: name, regions, position sharing, site and Bluetooth name. */
    val name = MutableStateFlow<String?>(null)
    val regions = MutableStateFlow<Ev.Regions?>(null)
    val sharing = MutableStateFlow<Ev.Sharing?>(null)
    val site = MutableStateFlow<Ev.Site?>(null)
    val bleName = MutableStateFlow<String?>(null)
    val settingsAsked = MutableStateFlow<Long?>(null)
    /** When we asked for the status, the neighbours or the radio settings (millis); null: not asked, or answered. Nothing is asked automatically. */
    val statsAsked = MutableStateFlow<Long?>(null)
    val neighborsAsked = MutableStateFlow<Long?>(null)
    val radioAsked = MutableStateFlow<Long?>(null)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var expiry: Job? = null
    private var retry: Job? = null

    /** A node out of reach never answers: after three minutes the question is no longer waiting, so it can be asked again. */
    private fun giveUp(asked: MutableStateFlow<Long?>, at: Long) { scope.launch { delay(180_000); if (asked.value == at) asked.value = null } }

    private fun send(inner: ByteArray) = Node.send(Cmd.remote(Node.req(), target.value, inner))

    /** Starts managing `addr`: forget what we knew of another node. Sends nothing: every request is the person's own press. */
    fun open(addr: String) {
        if (target.value != addr) {
            target.value = addr; stats.value = emptyMap(); neighbors.value = null; radio.value = null; message.value = ""; blePin.value = null
            statsAsked.value = null; neighborsAsked.value = null; radioAsked.value = null
            name.value = null; regions.value = null; sharing.value = null; site.value = null; bleName.value = null; settingsAsked.value = null
            if (trial.value?.target != addr) trial.value = null
        }
    }

    fun fetch() {
        stats.value = emptyMap(); message.value = ""
        val at = System.currentTimeMillis(); statsAsked.value = at; giveUp(statsAsked, at)
        send(if (full.value) Cmd.getStats() else Cmd.getStatsKeys(SHORT))
    }

    fun askRadio() { radio.value = null; val at = System.currentTimeMillis(); radioAsked.value = at; giveUp(radioAsked, at); send(Cmd.getRadio()) }

    /** Asks for the node's name, regions, position sharing, site and Bluetooth name: five small requests, only on the person's press. */
    fun readSettings() {
        name.value = null; regions.value = null; sharing.value = null; site.value = null; bleName.value = null
        val at = System.currentTimeMillis(); settingsAsked.value = at; giveUp(settingsAsked, at)
        send(Cmd.getName()); send(Cmd.getRegions()); send(Cmd.getSharing()); send(Cmd.getSite()); send(Cmd.getBleName())
    }

    // Each change is sent alone; the node answers with what it now has, which fills the matching card again.
    fun setName(v: String) = send(Cmd.setName(v.trim()))
    fun setRegions(strict: Boolean, names: String) = send(Cmd.setRegions(strict, names.trim()))
    fun setSharing(prec: Int, latE7: Int, lonE7: Int, telemetry: Boolean, moves: Boolean, carry: Boolean) = send(Cmd.setSharing(prec, latE7, lonE7, telemetry, moves, carry))
    fun setSite(heightDm: Int, gainHdb: Int, owner: String) = send(Cmd.setSite(heightDm, gainHdb, owner))
    fun setBleName(v: String) = send(Cmd.setBleName(v.trim()))

    fun setFull(on: Boolean) { full.value = on }

    fun askNeighbors() { neighbors.value = null; val at = System.currentTimeMillis(); neighborsAsked.value = at; giveUp(neighborsAsked, at); send(Cmd.getNeighbors()) }

    fun setBlePin(pin: Int) { blePin.value = null; send(Cmd.setBlePin(pin)) }

    /** Tries new radio settings on the node for [TRIAL_MINUTES] minutes. */
    fun tryRadio(cfg: RadioCfg) {
        val to = target.value
        stopTimers()
        val until = System.currentTimeMillis() + TRIAL_MINUTES * 60_000L
        trial.value = Trial(to, cfg, until, "applied")
        send(Cmd.setRadioTrial(cfg, TRIAL_MINUTES))
        expiry = scope.launch {
            delay(until - System.currentTimeMillis())
            trial.value?.takeIf { it.phase == "applied" || it.phase == "confirming" }?.let {
                trial.value = it.copy(phase = "expired")
                retry?.cancel()
                message.value = "The radio change was not confirmed in time, so the node goes back to its old settings."
            }
        }
    }

    /** Confirms the trial and keeps asking every 15 seconds until the node answers with the settings it now runs. */
    fun confirm() {
        val t = trial.value ?: return
        if (t.phase != "applied" && t.phase != "confirming") return
        trial.value = t.copy(phase = "confirming")
        retry?.cancel()
        retry = scope.launch {
            while (trial.value?.phase == "confirming") {
                send(Cmd.confirmRadio())
                delay(15_000)
            }
        }
    }

    private fun stopTimers() { expiry?.cancel(); retry?.cancel() }

    fun onReply(from: String, inner: Ev?) {
        if (from != target.value) return
        when (inner) {
            is Ev.Stats -> { statsAsked.value = null; stats.update { old ->
                // A short status is one frame; a full one comes in chunks: a frame with key 1 starts a new set.
                val m = if (inner.items.any { it.first == 1 }) mutableMapOf() else old.toMutableMap()
                inner.items.forEach { (k, v) -> m[k] = v }
                m
            } }
            is Ev.Neighbors -> { neighborsAsked.value = null; neighbors.update { if (inner.part == 0) inner.items else (it ?: emptyList()) + inner.items } }
            is Ev.Radio -> {
                radio.value = inner.cfg; radioAsked.value = null
                val t = trial.value
                // After the confirmation, settings equal to the trial's mean the node saved them.
                if (t != null && t.target == from && t.phase == "confirming" && t.cfg == inner.cfg) {
                    trial.value = t.copy(phase = "saved"); stopTimers()
                    message.value = "Saved. The node confirmed the new radio settings."
                }
            }
            is Ev.Name -> { name.value = inner.name; settingsAsked.value = null }
            is Ev.Regions -> { regions.value = inner; settingsAsked.value = null }
            is Ev.Sharing -> { sharing.value = inner; settingsAsked.value = null }
            is Ev.Site -> { site.value = inner; settingsAsked.value = null }
            is Ev.BleName -> { bleName.value = inner.name; settingsAsked.value = null }
            is Ev.BlePin -> {
                blePin.value = inner.own
                message.value = if (inner.own) "Bluetooth code saved" else "The node still has the factory Bluetooth code"
            }
            is Ev.Error -> {
                statsAsked.value = null; neighborsAsked.value = null; radioAsked.value = null; settingsAsked.value = null
                message.value =
                // The node answers in English that it does not know us: say which address it did not know and what to do.
                if (inner.text.contains("not an administrator", ignoreCase = true))
                    tr("This device is not on the node's administrator list, so it will not take orders from it. Add this address under Administrators at the node itself (over USB or Bluetooth), or ask an administrator to do it: {0}", Node.me.value?.addr ?: Node.prefs.ownDevices?.me ?: "")
                else inner.text
            }
            else -> {}
        }
    }
}

