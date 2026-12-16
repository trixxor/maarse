package dk.maarse.app

import kotlin.math.cos
import kotlin.math.sin

/**
 * Where to draw the car between two positions: it carries on at the last speed and direction, and a new fix is
 * eased in over a second instead of making the map jump. Plain code; all times are milliseconds on one clock.
 */
class CarGlide {
    private var at: CarMap.Geo? = null
    private var since = 0L
    private var north = 0.0
    private var east = 0.0
    private var horizon = 0L
    /** How far the drawn car was from the new fix when it arrived, in degrees. */
    private var offLat = 0.0
    private var offLon = 0.0

    /** A new position. Speed (m/s) and bearing are null when the source gives none: they are then worked out. */
    fun fix(here: CarMap.Geo, speed: Float?, bearing: Float?, now: Long) {
        val last = at
        // The same position again is no news, except that the car has stopped.
        if (last == here) {
            if (speed != null && speed < MOVING) { north = 0.0; east = 0.0 }
            return
        }
        val shown = show(now)
        val dt = now - since
        if (speed != null && bearing != null) {
            north = speed * cos(Math.toRadians(bearing.toDouble()))
            east = speed * sin(Math.toRadians(bearing.toDouble()))
        } else if (speed == null && last != null && dt in 500..MAX_AHEAD_MS * 2) {
            north = (here.lat - last.lat) * CarMap.METRES_PER_DEGREE_LAT / (dt / 1000.0)
            east = (here.lon - last.lon) * metresPerLon(here.lat) / (dt / 1000.0)
        } else {
            north = 0.0
            east = 0.0
        }
        // Standing still, or a speed no car has: stay where the fix is.
        val v = kotlin.math.hypot(north, east)
        if (v < MOVING || v > 100.0) { north = 0.0; east = 0.0 }
        horizon = if (last == null) MIN_AHEAD_MS else (dt * 3 / 2).coerceIn(MIN_AHEAD_MS, MAX_AHEAD_MS)
        val jump = shown != null && Drive.km(shown, here) * 1000 > SNAP_M
        offLat = if (shown == null || jump) 0.0 else shown.lat - here.lat
        offLon = if (shown == null || jump) 0.0 else shown.lon - here.lon
        at = here
        since = now
    }

    /** The place to draw at [now]; null before the first position. */
    fun show(now: Long): CarMap.Geo? {
        val p = at ?: return null
        val t = (now - since).coerceIn(0, horizon) / 1000.0
        val rest = 1.0 - ((now - since) / EASE_MS.toDouble()).coerceIn(0.0, 1.0)
        return CarMap.Geo(
            p.lat + north * t / CarMap.METRES_PER_DEGREE_LAT + offLat * rest,
            p.lon + east * t / metresPerLon(p.lat) + offLon * rest,
        )
    }

    /** Is there anything left to animate? Not when standing still or when no position has come for a while. */
    fun moving(now: Long): Boolean = at != null && (now - since < EASE_MS && (offLat != 0.0 || offLon != 0.0) || (north != 0.0 || east != 0.0) && now - since < horizon)

    private fun metresPerLon(lat: Double) = 111_320.0 * cos(Math.toRadians(lat))

    private companion object {
        const val MOVING = 1.0
        const val EASE_MS = 1000L
        const val MIN_AHEAD_MS = 2500L
        const val MAX_AHEAD_MS = 7500L
        const val SNAP_M = 300.0
    }
}
