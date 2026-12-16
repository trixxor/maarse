package dk.maarse.app

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject
import java.time.LocalDate
import java.time.ZoneOffset
import java.util.Locale
import java.util.concurrent.Executors
import kotlin.math.ceil
import kotlin.math.floor

/**
 * The shared map: everybody's published measurements, fetched from the war driving server as fields. An optional
 * layer under one's own fields, off until switched on. The PC web client has the same rules (covSharedCells in
 * maarse-client/index.html).
 */
object SharedMap {
    /** One field of the server. Without [snr] nothing was heard there; [last] is the day of its latest point. */
    data class Field(val at: CarMap.Geo, val snr: Int?, val node: String?, val last: Long)

    /** The fields of the latest answer and their size. */
    data class Answer(val radiusM: Double = 0.0, val fields: List<Field> = emptyList())

    val answer = MutableStateFlow(Answer())

    /** Switched on by the person; kept on the phone. */
    val on = MutableStateFlow(false)

    fun load(context: Context) {
        on.value = context.getSharedPreferences("map", Context.MODE_PRIVATE).getBoolean("shared", false)
    }

    fun set(context: Context, value: Boolean) {
        on.value = value
        context.getSharedPreferences("map", Context.MODE_PRIVATE).edit().putBoolean("shared", value).apply()
    }

    /** The server's field size to ask for when one's own fields are [ownRadiusM]. */
    fun radius(ownRadiusM: Double): Int = if (ownRadiusM <= 800) 250 else 5000

    /** The view widened to whole steps, so a small move asks for nothing new: "west,south,east,north". */
    fun area(south: Double, west: Double, north: Double, east: Double, radiusM: Int): String {
        val step = if (radiusM == 250) 0.1 else 1.0
        fun lo(v: Double) = floor(v / step) * step
        fun hi(v: Double) = ceil(v / step) * step
        return String.format(Locale.ROOT, "%.2f,%.2f,%.2f,%.2f", lo(west), lo(south), hi(east), hi(north))
    }

    /** The server's answer to "cells"; a field that cannot be read is left out. */
    fun parse(body: String): List<Field> {
        val cells = JSONObject(body).getJSONArray("cells")
        return (0 until cells.length()).mapNotNull { i ->
            runCatching {
                val c = cells.getJSONObject(i)
                val snr = if (c.isNull("snr")) null else c.getInt("snr")
                val heard = c.optJSONArray("heard")
                val best = heard?.let { h -> (0 until h.length()).map { h.getJSONObject(it) }.firstOrNull { it.getInt("snr") == snr }?.getString("node") }
                val node = best ?: c.optJSONArray("nodes")?.optString(0)?.takeIf { it.isNotEmpty() }
                val last = runCatching { LocalDate.parse(c.getString("last")).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }.getOrDefault(0L)
                Field(CarMap.Geo(c.getDouble("lat"), c.getDouble("lon")), snr, node.takeIf { snr != null }, last)
            }.getOrNull()
        }
    }

    /** How a field is painted in [layer]; null leaves it empty. */
    fun fill(field: Field, layer: Coverage.Layer, now: Long): Coverage.Cell? {
        if (layer == Coverage.Layer.AGE) {
            val days = (now - field.last) / 86_400_000.0
            return Coverage.Cell(field.at, if (days < 1) Coverage.Fill.TODAY else if (days < 7) Coverage.Fill.WEEK else if (days < 30) Coverage.Fill.MONTH else Coverage.Fill.OLD)
        }
        // The server does not say how the repeaters heard the sender.
        if (layer == Coverage.Layer.UP) return null
        val snr = field.snr ?: return Coverage.Cell(field.at, Coverage.Fill.NONE)
        return when (layer) {
            Coverage.Layer.BEST -> Coverage.Cell(field.at, Coverage.signal(snr))
            Coverage.Layer.REPEATER -> field.node?.let { Coverage.Cell(field.at, Coverage.Fill.NODE, it) }
            else -> null
        }
    }

    private val worker by lazy { Executors.newSingleThreadExecutor() }
    private const val AGAIN_MS = 300_000L
    private const val AFTER_FAILURE_MS = 30_000L

    @Volatile private var busy = false
    @Volatile private var asked = ""
    @Volatile private var notBefore = 0L

    /** Asks the server for the view when it, or the field size, has changed, and again after five minutes. */
    fun want(context: Context, south: Double, west: Double, north: Double, east: Double, ownRadiusM: Double) {
        val radiusM = radius(ownRadiusM)
        val server = WarSync.server(context)
        val path = "cells?bbox=${area(south, west, north, east, radiusM)}&radius=$radiusM"
        val key = "$server $path"
        if (busy || (key == asked && System.currentTimeMillis() < notBefore)) return
        busy = true
        worker.execute {
            val fields = runCatching {
                val (status, body) = WarHttp(server).call("GET", path, null, null)
                check(status == 200)
                parse(body)
            }.getOrNull()
            if (fields != null) answer.value = Answer(radiusM.toDouble(), fields)
            asked = key
            notBefore = System.currentTimeMillis() + if (fields != null) AGAIN_MS else AFTER_FAILURE_MS
            busy = false
        }
    }
}
