package dk.maarse.app

import org.json.JSONObject
import java.security.SecureRandom

/**
 * The rules of war driving and its points: plain code, so it can be tested without a car or a radio. The JSON of a
 * point is also what the server receives (docs/reference/war-driving-api.md).
 */
object WarDrive {
    /** While war driving the radio scans again after this distance, but at most this often (many drivers share the
     * same airtime): about every 210 m at 50 km/h and every 310 m at 110 km/h. The node itself refuses scans closer than 10 s. */
    const val SCAN_MOVE_M = 200.0
    const val SCAN_EVERY_MS = 10_400L

    /** No answer this long after a scan went out: nothing answered there. */
    const val SILENT_AFTER_MS = ScanNearby.WAIT_MS

    /** Shown before every trip, on the phone and in the car. */
    const val WARNING = "Everything measured from here on, including this starting point, is published for everyone to see, " +
        "together with your radio and antenna. Anyone may use it for anything (CC0). Move away first if you do not want to start here."

    /** The same warning in the car, whose small screen shows only two lines. */
    const val WARNING_CAR = "From here on all is public and free to use (CC0): where you start and drive, radio and antenna."

    /** The free text about the equipment is at most this long. */
    const val NOTE_MAX = 60

    /** A field is a hexagon about 700 m across (this corner radius), about half a minute of driving at 80 km/h. No map
     * draws cells smaller than this, so a driven route has no gaps at any zoom. */
    const val FIELD_RADIUS_M = 400.0

    /** A trip keeps at most this many points in one field, and none closer to another than [SPACING_M]. */
    private const val FIELD_MAX = 10
    private const val SPACING_M = 100.0

    /**
     * Whether a trip that already has points at [kept] also keeps one [here]. The first measurements are kept, never
     * the best: the map must not look better than it is.
     */
    fun keep(here: CarMap.Geo, kept: List<CarMap.Geo>): Boolean {
        val field = CarMap.cellKey(here, FIELD_RADIUS_M)
        var inField = 0
        for (p in kept) {
            if (CarMap.cellKey(p, FIELD_RADIUS_M) != field) continue
            if (Drive.km(here, p) * 1000 < SPACING_M) return false
            inField++
        }
        return inField < FIELD_MAX
    }

    /** Routing roles whose radios stay put: what is heard from them is coverage. */
    private val FIXED_ROLES = setOf(1, 3)

    enum class Antenna(val wire: String, val label: String) {
        BUILTIN("builtin", "Built-in"), STICK("stick", "Stick antenna"), MAGNETIC("magnetic", "Magnetic mount"),
        OUTDOOR("outdoor", "Outdoor antenna"), OTHER("other", "Other antenna")
    }

    enum class Placement(val wire: String, val label: String) {
        INSIDE("inside", "Inside the car"), ROOF("roof", "On the roof"), OUTSIDE("outside", "Outside, elsewhere"),
        ON_FOOT("on_foot", "On foot or bicycle")
    }

    /** The radio's settings while the point was measured. */
    data class Radio(val freqKhz: Long, val bwHz: Long, val sf: Int, val cr: Int, val txDbm: Int)

    /** What the person measures with. [board] comes from the radio, the rest is entered once. */
    data class Equipment(val board: Int?, val antenna: Antenna, val gainDbi: Double?, val placement: Placement, val note: String)

    /**
     * One place where a repeater or anchor was heard, with [snrUp] when it answered a scan and said how well it heard
     * us. Without [node] (and signal) it is a silent point: we scanned there and nothing answered.
     */
    data class Point(
        val id: String, val trip: String, val t: Long, val lat: Double, val lon: Double,
        val from: PositionSource.From, val accM: Double?, val node: String?, val snr: Int?, val rssi: Int?,
        val radio: Radio, val equipment: Equipment, val app: String, val snrUp: Int? = null,
    )

    /** A repeater or anchor that is not a person: a radio that stays put. */
    fun isFixed(n: NodeEntry) = !n.person && n.role in FIXED_ROLES

    /**
     * Those of the neighbours that are repeaters or anchors, with their full address. A person's own radio is left
     * out (it would publish where that person is), and so is a node whose role is not yet known.
     */
    fun fixedNodes(list: List<Neighbor>, nodes: Collection<NodeEntry>): Map<Neighbor, String> {
        val found = LinkedHashMap<Neighbor, String>()
        for (n in list) {
            // The list gives only the start of an address: if two nodes share it, which one was heard is a guess.
            val node = nodes.filter { it.addr.startsWith(n.prefix) }.singleOrNull() ?: continue
            if (isFixed(node)) found[n] = node.addr
        }
        return found
    }

    /** Whether what a node answers counts: not one of our own ([own]), and not one that moves. */
    fun counts(addr: String, moving: Boolean, own: Set<String>) = !moving && addr !in own

    /**
     * A single scan without an answer may just be a lost packet. Silence is published from the second in a row, and then
     * both places are silent; every further one is silent at once. The person's own map shows every one.
     */
    class Silence<T : Any> {
        private var held: T? = null
        private var streak = 0

        /** A scan went unanswered at [place]: the places to publish as silent now. */
        fun missed(place: T): List<T> {
            streak++
            if (streak == 1) {
                held = place
                return emptyList()
            }
            return listOfNotNull(held, place).also { held = null }
        }

        /** Something answered: whatever was held back is not silent after all. */
        fun answered() {
            streak = 0
            held = null
        }
    }

    /** Is it time for the next scan? [last] and [lastMs] are where and when the previous one was asked. */
    fun scanDue(last: CarMap.Geo?, lastMs: Long, here: CarMap.Geo, nowMs: Long): Boolean =
        last == null || (nowMs - lastMs >= SCAN_EVERY_MS && Drive.km(last, here) * 1000 >= SCAN_MOVE_M)

    private val random by lazy { SecureRandom() }

    /** 32 hex characters, for a point or a trip. */
    fun newId(): String = ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it.toInt() and 0xff) }

    private fun orNull(v: Any?): Any = v ?: JSONObject.NULL

    fun json(p: Point): JSONObject = JSONObject()
        .put("id", p.id).put("trip", p.trip).put("t", p.t).put("lat", p.lat).put("lon", p.lon)
        .put("pos", if (p.from == PositionSource.From.RADIO) "radio" else "device").put("acc_m", orNull(p.accM))
        .put("kind", if (p.node == null) "silent" else "heard")
        .put("node", orNull(p.node)).put("snr", orNull(p.snr)).put("rssi", orNull(p.rssi))
        .apply { if (p.snrUp != null) put("snr_up", p.snrUp) }
        .put("radio", JSONObject().put("freq_khz", p.radio.freqKhz).put("bw_hz", p.radio.bwHz).put("sf", p.radio.sf).put("cr", p.radio.cr).put("tx_dbm", p.radio.txDbm))
        .put("equipment", equipmentJson(p.equipment).put("board", orNull(p.equipment.board)))
        .put("app", p.app)

    /** The equipment without the board, as it is kept in the settings. */
    fun equipmentJson(e: Equipment): JSONObject = JSONObject()
        .put("antenna", e.antenna.wire).put("gain_dbi", orNull(e.gainDbi)).put("placement", e.placement.wire).put("note", e.note.take(NOTE_MAX))

    /** Null if the antenna or placement is not one we know. */
    fun parseEquipment(o: JSONObject): Equipment? {
        val antenna = Antenna.entries.firstOrNull { it.wire == o.optString("antenna") } ?: return null
        val placement = Placement.entries.firstOrNull { it.wire == o.optString("placement") } ?: return null
        return Equipment(
            if (o.isNull("board")) null else o.optInt("board"), antenna,
            if (o.isNull("gain_dbi")) null else o.optDouble("gain_dbi"), placement, o.optString("note"),
        )
    }

    /** A saved point, or null if the object is not one. */
    fun parse(o: JSONObject): Point? = runCatching {
        val radio = o.getJSONObject("radio")
        Point(
            o.getString("id"), o.getString("trip"), o.getLong("t"), o.getDouble("lat"), o.getDouble("lon"),
            if (o.getString("pos") == "radio") PositionSource.From.RADIO else PositionSource.From.PHONE,
            if (o.isNull("acc_m")) null else o.getDouble("acc_m"),
            if (o.isNull("node")) null else o.getString("node"),
            if (o.isNull("snr")) null else o.getInt("snr"), if (o.isNull("rssi")) null else o.getInt("rssi"),
            Radio(radio.getLong("freq_khz"), radio.getLong("bw_hz"), radio.getInt("sf"), radio.getInt("cr"), radio.getInt("tx_dbm")),
            parseEquipment(o.getJSONObject("equipment"))!!, o.getString("app"),
            if (o.isNull("snr_up")) null else o.getInt("snr_up"),
        )
    }.getOrNull()
}
