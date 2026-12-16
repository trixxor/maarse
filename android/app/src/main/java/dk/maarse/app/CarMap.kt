package dk.maarse.app

import kotlin.math.PI
import kotlin.math.atan
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.ln
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlin.math.tan

/** The arithmetic of the car map: plain code, so it can be tested without a car. */
object CarMap {
    const val METRES_PER_DEGREE_LAT = 110_570.0
    private const val METRES_PER_DEGREE_LON = 111_320.0

    /** Zoom limits, in metres per pixel. */
    const val CLOSEST = 0.5
    const val FARTHEST = 600.0

    /** A neighbour heard longer ago than this says nothing about where we are now. */
    private const val RECENT_S = 900L

    data class Geo(val lat: Double, val lon: Double)

    /** Something on the map that can be tapped. */
    data class Point(val id: String, val name: String, val at: Geo)

    /** A coverage cell (a hexagon) and the best signal heard in it. */
    data class Cell(val centre: Geo, val snr: Int)

    enum class Quality { STRONG, MEDIUM, WEAK, SILENT }

    /** The signal of a place where we asked and nothing answered. */
    const val SILENT = Int.MIN_VALUE

    private fun metresPerDegreeLon(lat: Double) = METRES_PER_DEGREE_LON * cos(Math.toRadians(lat))

    private const val EARTH_RADIUS = 6_378_137.0

    private fun mercatorY(lat: Double) = EARTH_RADIUS * ln(tan(PI / 4 + Math.toRadians(lat) / 2))

    /**
     * What is on screen: the place in the middle (pixel [centerX], [centerY]) and the zoom. North is up. The
     * projection is the map tiles' own (Web Mercator), so what is drawn on top lies on the roads.
     */
    data class View(val center: Geo, val metresPerPixel: Double, val centerX: Float, val centerY: Float) {
        /** Screen pixels per projected metre: the projection stretches the ground by 1/cos(latitude). */
        private val scale get() = cos(Math.toRadians(center.lat)) / metresPerPixel

        fun x(lon: Double) = (centerX + Math.toRadians(lon - center.lon) * EARTH_RADIUS * scale).toFloat()
        fun y(lat: Double) = (centerY - (mercatorY(lat) - mercatorY(center.lat)) * scale).toFloat()

        /** The view after a drag; the distances are previous minus current finger position, as Android gives them. */
        fun panned(distanceX: Float, distanceY: Float): View {
            val y = mercatorY(center.lat) - distanceY / scale
            return copy(center = Geo(
                Math.toDegrees(2 * atan(exp(y / EARTH_RADIUS)) - PI / 2),
                center.lon + Math.toDegrees(distanceX / scale / EARTH_RADIUS),
            ))
        }

        /** A factor above 1 zooms in. */
        fun zoomed(factor: Float) =
            if (factor <= 0f) this else copy(metresPerPixel = (metresPerPixel / factor).coerceIn(CLOSEST, FARTHEST))
    }

    /** The longest round distance that is at most [maxPixels] wide. */
    fun scaleMetres(metresPerPixel: Double, maxPixels: Float): Int =
        listOf(200_000, 100_000, 50_000, 20_000, 10_000, 5000, 2000, 1000, 500, 200, 100, 50, 20)
            .firstOrNull { it / metresPerPixel <= maxPixels } ?: 20

    /**
     * Coverage spots gathered into hexagons with a corner radius of [radiusM] metres. The grid depends only on the
     * spot's own place, so cells do not move when the car does.
     */
    fun cells(spots: List<History.Spot>, radiusM: Double): List<Cell> {
        val best = HashMap<Triple<Int, Int, Int>, Int>()
        for (s in spots) {
            val lat = s.latE6 / 1e6
            val band = floor(lat).toInt()
            val x = s.lonE6 / 1e6 * metresPerDegreeLon(band + 0.5)
            val y = lat * METRES_PER_DEGREE_LAT
            val key = hexAt(x, y, radiusM).let { Triple(band, it.first, it.second) }
            best[key] = maxOf(best[key] ?: Int.MIN_VALUE, s.snr)
        }
        return best.map { (key, snr) -> Cell(cellCentre(key, radiusM), snr) }
    }

    /** The middle of the hexagon that [cellKey] names. */
    fun cellCentre(key: Triple<Int, Int, Int>, radiusM: Double): Geo {
        val (band, q, r) = key
        val x = radiusM * sqrt(3.0) * (q + r / 2.0)
        val y = radiusM * 1.5 * r
        return Geo(y / METRES_PER_DEGREE_LAT, x / metresPerDegreeLon(band + 0.5))
    }

    /** The hexagon with a corner radius of [radiusM] metres that holds a place: the same grid as [cells]. */
    fun cellKey(at: Geo, radiusM: Double): Triple<Int, Int, Int> {
        val band = floor(at.lat).toInt()
        val (q, r) = hexAt(at.lon * metresPerDegreeLon(band + 0.5), at.lat * METRES_PER_DEGREE_LAT, radiusM)
        return Triple(band, q, r)
    }

    /** The axial coordinates of the (pointed-top) hexagon that holds a place given in metres. */
    private fun hexAt(x: Double, y: Double, radius: Double): Pair<Int, Int> {
        val q = (sqrt(3.0) / 3 * x - y / 3) / radius
        val r = 2.0 / 3 * y / radius
        var rq = q.roundToInt()
        var rr = r.roundToInt()
        val rs = (-q - r).roundToInt()
        val dq = kotlin.math.abs(rq - q)
        val dr = kotlin.math.abs(rr - r)
        val ds = kotlin.math.abs(rs - (-q - r))
        if (dq > dr && dq > ds) rq = -rr - rs else if (dr > ds) rr = -rq - rs
        return rq to rr
    }

    /**
     * The corner radius of a coverage cell for this zoom: about [px] pixels on screen, but one of a few fixed sizes, so
     * the cells do not shift and regroup at every step of a pinch. Never smaller than a measurement field.
     */
    fun cellRadius(metresPerPixel: Double, px: Float): Double =
        listOf(WarDrive.FIELD_RADIUS_M, 800.0, 1600.0, 3200.0, 6400.0).firstOrNull { it >= metresPerPixel * px } ?: 6400.0

    /** The same limits as the coverage dots on the phone's map. */
    fun quality(snr: Int) = if (snr == SILENT) Quality.SILENT else if (snr >= 0) Quality.STRONG else if (snr >= -10) Quality.MEDIUM else Quality.WEAK

    /**
     * The strongest neighbour heard over the radio recently. An entry without a signal strength (RSSI 0) did not
     * come from a radio measurement, for example an internet link.
     */
    fun strongest(neighbours: List<Neighbor>): Neighbor? =
        neighbours.filter { it.rssi != 0 && it.ageS <= RECENT_S }.maxByOrNull { it.snr }

    /**
     * Saved coverage spots are only believable when the radio itself is the node: a phone node cannot tell an
     * internet link from a radio one, so its spots would show coverage where there is none.
     */
    fun coverageTrusted(mode: Mode) = mode == Mode.BLE

    /**
     * War driving needs a radio that goes where we go: the radio as the node, or the phone node with its radio as
     * modem. In the second case only answers to scans count, as scans travel by radio only, while the neighbour list
     * mixes in what is heard over the internet.
     */
    fun warDriving(mode: Mode, modem: Boolean) = coverageTrusted(mode) || (mode == Mode.PHONE && modem)

    /** The point closest to a tap, if one is within [reach] pixels. */
    fun hit(points: List<Point>, view: View, x: Float, y: Float, reach: Float): Point? =
        points.map { it to hypot(view.x(it.at.lon) - x, view.y(it.at.lat) - y) }
            .filter { it.second <= reach }.minByOrNull { it.second }?.first
}
