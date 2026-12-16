package dk.maarse.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** The emergency message: the position, to the emergency channel and to the favourite people. */
object Emergency {
    /** The channel every Må:rse user can join to hear emergency messages. */
    const val CHANNEL = "nød"

    /** Who a message would go to, for the question before it is sent. */
    fun favourites(): List<String> = Node.prefs.favUsers

    private fun channel(channels: Map<String, String>) = channels.entries.firstOrNull { it.value.removePrefix("#") == CHANNEL }?.key

    fun send(at: CarMap.Geo?) {
        val text = Drive.emergencyText(at)
        favourites().forEach { Node.sendText("dm:$it", text) }
        val joined = channel(Node.channels.value)
        if (joined != null) { Node.sendText("ch:$joined", text); return }
        // Not on the channel yet: join it, and send when the node has said so.
        Node.joinChannel(CHANNEL)
        CoroutineScope(Dispatchers.Main).launch {
            val address = withTimeoutOrNull(15_000) { channel(Node.channels.first { channel(it) != null }) }
            if (address != null) Node.sendText("ch:$address", text) else Node.note("Emergency message: could not join #$CHANNEL")
        }
    }
}
