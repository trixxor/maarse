package dk.maarse.app

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/**
 * Cursor on Target (CoT), the XML that ATAK speaks, translated to and from Må:rse.
 *
 * Only what matters crosses over: a contact's name, its position and the text of a direct message. CoT is never
 * carried over LoRa (an event is 400-600 bytes as XML); it is built here on the phone for ATAK and read here from ATAK.
 * This file is pure (no Android, no sockets) so it can be tested; the sockets are in [AtakBridge].
 */
object Cot {
    const val UID_PREFIX = "MAARSE-"
    /** Input larger than this is not CoT from ATAK; it is dropped before parsing. */
    const val MAX_INPUT = 16 * 1024

    /** What ATAK sent that Må:rse understands. */
    sealed class In {
        /** ATAK's own position (a friendly ground unit that is not one of ours). */
        data class Position(val uid: String, val callsign: String, val lat: Double, val lon: Double) : In()
        /** A direct message from ATAK to the Må:rse contact [toAddr]. [atakUid] is ATAK's own uid. */
        data class Chat(val eventUid: String, val atakUid: String, val atakCallsign: String, val toAddr: String, val text: String) : In()
    }

    fun uidFor(addr: String) = UID_PREFIX + addr.lowercase()

    /** The Må:rse address behind a uid made by [uidFor]; null for any other uid. */
    fun addrOf(uid: String): String? {
        if (!uid.startsWith(UID_PREFIX)) return null
        val a = uid.substring(UID_PREFIX.length).lowercase()
        return if (a.length == 32 && a.all { it in '0'..'9' || it in 'a'..'f' }) a else null
    }

    fun time(ms: Long): String = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date(ms))

    fun esc(s: String): String = buildString {
        for (c in s) when (c) {
            '&' -> append("&amp;"); '<' -> append("&lt;"); '>' -> append("&gt;")
            '"' -> append("&quot;"); '\'' -> append("&apos;")
            // XML 1.0 cannot carry most control characters at all.
            else -> if (c >= ' ' || c == '\n' || c == '\t') append(c)
        }
    }

    private const val UNKNOWN = "9999999.0"

    /**
     * A contact on ATAK's map. [lat] and [lon] null (or 0/0) make a contact without a position: it still appears in
     * ATAK's contact list, so it can be written to. [endpoint] is where ATAK sends chat for this contact
     * (`host:port:udp`).
     */
    fun position(addr: String, callsign: String, lat: Double?, lon: Double?, role: Int?, endpoint: String, nowMs: Long, staleMs: Long = 15 * 60_000L): String {
        val has = lat != null && lon != null && !(lat == 0.0 && lon == 0.0)
        // 0 = client (a person), 1-3 = repeater, relay, anchor (equipment on the ground).
        val type = if (role != null && role in 1..3) "a-f-G-E-S" else "a-f-G-U-C"
        return "<event version=\"2.0\" uid=\"${esc(uidFor(addr))}\" type=\"$type\" time=\"${time(nowMs)}\" start=\"${time(nowMs)}\" stale=\"${time(nowMs + staleMs)}\" how=\"m-g\">" +
            "<point lat=\"${if (has) lat else 0.0}\" lon=\"${if (has) lon else 0.0}\" hae=\"$UNKNOWN\" ce=\"$UNKNOWN\" le=\"$UNKNOWN\"/>" +
            "<detail><contact callsign=\"${esc(callsign)}\" endpoint=\"${esc(endpoint)}\"/>" +
            "<__group name=\"Cyan\" role=\"Team Member\"/>" +
            "<remarks>Må:rse</remarks></detail></event>"
    }

    /** A direct message from the Må:rse contact [fromAddr] to ATAK's own uid [atakUid]. */
    fun chatToAtak(fromAddr: String, fromCallsign: String, atakUid: String, text: String, messageId: String, nowMs: Long): String {
        val from = uidFor(fromAddr)
        return "<event version=\"2.0\" uid=\"GeoChat.${esc(from)}.${esc(atakUid)}.${esc(messageId)}\" type=\"b-t-f\" time=\"${time(nowMs)}\" start=\"${time(nowMs)}\" stale=\"${time(nowMs + 60_000)}\" how=\"h-g-i-g-o\">" +
            "<point lat=\"0.0\" lon=\"0.0\" hae=\"$UNKNOWN\" ce=\"$UNKNOWN\" le=\"$UNKNOWN\"/>" +
            "<detail><__chat parent=\"RootContactGroup\" groupOwner=\"false\" messageId=\"${esc(messageId)}\" chatroom=\"${esc(fromCallsign)}\" id=\"${esc(atakUid)}\" senderCallsign=\"${esc(fromCallsign)}\">" +
            "<chatgrp uid0=\"${esc(from)}\" uid1=\"${esc(atakUid)}\" id=\"${esc(atakUid)}\"/></__chat>" +
            "<link uid=\"${esc(from)}\" type=\"a-f-G-U-C\" relation=\"p-p\"/>" +
            "<remarks source=\"${esc(from)}\" to=\"${esc(atakUid)}\" time=\"${time(nowMs)}\">${esc(text)}</remarks></detail></event>"
    }

    private val ATTR = Regex("""([A-Za-z_][\w:.-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')""")
    private const val BODY = """((?:[^>"']|"[^"]*"|'[^']*')*)"""
    private val EVENT = Regex("<event\\b$BODY>")
    private val POINT = Regex("<point\\b$BODY>")
    private val CHAT = Regex("<__chat\\b$BODY>")
    private val CHATGRP = Regex("<chatgrp\\b$BODY>")
    private val CONTACT = Regex("<contact\\b$BODY>")
    private val REMARKS = Regex("<remarks\\b$BODY>(.*?)</remarks>", RegexOption.DOT_MATCHES_ALL)

    private fun attrs(s: String): Map<String, String> =
        ATTR.findAll(s).associate { it.groupValues[1] to unesc(it.groupValues[2].ifEmpty { it.groupValues[3] }) }

    fun unesc(s: String): String {
        if ('&' !in s) return s
        return Regex("&(#x[0-9a-fA-F]+|#[0-9]+|lt|gt|amp|quot|apos);").replace(s) { m ->
            when (val e = m.groupValues[1]) {
                "lt" -> "<"; "gt" -> ">"; "amp" -> "&"; "quot" -> "\""; "apos" -> "'"
                else -> {
                    val cp = runCatching { if (e[1] == 'x') e.substring(2).toInt(16) else e.substring(1).toInt() }.getOrNull()
                    if (cp != null && cp in 1..0x10FFFF && cp !in 0xD800..0xDFFF) String(Character.toChars(cp)) else ""
                }
            }
        }
    }

    /**
     * Reads one CoT event. Returns null for anything that is not a position or a direct message that [AtakBridge]
     * should act on: other event types, group chat ("All Chat Rooms"), a message to someone who is not a Må:rse
     * contact, text that is empty, and anything with a DOCTYPE or entity declaration.
     */
    fun parse(xml: String): In? {
        if (xml.length > MAX_INPUT || xml.contains("<!DOCTYPE", true) || xml.contains("<!ENTITY", true)) return null
        val event = attrs(EVENT.find(xml)?.groupValues?.get(1) ?: return null)
        val uid = event["uid"] ?: return null
        val type = event["type"] ?: return null
        if (type == "b-t-f") {
            val chat = attrs(CHAT.find(xml)?.groupValues?.get(1) ?: return null)
            val grp = attrs(CHATGRP.find(xml)?.groupValues?.get(1) ?: return null)
            // A direct message names the contact it is for; a group message names a room ("All Chat Rooms").
            val to = addrOf(grp["uid1"] ?: return null) ?: return null
            val atak = grp["uid0"]?.takeIf { it.isNotEmpty() && addrOf(it) == null } ?: return null
            val remarks = REMARKS.find(xml) ?: return null
            val text = unesc(remarks.groupValues[2]).trim()
            if (text.isEmpty()) return null
            val callsign = chat["senderCallsign"] ?: ""
            return In.Chat(uid, atak, callsign, to, text)
        }
        // ATAK's own position: a friendly unit that is not one of the contacts we made.
        if (type.startsWith("a-f-") && addrOf(uid) == null) {
            val p = attrs(POINT.find(xml)?.groupValues?.get(1) ?: return null)
            val lat = p["lat"]?.toDoubleOrNull() ?: return null
            val lon = p["lon"]?.toDoubleOrNull() ?: return null
            if (lat !in -90.0..90.0 || lon !in -180.0..180.0 || (lat == 0.0 && lon == 0.0)) return null
            val callsign = attrs(CONTACT.find(xml)?.groupValues?.get(1) ?: "")["callsign"] ?: ""
            return In.Position(uid, callsign, lat, lon)
        }
        return null
    }

    /**
     * Cuts a TCP stream of CoT into whole events. Returns the events found and what is left (an unfinished event, or the
     * start of one), to be put in front of the next bytes. Anything before an event is dropped; an unfinished event
     * longer than [MAX_INPUT] is dropped too, so a sender that never finishes cannot make the buffer grow.
     */
    fun splitStream(buffer: String): Pair<List<String>, String> {
        val events = ArrayList<String>()
        var rest = buffer
        while (true) {
            val start = rest.indexOf("<event")
            if (start < 0) {
                // The end of the buffer may be the start of "<event" cut in two.
                val keep = (5 downTo 1).firstOrNull { rest.length >= it && "<event".startsWith(rest.takeLast(it)) } ?: 0
                return events to rest.takeLast(keep)
            }
            val end = rest.indexOf("</event>", start)
            if (end < 0) return events to (if (rest.length - start > MAX_INPUT) "" else rest.substring(start))
            events.add(rest.substring(start, end + "</event>".length))
            rest = rest.substring(end + "</event>".length)
        }
    }

    // ---------- objects: markers, routes, drawings (anything that is not a chat or a person's position) ----------

    /** MIME type of a CoT object carried as a file between two Må:rse phones. */
    const val OBJECT_MIME = "application/vnd.maarse.cot"
    /** Largest CoT object, as XML, that is carried or accepted. */
    const val MAX_OBJECT = 48 * 1024

    private val OBJECT_TYPES = listOf("a-", "b-m-", "b-i-", "b-r-", "u-d-", "u-rb-", "u-r-")
    /** Detail elements that make ATAK fetch or send something by itself; never passed on. */
    private val DANGEROUS_DETAIL = Regex("""<(fileshare|marti|ackrequest|__video|__serverdestination|__geofence|attachment_list|sensor)\b[^>]*?(/>|>.*?</\1>)""", RegexOption.DOT_MATCHES_ALL)

    /** The event's uid and type if it is an object to carry, else null. Contacts and people are not objects. */
    fun objectOf(xml: String, ownUid: String?): Pair<String, String>? {
        if (xml.length > MAX_OBJECT || xml.contains("<!DOCTYPE", true) || xml.contains("<!ENTITY", true)) return null
        val ev = attrs(EVENT.find(xml)?.groupValues?.get(1) ?: return null)
        val uid = ev["uid"] ?: return null
        val type = ev["type"] ?: return null
        if (uid == ownUid || addrOf(uid) != null || uid.startsWith(UID_PREFIX) || uid.length > 128) return null
        // A friendly ground unit that is a person is a position, handled elsewhere.
        if (type.startsWith("a-f-G-U-C") && ev["how"]?.startsWith("m-g") == true) return null
        if (OBJECT_TYPES.none { type.startsWith(it) }) return null
        return uid to type
    }

    /** Deflate. */
    fun pack(xml: String): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        java.util.zip.DeflaterOutputStream(out, java.util.zip.Deflater(9, true)).use { it.write(xml.toByteArray(Charsets.UTF_8)) }
        return out.toByteArray()
    }

    /** Inflate, with a hard limit on the result (a small file must not become a huge one). Null when it is not valid. */
    fun unpack(data: ByteArray): String? {
        return try {
        val inf = java.util.zip.InflaterInputStream(data.inputStream(), java.util.zip.Inflater(true))
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(4096)
        while (true) {
            val n = inf.read(buf)
            if (n < 0) break
            if (out.size() + n > MAX_OBJECT) return null
            out.write(buf, 0, n)
        }
        String(out.toByteArray(), Charsets.UTF_8)
        } catch (_: Exception) { null }
    }

    /**
     * Makes a received object safe to hand to ATAK: it must still be an object (not a chat, not a position of ours),
     * must not replace ATAK's own uid, and loses the detail elements that make ATAK fetch or send things by itself.
     * Returns null when it should be dropped.
     */
    fun sanitizeObject(xml: String, ownUid: String?): String? {
        objectOf(xml, ownUid) ?: return null
        return DANGEROUS_DETAIL.replace(xml, "")
    }

    // ---------- one loopback address per contact ----------

    /**
     * ATAK's chat and "Send" go to a contact's endpoint, and a marker sent that way carries no name of the receiver.
     * Every contact therefore gets its own loopback address (127.0.n.m, all of 127/8 is this phone), and the bridge
     * reads which address ATAK connected to. 127.0.0.1 is kept for ATAK's output (broadcast). Stable: the same contact
     * gets the same address as long as the set of contacts does not collide.
     */
    fun contactHosts(addrs: Collection<String>): Map<String, String> {
        val used = HashSet<Int>()
        val out = LinkedHashMap<String, String>()
        for (a in addrs.sorted()) {
            var i = (a.take(4).toIntOrNull(16) ?: 0) and 0xffff
            var tries = 0
            while ((i < 2 || i in used) && tries < 70000) { i = (i + 1) and 0xffff; tries++ }
            used.add(i)
            out[a] = "127.0.${i shr 8}.${i and 255}"
        }
        return out
    }

    /**
     * Which nodes ATAK is told about: everyone with a position that was heard in the last [withinMs], plus the
     * favourites and the people with a nickname even without one (so they can be written to). At most [max].
     */
    fun contactsToShow(nodes: Collection<NodeEntry>, favourites: Set<String>, nicknamed: Set<String>, nowMs: Long, withinMs: Long = 6 * 3_600_000L, max: Int = 200): List<NodeEntry> =
        nodes.filter { n ->
            val placed = n.lat != null && n.lon != null && !(n.lat == 0.0 && n.lon == 0.0)
            (placed && nowMs - n.lastHeard <= withinMs) || n.addr in favourites || n.addr in nicknamed
        }.sortedByDescending { it.lastHeard }.take(max)
}
