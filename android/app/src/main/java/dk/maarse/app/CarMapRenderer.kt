package dk.maarse.app

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.sin

/**
 * Draws Må:rse's own layer of the car map in its own colours: coverage cells, repeaters, the car, a legend and
 * a scale bar, over map tiles or, without them, over a plain grid.
 */
object CarMapRenderer {
    class Repeater(val point: CarMap.Point, val heard: Boolean)

    data class Scene(
        val repeaters: List<Repeater>,
        val spots: List<History.Spot>,
        val car: CarMap.Geo?,
        /** Direction of travel in degrees from north, or null when not known. */
        val bearing: Float?,
        val selected: String?,
        /** A line under the legend, for example why there is no coverage; empty for none. */
        val note: String,
        /** Map tiles are under this drawing: no ground and no grid, but their credit line. */
        val credit: String = "",
        /** What the radio and the node report, a few short lines. */
        val status: List<String> = emptyList(),
        /** The route driven this trip. */
        val trail: List<CarMap.Geo> = emptyList(),
        /** Everybody's fields from the server; empty when the shared map is off. */
        val shared: List<SharedMap.Field> = emptyList(),
        /** The size of the fields in [shared]. */
        val sharedRadius: Double = 0.0,
    )

    private class Colours(
        val ground: Int, val grid: Int, val ink: Int, val muted: Int, val box: Int,
        val strong: Int, val medium: Int, val weak: Int, val silent: Int,
    )

    private val NIGHT = Colours(
        Color.rgb(15, 37, 44), Color.rgb(27, 57, 66), Color.rgb(234, 246, 243), Color.rgb(143, 178, 178), Color.argb(230, 12, 29, 34),
        Color.rgb(79, 224, 216), Color.rgb(47, 179, 176), Color.rgb(162, 92, 255), Color.rgb(110, 132, 138),
    )
    private val DAY = Colours(
        Color.rgb(226, 233, 231), Color.rgb(200, 212, 210), Color.rgb(16, 39, 43), Color.rgb(75, 98, 102), Color.argb(235, 242, 246, 245),
        Color.rgb(0, 128, 122), Color.rgb(64, 168, 162), Color.rgb(124, 58, 214), Color.rgb(120, 134, 136),
    )

    private var cellsOf: Triple<List<History.Spot>, Double, List<CarMap.Cell>>? = null

    /** The radius of a coverage cell on screen, in density-independent pixels. */
    private const val CELL_DP = 14f

    fun draw(canvas: Canvas, view: CarMap.View, scene: Scene, area: RectF, dark: Boolean, density: Float) {
        val c = if (dark) NIGHT else DAY
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        val width = canvas.width.toFloat()
        val height = canvas.height.toFloat()
        fun dp(v: Float) = v * density
        fun text(s: String, x: Float, y: Float, size: Float, colour: Int, bold: Boolean = false, halo: Boolean = false) {
            paint.textSize = dp(size)
            paint.typeface = if (bold) Typeface.create("sans-serif-condensed", Typeface.BOLD) else Typeface.create("sans-serif-condensed", Typeface.NORMAL)
            if (halo) {
                paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(4f); paint.color = c.ground
                canvas.drawText(s, x, y, paint)
            }
            paint.style = Paint.Style.FILL; paint.color = colour
            canvas.drawText(s, x, y, paint)
        }
        fun box(l: Float, t: Float, r: Float, b: Float) {
            paint.style = Paint.Style.FILL; paint.color = c.box
            canvas.drawRoundRect(l, t, r, b, dp(12f), dp(12f), paint)
        }

        val step = CarMap.scaleMetres(view.metresPerPixel, dp(140f))
        val stepPx = (step / view.metresPerPixel).toFloat()
        if (scene.credit.isEmpty()) {
            canvas.drawColor(c.ground)
            // The grid: one square is as wide as the scale bar.
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(1f); paint.color = c.grid
            fun first(origin: Float) = origin - floor(origin / stepPx) * stepPx
            var x = first(view.x(floor(view.center.lon)))
            while (x < width) { canvas.drawLine(x, 0f, x, height, paint); x += stepPx }
            var y = first(view.y(floor(view.center.lat)))
            while (y < height) { canvas.drawLine(0f, y, width, y, paint); y += stepPx }
        }

        // The route driven: a line under the cells, so the cells stay readable.
        if (scene.trail.size >= 2) {
            val line = Path()
            scene.trail.forEachIndexed { i, g -> if (i == 0) line.moveTo(view.x(g.lon), view.y(g.lat)) else line.lineTo(view.x(g.lon), view.y(g.lat)) }
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(7f); paint.color = c.ground; paint.alpha = 200
            paint.strokeJoin = Paint.Join.ROUND; paint.strokeCap = Paint.Cap.ROUND
            canvas.drawPath(line, paint)
            paint.strokeWidth = dp(3.5f); paint.color = c.strong; paint.alpha = 255
            canvas.drawPath(line, paint)
        }

        // The shared map: everybody's published fields, under our own and painted more faintly.
        val sharedPx = (scene.sharedRadius / view.metresPerPixel).toFloat()
        if (sharedPx >= 1f) for (field in scene.shared) {
            val cx = view.x(field.at.lon)
            val cy = view.y(field.at.lat)
            if (cx < -sharedPx || cx > width + sharedPx || cy < -sharedPx || cy > height + sharedPx) continue
            val hex = Path()
            for (i in 0 until 6) {
                val a = PI / 3 * i + PI / 6
                val px = cx + (sharedPx * 0.94f * cos(a)).toFloat()
                val py = cy + (sharedPx * 0.94f * sin(a)).toFloat()
                if (i == 0) hex.moveTo(px, py) else hex.lineTo(px, py)
            }
            hex.close()
            paint.style = Paint.Style.FILL
            paint.color = when (CarMap.quality(field.snr ?: CarMap.SILENT)) {
                CarMap.Quality.STRONG -> c.strong
                CarMap.Quality.MEDIUM -> c.medium
                CarMap.Quality.WEAK -> c.weak
                CarMap.Quality.SILENT -> c.silent
            }
            paint.alpha = 80
            canvas.drawPath(hex, paint)
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(1f); paint.alpha = 180
            canvas.drawPath(hex, paint)
        }

        // Coverage cells.
        val radiusM = CarMap.cellRadius(view.metresPerPixel, dp(CELL_DP))
        val radiusPx = (radiusM / view.metresPerPixel).toFloat()
        if (cellsOf?.first !== scene.spots || cellsOf?.second != radiusM) cellsOf = Triple(scene.spots, radiusM, CarMap.cells(scene.spots, radiusM))
        for (cell in cellsOf!!.third) {
            val cx = view.x(cell.centre.lon)
            val cy = view.y(cell.centre.lat)
            if (cx < -radiusPx || cx > width + radiusPx || cy < -radiusPx || cy > height + radiusPx) continue
            val hex = Path()
            for (i in 0 until 6) {
                val a = PI / 3 * i + PI / 6
                val px = cx + (radiusPx * 0.94f * cos(a)).toFloat()
                val py = cy + (radiusPx * 0.94f * sin(a)).toFloat()
                if (i == 0) hex.moveTo(px, py) else hex.lineTo(px, py)
            }
            hex.close()
            paint.style = Paint.Style.FILL
            // Strong cells are solid and medium ones faint: the two colours alone are too much alike. Grey is a
            // field where we asked and nothing answered.
            val (colour, alpha) = when (CarMap.quality(cell.snr)) {
                CarMap.Quality.STRONG -> c.strong to 105
                CarMap.Quality.MEDIUM -> c.medium to 55
                CarMap.Quality.WEAK -> c.weak to 95
                CarMap.Quality.SILENT -> c.silent to 110
            }
            paint.color = colour
            paint.alpha = alpha
            canvas.drawPath(hex, paint)
            // A thin edge keeps each cell visible although the fill is see-through.
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(1f); paint.alpha = 210
            canvas.drawPath(hex, paint)
        }

        // Repeaters; the ones the radio hears now are lit.
        for (r in scene.repeaters) {
            val px = view.x(r.point.at.lon)
            val py = view.y(r.point.at.lat)
            if (px < -dp(100f) || px > width + dp(100f) || py < -dp(40f) || py > height + dp(40f)) continue
            paint.style = Paint.Style.FILL; paint.color = c.ground
            canvas.drawCircle(px, py, dp(10f), paint)
            paint.color = if (r.heard) c.strong else c.silent
            canvas.drawCircle(px, py, dp(7f), paint)
            if (r.point.id == scene.selected) {
                paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(2.5f); paint.color = c.strong
                canvas.drawCircle(px, py, dp(16f), paint)
            }
            var label = r.point.name
            if (r.point.id == scene.selected && scene.car != null) {
                val km = History.distanceM(scene.car.lat, scene.car.lon, r.point.at.lat, r.point.at.lon) / 1000
                label += " · " + "%.1f km".format(km)
            }
            text(label, px + dp(14f), py + dp(5f), 15f, c.ink, bold = true, halo = true)
        }

        // The car.
        scene.car?.let { at ->
            val px = view.x(at.lon)
            val py = view.y(at.lat)
            paint.style = Paint.Style.FILL; paint.color = c.strong; paint.alpha = 45
            canvas.drawCircle(px, py, dp(22f), paint)
            paint.color = c.ink
            if (scene.bearing == null) canvas.drawCircle(px, py, dp(8f), paint)
            else {
                canvas.save()
                canvas.rotate(scene.bearing, px, py)
                val arrow = Path().apply {
                    moveTo(px, py - dp(14f)); lineTo(px + dp(9f), py + dp(11f)); lineTo(px, py + dp(6f)); lineTo(px - dp(9f), py + dp(11f)); close()
                }
                canvas.drawPath(arrow, paint)
                canvas.restore()
            }
        }

        // One bar along the bottom: scale, legend, what the radio and the node report, and the map's credit.
        val left = area.left + dp(8f)
        val right = area.right - dp(8f)
        val bottom = area.bottom - dp(8f)
        val top = bottom - dp(32f)
        val base = bottom - dp(11f)
        val gap = dp(14f)
        box(left, top, right, bottom)
        fun width(s: String, size: Float): Float { paint.textSize = dp(size); paint.typeface = Typeface.create("sans-serif-condensed", Typeface.NORMAL); return paint.measureText(s) }

        // The scale: a bar as long as the distance written beside it.
        var at = left + dp(10f)
        paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(2f); paint.color = c.ink
        canvas.drawLine(at, base, at + stepPx, base, paint)
        canvas.drawLine(at, base - dp(5f), at, base + dp(1f), paint)
        canvas.drawLine(at + stepPx, base - dp(5f), at + stepPx, base + dp(1f), paint)
        val scaleText = if (step >= 1000) "${step / 1000} km" else "$step m"
        at += stepPx + dp(6f)
        text(scaleText, at, base, 13f, c.ink)
        at += width(scaleText, 13f) + gap

        for ((colour, name) in listOf(c.strong to tr("Strong"), c.medium to tr("Medium"), c.weak to tr("Weak"), c.silent to tr("No coverage"))) {
            paint.style = Paint.Style.FILL; paint.color = colour
            if (colour == c.medium) paint.alpha = 115
            canvas.drawRoundRect(at, base - dp(11f), at + dp(11f), base, dp(3f), dp(3f), paint)
            at += dp(15f)
            text(name, at, base, 13f, c.ink)
            at += width(name, 13f) + dp(10f)
        }
        at += gap - dp(10f)

        // The credit has to stay; where there is little room it is shortened.
        val info = (scene.status + listOf(scene.note).filter { it.isNotEmpty() }).joinToString("  ·  ")
        var credit = scene.credit
        if (credit.isNotEmpty() && right - at - width(credit, 10f) - gap < minOf(width(info, 13f), dp(220f))) credit = "© OpenStreetMap"
        val creditWidth = if (credit.isEmpty()) 0f else width(credit, 10f)
        if (credit.isNotEmpty()) text(credit, right - dp(10f) - creditWidth, base, 10f, c.muted)

        // The rest of the bar; text that does not fit ends in dots.
        val room = right - dp(10f) - creditWidth - (if (creditWidth > 0f) gap else 0f) - at
        if (info.isNotEmpty() && room > dp(40f)) {
            val fits = width(info, 13f) <= room
            val shown = if (fits) info else info.take(paint.breakText(info, true, room - paint.measureText("…"), null)) + "…"
            text(shown, at, base, 13f, c.ink)
        }
    }
}
