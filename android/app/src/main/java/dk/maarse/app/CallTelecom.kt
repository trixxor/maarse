package dk.maarse.app

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.telecom.DisconnectCause
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlScope
import androidx.core.telecom.CallEndpointCompat
import androidx.core.telecom.CallsManager
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Tells Android that a Må:rse call is a call. With that, Android Auto shows it on the car screen with answer and
 * hang up, the wheel buttons work, the car's microphone and speakers are used and the microphone stays open while
 * the app is in the background. The call itself stays in [Calls]; this follows its state.
 */
object CallTelecom {
    private lateinit var app: Context
    private var manager: CallsManager? = null
    private val scope = MainScope()
    private var control: CallControlScope? = null
    private var endpoints: List<CallEndpointCompat> = emptyList()

    /** False on a phone that refuses the registration: calls then work as before, on the phone only. */
    val available get() = manager != null

    fun init(ctx: Context) {
        app = ctx.applicationContext
        manager = runCatching { CallsManager(app).apply { registerAppWithTelecom(CallsManager.CAPABILITY_BASELINE) } }
            .onFailure { Node.note("Calls are not shown in the car: ${it.message}") }.getOrNull()
    }

    /** A call has begun to ring, in either direction. */
    fun add(id: Int, peer: String, incoming: Boolean) {
        val telecom = manager ?: return
        runCatching { app.startForegroundService(Intent(app, CallService::class.java)) }
        val attributes = CallAttributesCompat(
            displayName = Node.label(peer),
            address = Uri.fromParts("maarse", peer, null),
            direction = if (incoming) CallAttributesCompat.DIRECTION_INCOMING else CallAttributesCompat.DIRECTION_OUTGOING,
            callType = CallAttributesCompat.CALL_TYPE_AUDIO_CALL,
            callCapabilities = CallAttributesCompat.SUPPORTS_SET_INACTIVE,
        )
        var answeredElsewhere = false
        scope.launch {
            runCatching {
                telecom.addCall(
                    attributes,
                    // Answered from the car, a headset or a watch.
                    onAnswer = {
                        answeredElsewhere = true
                        if (Calls.state.value.id == id) Calls.answer()
                        check(Calls.state.value.phase == Calls.Phase.ACTIVE) { "Could not answer" }
                    },
                    onDisconnect = { if (Calls.state.value.id == id) Calls.hangup() },
                    onSetActive = { Calls.hold(false) },
                    onSetInactive = { Calls.hold(true) },
                ) {
                    control = this
                    launch {
                        // The state has the current value at once, so a call that ended meanwhile is closed too.
                        Calls.state.map { if (it.id == id) it.phase else Calls.Phase.IDLE }.distinctUntilChanged().collect { phase ->
                            if (phase == Calls.Phase.ACTIVE) {
                                if (!incoming) setActive() else if (!answeredElsewhere) answer(CallAttributesCompat.CALL_TYPE_AUDIO_CALL)
                            } else if (phase == Calls.Phase.IDLE) {
                                disconnect(DisconnectCause(if (Calls.state.value.note.isEmpty()) DisconnectCause.LOCAL else DisconnectCause.REMOTE))
                            }
                        }
                    }
                    launch { isMuted.drop(1).collect { Calls.setMuted(it) } }
                    launch { availableEndpoints.collect { endpoints = it } }
                    launch { currentCallEndpoint.collect { Calls.onSpeaker(it.type == CallEndpointCompat.TYPE_SPEAKER) } }
                }
            }.onFailure { Node.note("Call: Android did not take the call (${it.message})") }
            control = null
        }
    }

    /** The speaker button. False when there is no telecom call to ask. */
    fun speaker(on: Boolean): Boolean {
        val call = control ?: return false
        val wanted = if (on) endpoints.firstOrNull { it.type == CallEndpointCompat.TYPE_SPEAKER }
        else listOf(CallEndpointCompat.TYPE_BLUETOOTH, CallEndpointCompat.TYPE_WIRED_HEADSET, CallEndpointCompat.TYPE_EARPIECE)
            .firstNotNullOfOrNull { type -> endpoints.firstOrNull { it.type == type } }
        if (wanted != null) call.launch { call.requestEndpointChange(wanted) }
        return true
    }
}
