package dk.maarse.app

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.sqrt

/** The decisions behind driving with Må:rse: plain code, so it can be tested without a car. */
object Drive {
    private const val EARTH_KM = 6371.0

    /** Repeaters this far to either side of the direction of travel are still ahead. */
    private const val AHEAD_DEGREES = 60.0

    /** Closer than this a repeater is not "next" any more: we are there. */
    private const val ARRIVED_KM = 0.3

    /** War driving puts a signal where we are now: an older measurement was made somewhere else. */
    const val FRESH_S = 15L

    /** The same for a phone position: older than this and it is not where the signal was heard. */
    const val FRESH_POSITION_S = 10L

    fun km(a: CarMap.Geo, b: CarMap.Geo): Double {
        val dLat = Math.toRadians(b.lat - a.lat)
        val dLon = Math.toRadians(b.lon - a.lon)
        val h = sin(dLat / 2).let { it * it } + cos(Math.toRadians(a.lat)) * cos(Math.toRadians(b.lat)) * sin(dLon / 2).let { it * it }
        return 2 * EARTH_KM * asin(sqrt(h))
    }

    /** The direction from [a] to [b] in degrees from north, 0 to 360. */
    fun bearing(a: CarMap.Geo, b: CarMap.Geo): Double {
        val la = Math.toRadians(a.lat)
        val lb = Math.toRadians(b.lat)
        val dLon = Math.toRadians(b.lon - a.lon)
        val degrees = Math.toDegrees(atan2(sin(dLon) * cos(lb), cos(la) * sin(lb) - sin(la) * cos(lb) * cos(dLon)))
        return (degrees + 360) % 360
    }

    data class Ahead(val point: CarMap.Point, val km: Double)

    /** The nearest repeater in the direction of travel; null without a direction. */
    fun ahead(car: CarMap.Geo, heading: Float?, repeaters: List<CarMap.Point>): Ahead? {
        if (heading == null) return null
        return repeaters.map { Ahead(it, km(car, it.at)) }
            .filter { it.km > ARRIVED_KM && abs((bearing(car, it.point.at) - heading + 540) % 360 - 180) <= AHEAD_DEGREES }
            .minByOrNull { it.km }
    }

    /**
     * What coverage mapping records now: the strongest neighbour with a radio measurement from the last [windowS]
     * seconds that is new since the last call. [seen] remembers how many packets each had been heard with.
     */
    fun record(neighbours: List<Neighbor>, seen: MutableMap<String, Int>, windowS: Long): Neighbor? {
        val fresh = neighbours.filter { it.rssi != 0 && it.ageS <= windowS && seen[it.prefix] != it.count }
        fresh.forEach { seen[it.prefix] = it.count }
        return fresh.maxByOrNull { it.snr }
    }

    /** A trip's points as a table that any spreadsheet reads. */
    fun report(points: List<WarDrive.Point>, utc: TimeZone = TimeZone.getDefault()): String {
        val time = SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.ROOT).apply { timeZone = utc }
        return "time,latitude,longitude,snr_db,quality,rssi_dbm,node,snr_up_db\n" + points.joinToString("") { p ->
            val quality = p.snr?.let { CarMap.quality(it).name.lowercase(Locale.ROOT) } ?: "silent"
            "%s,%.6f,%.6f,%s,%s,%s,%s,%s\n".format(Locale.ROOT, time.format(Date(p.t)), p.lat, p.lon, p.snr ?: "",
                quality, p.rssi ?: "", p.node ?: "", p.snrUp ?: "")
        }
    }

    /** The emergency message; short enough for one radio message. */
    fun emergencyText(at: CarMap.Geo?): String =
        if (at == null) tr("EMERGENCY! My position is not known.")
        else tr("EMERGENCY! My position: {0}", "%.5f, %.5f".format(Locale.ROOT, at.lat, at.lon))
}
