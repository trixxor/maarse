package dk.maarse.app

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.atan
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tan

/**
 * The rules of Sight, the camera bearing view: directions and compass, what is shown around us, the bearing sweep
 * and where saved bearings cross. Plain code, so it can be tested without a phone or a radio. The web client has the
 * direction and crossing rules too (the sight block in maarse-client/index.html).
 * docs/user/sight.md.
 */
object SightRules {
    const val SECTORS = 12
    const val SECTOR_DEG = 360.0 / SECTORS
    /** A sector is asked only while the person faces within this of its middle. */
    const val ASK_WITHIN = 10.0
    /** An answer counts only if the person still faces within this of the sector asked. */
    const val KEEP_WITHIN = 20.0
    /** A repeater saves up 30 answers (maarse-core/src/scan.rs): one bearing never asks more often than that. */
    const val MAX_ASKS = 30
    const val ON_TARGET = 12.0

    // ---------- angles ----------

    fun norm(deg: Double) = ((deg % 360) + 360) % 360

    /** How far [to] is clockwise from [from], -180 to 180. */
    fun diff(to: Double, from: Double) = norm(to - from + 180) - 180

    /** The way from [a] to [b], degrees clockwise from true north. */
    fun bearing(a: CarMap.Geo, b: CarMap.Geo): Double {
        val p1 = Math.toRadians(a.lat)
        val p2 = Math.toRadians(b.lat)
        val dl = Math.toRadians(b.lon - a.lon)
        return norm(Math.toDegrees(atan2(sin(dl) * cos(p2), cos(p1) * sin(p2) - sin(p1) * cos(p2) * cos(dl))))
    }

    private val SHORT = listOf("N", "NE", "E", "SE", "S", "SW", "W", "NW")
    private val WORDS = listOf("north", "north-east", "east", "south-east", "south", "south-west", "west", "north-west")
    private fun eighth(deg: Double) = (norm(deg) / 45).roundToInt() % 8
    fun windShort(deg: Double) = SHORT[eighth(deg)]
    fun windWord(deg: Double) = WORDS[eighth(deg)]

    enum class Side { LEFT, ON, RIGHT }
    data class Turn(val side: Side, val deg: Int)

    fun turn(bearing: Double, heading: Double, errorDeg: Double = 0.0): Turn {
        val d = diff(bearing, heading)
        val side = if (abs(d) <= maxOf(ON_TARGET, errorDeg)) Side.ON else if (d > 0) Side.RIGHT else Side.LEFT
        return Turn(side, abs(d).roundToInt())
    }

    // ---------- the compass ----------

    /**
     * The way the person faces, from Android's rotation matrix (device to east/north/up), without the magnetic
     * declination. Upright it is where the camera looks, flat it is where the top of the phone points; the sum of
     * the two holds for every tilt between. Null if neither says anything (phone upside down). [rotation] is how the
     * screen is turned (Android's Surface.ROTATION_*, 0 to 3): "the top of the phone" is the top of the picture.
     */
    fun headingFromMatrix(r: FloatArray, rotation: Int = 0): Double? {
        // The column of the device axis that points up on the screen: +Y, +X, -Y, -X.
        val axis = if (rotation % 2 == 0) 1 else 0
        val sign = if (rotation < 2) 1 else -1
        val east = -r[2].toDouble() + sign * r[axis]
        val north = -r[5].toDouble() + sign * r[axis + 3]
        return if (hypot(east, north) < 0.3) null else norm(Math.toDegrees(atan2(east, north)))
    }

    /** How far the camera looks above the horizon, in degrees. */
    fun pitchFromMatrix(r: FloatArray) = Math.toDegrees(asin((-r[8].toDouble()).coerceIn(-1.0, 1.0)))

    /** Calms the compass needle: an average over about [tauMs], going the short way around north. */
    class Smoother(private val tauMs: Double = 250.0) {
        private var x = 0.0
        private var y = 0.0
        private var last: Long? = null

        fun add(deg: Double, now: Long): Double {
            val a = last?.let { 1 - exp(-(now - it).coerceAtLeast(0) / tauMs) } ?: 1.0
            last = now
            x += a * (sin(Math.toRadians(deg)) - x)
            y += a * (cos(Math.toRadians(deg)) - y)
            return norm(Math.toDegrees(atan2(x, y)))
        }
    }

    /** [status] is Android's sensor accuracy (0 unreliable to 3 high), [errorDeg] the sensor's own estimate. */
    fun compassPoor(status: Int?, errorDeg: Double?) = (status != null && status <= 1) || (errorDeg != null && errorDeg > 30)

    // ---------- what is around us ----------

    enum class Kind { REPEATER, PERSON }

    /** A radio with a known position. [radiusM] is how far off it may be (0: precise). */
    data class Spot(val addr: String, val name: String, val kind: Kind, val at: CarMap.Geo, val radiusM: Double = 0.0, val lastHeard: Long = 0)

    data class Seen(val spot: Spot, val distM: Double, val bearing: Double) {
        /** We are inside the rounding of the position: the direction to it means nothing. */
        val vague get() = spot.radiusM > 0 && distM <= spot.radiusM
    }

    /** The size of the grid a shared position is rounded to (docs/protocol-spec.md, "Position precision"). */
    fun radiusOf(precision: Int?) = when (precision) { 1 -> 10_000.0; 2 -> 1_000.0; else -> 0.0 }

    fun see(me: CarMap.Geo, spot: Spot) = Seen(spot, SignalRules.metres(me, spot.at), bearing(me, spot.at))

    fun around(me: CarMap.Geo, spots: List<Spot>, repeaters: Boolean, people: Boolean, maxM: Double?): List<Seen> =
        spots.filter { if (it.kind == Kind.REPEATER) repeaters else people }.map { see(me, it) }
            .filter { maxM == null || it.distM <= maxM }.sortedBy { it.distM }

    /** Where a direction is across the screen, or null when it is outside what the camera sees. */
    fun screenX(bearing: Double, heading: Double, fovDeg: Double, width: Float): Float? {
        val d = diff(bearing, heading)
        if (abs(d) > fovDeg / 2 + 0.01) return null
        return (width / 2 + tan(Math.toRadians(d)) / tan(Math.toRadians(fovDeg / 2)) * width / 2).toFloat()
    }

    /**
     * The angle seen across the screen: the camera sensor's short and long side and focal length (mm), and width
     * divided by height of the view the picture fills (a tall view cuts off the sides, a wide one top and bottom).
     */
    fun horizontalFov(shortMm: Double, longMm: Double, focalMm: Double, viewAspect: Double): Double =
        Math.toDegrees(2 * atan((if (viewAspect <= 1) minOf(shortMm, longMm * viewAspect) else minOf(longMm, shortMm * viewAspect)) / (2 * focalMm)))

    // ---------- take a bearing ----------

    /** One sector of a sweep that was asked. [score] 0..100 is how strong it was; null: no answer. */
    data class Cell(val score: Int?, val down: Int? = null, val up: Int? = null)

    fun sector(heading: Double) = (norm(heading) / SECTOR_DEG).roundToInt() % SECTORS

    private fun off(sector: Int, heading: Double) = abs(diff(heading, sector * SECTOR_DEG))

    /**
     * Which way to turn: [Side.ON] means hold still, the sector faced is empty and we are near enough its middle.
     * Near a sector's edge it is the way to the middle, otherwise the way to the nearest empty sector.
     */
    fun turnTo(cells: List<Cell?>, heading: Double): Side {
        val here = sector(heading)
        if (cells[here] == null) return when {
            off(here, heading) <= ASK_WITHIN -> Side.ON
            diff(here * SECTOR_DEG, heading) > 0 -> Side.RIGHT
            else -> Side.LEFT
        }
        for (step in 1..SECTORS / 2) {
            if (cells[(here + step) % SECTORS] == null) return Side.RIGHT
            if (cells[(here - step + SECTORS) % SECTORS] == null) return Side.LEFT
        }
        return Side.ON
    }

    sealed class Estimate {
        data object NotEnough : Estimate()
        data object NoDirection : Estimate()
        data class Direction(val deg: Double, val half: Int) : Estimate()
    }

    const val MIN_MEASURED = 8
    private const val MIN_ANSWERED = 3

    /** The strongest way of a sweep: the average direction, weighted by how much stronger than the weakest. */
    fun estimate(cells: List<Cell?>): Estimate {
        val measured = cells.withIndex().filter { it.value != null }
        if (measured.size < MIN_MEASURED || measured.count { it.value!!.score != null } < MIN_ANSWERED) return Estimate.NotEnough
        val scores = measured.map { it.index to (it.value!!.score ?: 0) }
        val low = scores.minOf { it.second }
        if (scores.maxOf { it.second } - low < 15) return Estimate.NoDirection
        var x = 0.0
        var y = 0.0
        var sum = 0.0
        for ((i, s) in scores) {
            val w = (s - low).toDouble()
            val a = Math.toRadians(i * SECTOR_DEG)
            x += w * sin(a); y += w * cos(a); sum += w
        }
        val sharp = hypot(x, y) / sum
        if (sharp < 0.2) return Estimate.NoDirection
        val deg = norm((Math.toDegrees(atan2(x, y)) / 5).roundToInt() * 5.0)
        return Estimate.Direction(deg, if (sharp >= 0.35) 45 else 70)
    }

    /**
     * Collects the signal per sector while the person turns. The asking and its limits are the meter of antenna
     * aiming ([SignalRules.Meter]); a sector is filled only if the person still faced it when the answer (or the
     * silence) came.
     */
    class Sweep(val target: String, method: SignalRules.Method, val startedAt: Long) {
        private val meter = SignalRules.Meter(SignalRules.Kind.FOX, target, method, startedAt)
        private val filled = arrayOfNulls<Cell>(SECTORS)
        private var askedAt = 0L
        private var timeUp = false

        /** The sector a question is out for. */
        var pending: Int? = null; private set
        val cells: List<Cell?> get() = filled.toList()
        val measured get() = filled.count { it != null }
        val mute get() = meter.mute
        val error get() = meter.error
        /** Nothing more will be asked. */
        val over get() = timeUp || !meter.live || measured == SECTORS || (meter.asks >= MAX_ASKS && pending == null)

        fun estimate() = SightRules.estimate(cells)

        fun tick(now: Long, heading: Double?): SignalRules.Send? {
            if (now - startedAt >= SignalRules.LIMIT_MS) { timeUp = true; pending = null }
            if (over) return null
            if (pending == null) {
                if (heading == null) return null
                val s = sector(heading)
                if (filled[s] != null || off(s, heading) > ASK_WITHIN) return null
            }
            val misses = meter.misses
            val send = meter.tick(now)
            val asked = pending
            if (asked != null) {
                if (meter.misses > misses) close(Cell(null), heading)
                // The node never said it asked: that says nothing about the direction.
                else if (now - askedAt >= SignalRules.WAIT_MS) pending = null
            }
            if (send != null && heading != null) { pending = sector(heading); askedAt = now }
            return send
        }

        private fun close(cell: Cell, heading: Double?) {
            val s = pending ?: return
            pending = null
            if (heading != null && off(s, heading) <= KEEP_WITHIN) filled[s] = cell
        }

        fun onScanStarted(sent: Boolean, now: Long, radioSf: Int?) {
            meter.onScanStarted(sent, now, radioSf)
            if (!sent) pending = null
        }

        private fun answered(before: Int, heading: Double?) {
            val r = meter.reading ?: return
            if (meter.answers == before) return
            val down = SignalRules.nearPercent(r.down, r.rssi, meter.sf)
            val score = r.up?.let { (down + SignalRules.percent(it, meter.sf)) / 2 } ?: down
            close(Cell(score, r.down, r.up), heading)
        }

        fun onAnswer(addr: String, snr: Int, up: Int?, rssi: Int, now: Long, heading: Double?) {
            if (pending == null) return
            val before = meter.answers
            meter.onAnswer(addr, snr, up, rssi, now)
            answered(before, heading)
        }

        fun onTrace(path: List<Int>, out: List<Int>, back: List<Int>, now: Long, heading: Double?) {
            if (pending == null) return
            val before = meter.answers
            meter.onTrace(path, out, back, now)
            answered(before, heading)
        }

        fun onError(text: String) { meter.onError(text); pending = null }

        fun turnTo(heading: Double) = SightRules.turnTo(cells, heading)
    }

    // ---------- where it is ----------

    /** One saved bearing to a radio: where we stood and which way it was, [half] degrees to either side. */
    data class Bearing(val target: String, val name: String, val from: CarMap.Geo, val deg: Double, val half: Int, val at: Long)

    sealed class Cross {
        data object NeedTwo : Cross()
        /** All bearings were taken from about the same place. */
        data object SameSpot : Cross()
        data object Parallel : Cross()
        /** The lines would only meet behind one of the places. */
        data object NoMeet : Cross()
        data class Found(val at: CarMap.Geo, val radiusM: Double, val count: Int) : Cross()
    }

    private const val MIN_APART_M = 50.0
    private const val MIN_ANGLE = 15.0

    /** Where the bearings meet (least squares on a flat map around the first place) and how far off that may be. */
    fun cross(list: List<Bearing>): Cross {
        if (list.size < 2) return Cross.NeedTwo
        val origin = list[0].from
        val perLat = CarMap.METRES_PER_DEGREE_LAT
        val perLon = 111_320.0 * cos(Math.toRadians(origin.lat))
        val pos = list.map { (it.from.lon - origin.lon) * perLon to (it.from.lat - origin.lat) * perLat }
        if (list.indices.all { i -> list.indices.all { j -> hypot(pos[i].first - pos[j].first, pos[i].second - pos[j].second) < MIN_APART_M } }) return Cross.SameSpot
        val angles = list.map { Math.toRadians(it.deg) }
        if (angles.all { a -> angles.all { b -> abs(sin(a - b)) < sin(Math.toRadians(MIN_ANGLE)) } }) return Cross.Parallel

        /** x, y and the covariance's largest spread for the weights given, or null. */
        fun solve(weight: (Int) -> Double): Triple<Double, Double, Double>? {
            var a = 0.0; var b = 0.0; var d = 0.0; var u = 0.0; var v = 0.0
            for (i in list.indices) {
                val nx = cos(angles[i]); val ny = -sin(angles[i])
                val w = weight(i)
                val c = nx * pos[i].first + ny * pos[i].second
                a += w * nx * nx; b += w * nx * ny; d += w * ny * ny
                u += w * nx * c; v += w * ny * c
            }
            val det = a * d - b * b
            if (det <= 1e-18) return null
            val x = (d * u - b * v) / det
            val y = (a * v - b * u) / det
            val small = (a + d) / 2 - sqrt((a - d) * (a - d) / 4 + b * b)
            return Triple(x, y, 1 / sqrt(small.coerceAtLeast(1e-18)))
        }
        fun ahead(x: Double, y: Double) = list.indices.all { i -> (x - pos[i].first) * sin(angles[i]) + (y - pos[i].second) * cos(angles[i]) > 10 }

        val first = solve { 1.0 } ?: return Cross.Parallel
        if (!ahead(first.first, first.second)) return Cross.NoMeet
        // Each bearing is as rough sideways as its angle makes it at that distance.
        val side = list.indices.map { i ->
            maxOf(MIN_APART_M, hypot(first.first - pos[i].first, first.second - pos[i].second) * sin(Math.toRadians(list[i].half.toDouble())))
        }
        val best = solve { 1 / (side[it] * side[it]) } ?: return Cross.Parallel
        if (!ahead(best.first, best.second)) return Cross.NoMeet
        return Cross.Found(CarMap.Geo(origin.lat + best.second / perLat, origin.lon + best.first / perLon), best.third, list.size)
    }

    /** The place [m] metres from [from] towards [deg]: the far end of a bearing line on the map. */
    fun along(from: CarMap.Geo, deg: Double, m: Double) = CarMap.Geo(
        from.lat + m * cos(Math.toRadians(deg)) / CarMap.METRES_PER_DEGREE_LAT,
        from.lon + m * sin(Math.toRadians(deg)) / (111_320.0 * cos(Math.toRadians(from.lat))),
    )

    /** The saved bearings as the text kept on the phone. */
    fun savedJson(list: List<Bearing>): String = JSONArray().apply {
        for (b in list) put(JSONObject().put("target", b.target).put("name", b.name).put("lat", b.from.lat).put("lon", b.from.lon)
            .put("deg", b.deg).put("half", b.half).put("at", b.at))
    }.toString()

    fun parseSaved(text: String): List<Bearing> = runCatching {
        val all = JSONArray(text)
        (0 until all.length()).map { i ->
            val b = all.getJSONObject(i)
            Bearing(b.getString("target"), b.getString("name"), CarMap.Geo(b.getDouble("lat"), b.getDouble("lon")), b.getDouble("deg"), b.getInt("half"), b.getLong("at"))
        }
    }.getOrDefault(emptyList())
}
