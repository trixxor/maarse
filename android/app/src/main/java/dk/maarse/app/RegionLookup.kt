package dk.maarse.app

import android.content.Context
import org.json.JSONObject
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * Which Danish region a place is in, looked up on the device (the place is never sent anywhere).
 * Data: assets/regions/regions-dk.json, the same file as the web client (maarse-client/regions-dk.json; source
 * Natural Earth, public domain; see tools/make_regions_dk.py). Same algorithm as `regionOfPlace` in the web client:
 * point in polygon; a point outside every border takes the region of the nearest border within 3 km; else nothing.
 * Names: hovedstaden, sjaelland, syddanmark, midtjylland, nordjylland.
 */
object RegionLookup {
    /** Region name to its polygons; a polygon is a list of (lon, lat) corners (the ring is closed implicitly). */
    class Data(val regions: Map<String, List<List<Pair<Double, Double>>>>)

    private var cached: Data? = null

    fun parse(json: String): Data {
        val r = JSONObject(json).getJSONObject("regions")
        return Data(r.keys().asSequence().sorted().associateWith { name ->
            val polys = r.getJSONArray(name)
            (0 until polys.length()).map { i ->
                val ring = polys.getJSONArray(i)
                (0 until ring.length()).map { j -> ring.getJSONArray(j).let { it.getDouble(0) to it.getDouble(1) } }
            }
        })
    }

    fun load(context: Context): Data? = cached ?: runCatching {
        parse(context.assets.open("regions/regions-dk.json").bufferedReader().use { it.readText() })
    }.getOrNull()?.also { cached = it }

    fun regionOf(lat: Double, lon: Double, data: Data): String? {
        if (!lat.isFinite() || !lon.isFinite()) return null
        val k = cos(lat * PI / 180)
        var best: String? = null
        var bestD = Double.MAX_VALUE
        for ((name, polys) in data.regions) for (ring in polys) {
            var inside = false
            var j = ring.size - 1
            for (i in ring.indices) {
                val (xi, yi) = ring[i]; val (xj, yj) = ring[j]
                if ((yi > lat) != (yj > lat) && lon < (xj - xi) * (lat - yi) / (yj - yi) + xi) inside = !inside
                val ax = (xj - lon) * k; val ay = yj - lat; val bx = (xi - lon) * k; val by = yi - lat
                val dx = bx - ax; val dy = by - ay; val l2 = dx * dx + dy * dy
                val t = if (l2 > 0) max(0.0, min(1.0, -(ax * dx + ay * dy) / l2)) else 0.0
                val d = hypot(ax + t * dx, ay + t * dy) * 111.32
                if (d < bestD) { bestD = d; best = name }
                j = i
            }
            if (inside) return name
        }
        return if (bestD <= 3.0) best else null
    }

    fun regionOf(context: Context, lat: Double, lon: Double): String? = load(context)?.let { regionOf(lat, lon, it) }
}
