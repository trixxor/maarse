package dk.maarse.app

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * The rules of "Are you OK?": when to warn, when to send the alarm and what the messages say. Plain code, so it can
 * be tested without a phone. The web client has the same rules (the trip-tools block in maarse-client/index.html).
 */
object CheckInRules {
    /** How often the person can be asked to answer, in minutes. */
    val CHOICES = listOf(15, 30, 60, 120, 240)
    /** From the loud warning until the alarm is sent. */
    const val GRACE_MS = 5 * 60_000L
    /** An alarm nobody has confirmed is sent again after this long, [MAX_SENDS] times in all. */
    const val RESEND_MS = 5 * 60_000L
    const val MAX_SENDS = 3
    /** After this long with an unconfirmed alarm the phone is no longer woken for it. */
    const val GIVE_UP_MS = 24 * 3600_000L

    data class Pos(val lat: Double, val lon: Double, val at: Long)

    data class Trip(
        val contact: String, val everyMin: Int, val startedAt: Long,
        /** The last time the person answered (or started). */
        val answeredAt: Long,
        val due: Long,
        val warnedAt: Long = 0, val alarmedAt: Long = 0, val sends: Int = 0, val lastSendAt: Long = 0,
        /** The contact (or a post office) has the alarm. */
        val delivered: Boolean = false,
        val pos: Pos? = null,
        /** The app's message rows of the alarm, to follow their delivery. */
        val rows: List<Long> = emptyList(),
    ) {
        val phase get() = if (alarmedAt > 0) Phase.ALARM else if (warnedAt > 0) Phase.WARN else Phase.RUN
    }

    enum class Phase { RUN, WARN, ALARM }
    enum class Act { NONE, WARN, ALARM }

    fun start(contact: String, everyMin: Int, now: Long, pos: Pos? = null) =
        Trip(contact, everyMin, now, now, now + everyMin * 60_000L, pos = pos)

    /**
     * What is to be done now. [waiting]: the alarm is on its way (kept on the phone or by our node), so it is not
     * sent a second time. A warning always comes before an alarm, also when the phone noticed the time very late.
     */
    fun tick(t: Trip, now: Long, waiting: Boolean = false): Pair<Trip, Act> = when (t.phase) {
        Phase.RUN -> if (now >= t.due) t.copy(warnedAt = now) to Act.WARN else t to Act.NONE
        Phase.WARN -> if (now - t.warnedAt >= GRACE_MS) t.copy(alarmedAt = now) to Act.ALARM else t to Act.NONE
        Phase.ALARM -> {
            val again = !t.delivered && !waiting && t.sends < MAX_SENDS && (t.sends == 0 || now - t.lastSendAt >= RESEND_MS)
            t to if (again) Act.ALARM else Act.NONE
        }
    }

    /** The alarm message was handed over for sending. */
    fun sent(t: Trip, now: Long, row: Long?) = t.copy(sends = t.sends + 1, lastSendAt = now, rows = t.rows + listOfNotNull(row))

    /** "I am OK": the clock starts again. */
    fun ok(t: Trip, now: Long) = t.copy(
        answeredAt = now, due = now + t.everyMin * 60_000L, warnedAt = 0, alarmedAt = 0, sends = 0, lastSendAt = 0, delivered = false, rows = emptyList(),
    )

    /** When the phone must wake up next; null when there is nothing left to wait for. */
    fun nextWake(t: Trip, now: Long, waiting: Boolean = false): Long? = when (t.phase) {
        Phase.RUN -> t.due
        Phase.WARN -> t.warnedAt + GRACE_MS
        Phase.ALARM -> when {
            t.delivered || now - t.alarmedAt > GIVE_UP_MS -> null
            // Still on its way: look again later, the connection may be back.
            waiting -> now + RESEND_MS
            t.sends == 0 -> now + 60_000L
            t.sends < MAX_SENDS -> t.lastSendAt + RESEND_MS
            else -> null
        }
    }

    /** A message status that says the other side (or a post office) has it. */
    fun arrived(status: String) = status == "delivered" || status == "mailbox" || status == "carried"
    /** A message status that says it will still go out by itself. */
    fun onItsWay(status: String) = status == "queued" || status == "held"
    /** A message that never left the phone. */
    fun neverLeft(status: String) = status == "queued"

    fun interval(everyMin: Int) = if (everyMin < 60) tr("{0} min", everyMin) else tr("{0} h", everyMin / 60)

    /** Time of day; with the date when it is not recent. */
    fun clock(at: Long, now: Long): String =
        SimpleDateFormat(if (now - at < 12 * 3600_000L) "HH:mm" else "d/M HH:mm", Locale.ROOT).format(Date(at))

    fun coords(p: Pos): String = "%.5f, %.5f".format(Locale.ROOT, p.lat, p.lon)

    fun startText(everyMin: Int) =
        tr("Are you OK? is on: I check in every {0}. If I miss it, you get an alarm. This is not an emergency service.", interval(everyMin))

    fun endText() = tr("Are you OK? has ended. I am fine. No more check-ins.")

    fun clearText() = tr("I am OK after all. Please ignore the alarm.")

    /** The alarm: since when there is no answer, and the last known position with its time. Short enough for one radio message. */
    fun alarmText(t: Trip, now: Long): String {
        val since = clock(t.answeredAt, now)
        val p = t.pos ?: return tr("ALARM: no answer to Are you OK? since {0}. Please check on me. My position is not known.", since)
        return tr("ALARM: no answer to Are you OK? since {0}. Please check on me. Position {1} at {2}.", since, coords(p), clock(p.at, now))
    }

    // ---------- kept over a restart ----------

    fun json(t: Trip): String = org.json.JSONObject().apply {
        put("contact", t.contact); put("everyMin", t.everyMin); put("startedAt", t.startedAt); put("answeredAt", t.answeredAt)
        put("due", t.due); put("warnedAt", t.warnedAt); put("alarmedAt", t.alarmedAt); put("sends", t.sends)
        put("lastSendAt", t.lastSendAt); put("delivered", t.delivered)
        t.pos?.let { put("lat", it.lat); put("lon", it.lon); put("posAt", it.at) }
        put("rows", org.json.JSONArray(t.rows))
    }.toString()

    fun parse(s: String): Trip? = runCatching {
        val j = org.json.JSONObject(s)
        val rows = j.optJSONArray("rows")
        Trip(
            j.getString("contact"), j.getInt("everyMin"), j.getLong("startedAt"), j.getLong("answeredAt"), j.getLong("due"),
            j.optLong("warnedAt"), j.optLong("alarmedAt"), j.optInt("sends"), j.optLong("lastSendAt"), j.optBoolean("delivered"),
            if (j.has("lat")) Pos(j.getDouble("lat"), j.getDouble("lon"), j.getLong("posAt")) else null,
            if (rows == null) emptyList() else (0 until rows.length()).map { rows.getLong(it) },
        )
    }.getOrNull()
}
