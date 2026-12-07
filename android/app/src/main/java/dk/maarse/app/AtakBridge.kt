package dk.maarse.app

import kotlinx.coroutines.flow.MutableStateFlow
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit

/**
 * The link between Må:rse and ATAK on the same phone, over loopback (nothing leaves the phone): UDP to ATAK's input,
 * and a TCP server for what ATAK sends (ATAK binds the UDP port of an output itself, so UDP would collide).
 *
 *  - Må:rse to ATAK: contacts (with a position, favourites and nicknamed) appear on ATAK's map and in its contact
 *    list; a direct message that arrives shows up in ATAK as a chat message from that contact.
 *  - ATAK to Må:rse: ATAK's own position becomes the shared position (when sharing is on), and a direct chat message
 *    to one of those contacts is sent as a normal Må:rse direct message.
 *
 * ATAK is set up once with an input (UDP, port [Prefs.atakInPort], default 4242, which ATAK already has) and an output
 * (TCP to 127.0.0.1:[Prefs.atakListenPort]). Messaging in Må:rse is unchanged; this only adds a second way in and out.
 * Group channels are not bridged. See docs/guides/atak.md.
 */
object AtakBridge {
    data class State(val running: Boolean = false, val note: String = "", val atakUid: String? = null, val lastFromAtak: Long = 0, val sent: Int = 0, val received: Int = 0, val objectsOut: Int = 0, val objectsIn: Int = 0)

    val state = MutableStateFlow(State())

    private const val LOOPBACK = "127.0.0.1"
    private const val TICK_S = 30L
    /** A position from ATAK counts as current for this long. */
    private const val FIX_MS = 2 * 60_000L
    private const val CHATS_PER_MINUTE = 10
    private const val MAX_CLIENTS = 4
    private const val OBJECTS_PER_MINUTE = 20
    /** A broadcast from ATAK (no named receiver) goes to at most this many favourites. */
    private const val BROADCAST_TO = 8

    private var executor: ScheduledExecutorService? = null
    private var sender: DatagramSocket? = null
    private var server: ServerSocket? = null
    private val clients = ArrayList<Socket>()
    private var ownFix: Cot.In.Position? = null
    private var ownFixAt = 0L
    private val seen = LinkedHashSet<String>()
    private val rate = ArrayDeque<Long>()
    /** Messages from Må:rse contacts waiting for ATAK to say who it is (its uid is learned from its first event). */
    private val waiting = ArrayList<Triple<String, String, String>>()
    /** Contact address to loopback address and back; rebuilt with every contact push. */
    @Volatile private var hosts: Map<String, String> = emptyMap()
    @Volatile private var addrByHost: Map<String, String> = emptyMap()
    private val seenObjects = LinkedHashSet<Int>()
    private val objectRate = ArrayDeque<Long>()
    /** Objects on their way in (file id to buffer). */
    private class In(val from: String, val buf: ByteArray, var got: Int = 0)
    private val incoming = HashMap<Long, In>()

    /** ATAK's last position, if it is recent enough to use; see [Node.updatePosition]. */
    @Synchronized fun fix(): CarMap.Geo? =
        ownFix?.takeIf { System.currentTimeMillis() - ownFixAt <= FIX_MS }?.let { CarMap.Geo(it.lat, it.lon) }

    fun init() { if (Node.prefs.atak) start() }

    fun setEnabled(on: Boolean) {
        Node.prefs.atak = on
        stop()
        if (on) start()
    }

    /** Applies new ports: the listener has to be rebound. */
    fun restart() { stop(); if (Node.prefs.atak) start() }

    @Synchronized private fun start() {
        if (executor != null) return
        val listen = Node.prefs.atakListenPort
        val srv = try {
            ServerSocket().apply { reuseAddress = true; bind(InetSocketAddress(listen)) }
        } catch (e: Exception) {
            state.value = State(false, "Cannot listen on port $listen: ${e.message}")
            return
        }
        server = srv
        sender = DatagramSocket()
        val ex = Executors.newScheduledThreadPool(1) { r -> Thread(r, "atak").apply { isDaemon = true } }
        executor = ex
        state.value = State(true, "Listening on 127.0.0.0/8:$listen (TCP), sending to $LOOPBACK:${Node.prefs.atakInPort}")
        Thread({ acceptLoop(srv) }, "atak-accept").apply { isDaemon = true }.start()
        ex.scheduleWithFixedDelay({ runCatching { pushContacts() } }, 2, TICK_S, TimeUnit.SECONDS)
    }

    @Synchronized private fun stop() {
        executor?.shutdownNow(); executor = null
        runCatching { server?.close() }; server = null
        synchronized(clients) { clients.forEach { runCatching { it.close() } }; clients.clear() }
        runCatching { sender?.close() }; sender = null
        ownFix = null
        waiting.clear()
        state.value = State(false, "Off")
    }

    private fun acceptLoop(srv: ServerSocket) {
        while (!srv.isClosed) {
            try {
                val c = srv.accept()
                // The server is bound to every address so that all of 127/8 reaches it; the network must not.
                if (!c.inetAddress.isLoopbackAddress) { runCatching { c.close() }; continue }
                val ok = synchronized(clients) { if (clients.size >= MAX_CLIENTS) false else { clients.add(c); true } }
                if (!ok) { runCatching { c.close() }; continue }
                Thread({ readLoop(c) }, "atak-client").apply { isDaemon = true }.start()
            } catch (e: Exception) {
                if (srv.isClosed) return
            }
        }
    }

    /** One connection from ATAK: a stream of CoT events, cut into events by [Cot.splitStream]. */
    private fun readLoop(c: Socket) {
        try {
            val dest = c.localAddress?.hostAddress ?: LOOPBACK
            val reader = c.getInputStream().reader(Charsets.UTF_8)
            val chars = CharArray(4096)
            var pending = ""
            while (true) {
                val n = reader.read(chars)
                if (n < 0) break
                val (events, rest) = Cot.splitStream(pending + String(chars, 0, n))
                pending = rest
                events.forEach { handle(it, dest) }
            }
        } catch (_: Exception) {
        } finally {
            runCatching { c.close() }
            synchronized(clients) { clients.remove(c) }
        }
    }

    /**
     * One event from ATAK. [dest] is the loopback address ATAK connected to: [LOOPBACK] for the output (broadcast),
     * or the address of one contact (see [Cot.contactHosts]).
     */
    fun handle(xml: String, dest: String = LOOPBACK) {
        if (Cot.objectOf(xml, state.value.atakUid) != null) { forwardObject(xml, dest); return }
        when (val ev = Cot.parse(xml) ?: return) {
            is Cot.In.Position -> synchronized(this) {
                ownFix = ev; ownFixAt = System.currentTimeMillis()
                learn(ev.uid)
            }
            is Cot.In.Chat -> {
                learn(ev.atakUid)
                if (!accept(ev.eventUid)) return
                val conv = "dm:${ev.toAddr}"
                Node.post {
                    // The same split as a reply from a notification: a long ATAK message becomes several.
                    CarInbox.splitReply(ev.text, Node.maxText(conv)).forEach { Node.sendText(conv, it) }
                }
                state.value = state.value.copy(received = state.value.received + 1, lastFromAtak = System.currentTimeMillis())
            }
        }
    }

    /** True once per event uid, and at most [CHATS_PER_MINUTE] a minute: another app on the phone can reach this port. */
    @Synchronized private fun accept(eventUid: String): Boolean {
        val now = System.currentTimeMillis()
        if (!seen.add(eventUid)) return false
        if (seen.size > 200) seen.remove(seen.first())
        while (rate.isNotEmpty() && now - rate.first() > 60_000) rate.removeFirst()
        if (rate.size >= CHATS_PER_MINUTE) return false
        rate.addLast(now)
        return true
    }

    private fun learn(uid: String) {
        val first = state.value.atakUid != uid
        state.value = state.value.copy(atakUid = uid, lastFromAtak = System.currentTimeMillis())
        if (first) flushWaiting(uid)
    }

    // ---------- objects ----------

    /** A marker, route or drawing from ATAK: sent to the contact it was sent to, or to the favourites for a broadcast. */
    private fun forwardObject(xml: String, dest: String) {
        val key = (xml.length.toString() + xml.hashCode()).hashCode()
        val targets = if (dest == LOOPBACK) Node.prefs.favUsers.take(BROADCAST_TO) else listOfNotNull(addrByHost[dest])
        if (targets.isEmpty()) return
        val now = System.currentTimeMillis()
        synchronized(this) {
            if (!seenObjects.add(key)) return
            if (seenObjects.size > 200) seenObjects.remove(seenObjects.first())
            while (objectRate.isNotEmpty() && now - objectRate.first() > 60_000) objectRate.removeFirst()
            if (objectRate.size >= OBJECTS_PER_MINUTE) return
            objectRate.addLast(now)
        }
        val data = Cot.pack(xml)
        if (data.size > Node.fileMax()) { state.value = state.value.copy(note = "An object from ATAK is too large to send (${data.size} bytes)"); return }
        Node.post { targets.forEach { Node.sendSilentFile(it, data, Cot.OBJECT_MIME, "cot.bin") } }
        state.value = state.value.copy(objectsOut = state.value.objectsOut + 1)
    }

    /** True if the bridge takes this incoming file (a CoT object) instead of the chat. */
    fun expecting(mime: String) = mime == Cot.OBJECT_MIME && state.value.running

    fun onIncoming(ev: Ev.FileIncoming): Boolean {
        if (!expecting(ev.mime)) return false
        if (ev.size in 1..Cot.MAX_OBJECT) synchronized(incoming) { incoming[ev.fileId] = In(ev.from, ByteArray(ev.size)) }
        return true
    }

    fun onChunk(ev: Ev.FileChunk): Boolean = synchronized(incoming) {
        val f = incoming[ev.fileId] ?: return false
        val n = minOf(ev.data.size, f.buf.size - ev.offset)
        if (ev.offset >= 0 && n > 0) System.arraycopy(ev.data, 0, f.buf, ev.offset, n)
        true
    }

    /** A finished object: checked, cleaned and handed to ATAK's input. */
    fun onDone(ev: Ev.FileDone): Boolean {
        val f = synchronized(incoming) { incoming.remove(ev.fileId) } ?: return false
        if (!ev.ok) return true
        val xml = Cot.unpack(f.buf) ?: return true
        val clean = Cot.sanitizeObject(xml, state.value.atakUid) ?: return true
        send(clean)
        state.value = state.value.copy(objectsIn = state.value.objectsIn + 1)
        return true
    }

    /** A direct message arrived from [from]: ATAK shows it as chat from that contact. */
    fun onDirect(from: String, text: String) {
        if (!state.value.running) return
        val uid = state.value.atakUid
        if (uid == null) {
            synchronized(this) { waiting.add(Triple(from, text, UUID.randomUUID().toString())); if (waiting.size > 50) waiting.removeAt(0) }
            return
        }
        send(Cot.chatToAtak(from, Node.label(from), uid, text, UUID.randomUUID().toString(), System.currentTimeMillis()))
    }

    private fun flushWaiting(uid: String) {
        val list = synchronized(this) { waiting.toList().also { waiting.clear() } }
        list.forEach { (from, text, id) -> send(Cot.chatToAtak(from, Node.label(from), uid, text, id, System.currentTimeMillis())) }
    }

    /** Every [TICK_S] seconds: the contacts, so ATAK keeps them fresh and finds new ones. */
    private fun pushContacts() {
        val now = System.currentTimeMillis()
        val show = Cot.contactsToShow(Node.nodes.value.values, Node.prefs.favUsers.toSet(), Node.nicknames.value.keys, now)
        val map = Cot.contactHosts(show.map { it.addr })
        hosts = map
        addrByHost = map.entries.associate { it.value to it.key }
        for (n in show) send(Cot.position(n.addr, Node.label(n.addr), n.lat, n.lon, n.role, "${map[n.addr]}:${Node.prefs.atakListenPort}:tcp", now))
    }

    private fun send(xml: String) {
        val s = sender ?: return
        val data = xml.toByteArray(Charsets.UTF_8)
        runCatching {
            s.send(DatagramPacket(data, data.size, InetAddress.getByName(LOOPBACK), Node.prefs.atakInPort))
            state.value = state.value.copy(sent = state.value.sent + 1)
        }
    }
}
