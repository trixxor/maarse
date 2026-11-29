package dk.maarse.app

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

/**
 * A page of numbers and pictures drawn on the car's surface in place of the map: the experimental tools. Drawing
 * it ourselves keeps the car's limits on lists and on how often a list may change out of the way.
 */
class CarBoard(
    val title: String,
    val rows: List<Row> = emptyList(),
    /** One line at the bottom, for example what the tool needs. */
    val note: String = "",
    /** A picture: beside the rows when there are rows, otherwise in their place. */
    val picture: (Painter.(RectF) -> Unit)? = null,
) {
    /** One line: a name, a value, how good it is (0 plain, 1 good, 2 middling, 3 bad) and an optional bar 0..1. */
    class Row(val name: String, val value: String, val level: Int = 0, val bar: Float? = null)

    /** What a picture draws with. */
    class Painter(val canvas: Canvas, val dark: Boolean, private val density: Float) {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        val ink = if (dark) Color.rgb(234, 246, 243) else Color.rgb(16, 39, 43)
        val muted = if (dark) Color.rgb(143, 178, 178) else Color.rgb(75, 98, 102)
        val grid = if (dark) Color.rgb(40, 74, 84) else Color.rgb(190, 204, 202)
        val strong = if (dark) Color.rgb(79, 224, 216) else Color.rgb(0, 128, 122)
        val middle = if (dark) Color.rgb(242, 209, 107) else Color.rgb(160, 110, 0)
        val weak = if (dark) Color.rgb(255, 110, 140) else Color.rgb(180, 30, 70)
        fun dp(v: Float) = v * density
        fun colour(level: Int) = when (level) { 1 -> strong; 2 -> middle; 3 -> weak; else -> ink }
        /** [s] cut between words into at most [most] lines of [room] pixels in the bold type of [size]. */
        fun wrap(s: String, size: Float, room: Float, most: Int): List<String> {
            paint.textSize = dp(size); paint.typeface = Typeface.create("sans-serif-condensed", Typeface.BOLD)
            val lines = mutableListOf<String>()
            var rest = s.trim()
            while (rest.isNotEmpty() && lines.size < most) {
                var take = paint.breakText(rest, true, room, null).coerceAtLeast(1)
                if (take < rest.length) rest.lastIndexOf(' ', take).takeIf { it > 0 }?.let { take = it }
                lines += rest.substring(0, take).trim()
                rest = rest.substring(take).trim()
            }
            if (rest.isNotEmpty() && lines.isNotEmpty()) lines[lines.lastIndex] = lines.last().dropLast(1) + "…"
            return lines.ifEmpty { listOf("") }
        }

        fun text(s: String, x: Float, y: Float, size: Float, colour: Int, bold: Boolean = false, room: Float = 0f) {
            paint.style = Paint.Style.FILL; paint.color = colour; paint.textSize = dp(size)
            paint.typeface = Typeface.create("sans-serif-condensed", if (bold) Typeface.BOLD else Typeface.NORMAL)
            val fits = room <= 0f || paint.measureText(s) <= room
            canvas.drawText(if (fits) s else s.take(paint.breakText(s, true, room - paint.measureText("…"), null)) + "…", x, y, paint)
        }
    }

    fun draw(canvas: Canvas, area: RectF, dark: Boolean, density: Float) {
        val p = Painter(canvas, dark, density)
        canvas.drawColor(if (dark) Color.rgb(12, 29, 34) else Color.rgb(242, 246, 245))
        val left = area.left + p.dp(20f)
        val right = area.right - p.dp(16f)
        // The car's buttons are top right, so the title stays on the left.
        p.text(title, left, area.top + p.dp(48f), 36f, p.ink, bold = true, room = (right - left) * 0.65f)
        var bottom = area.bottom - p.dp(16f)
        if (note.isNotEmpty()) {
            p.text(note, left, bottom, 22f, p.muted, room = right - left)
            bottom -= p.dp(36f)
        }
        val top = area.top + p.dp(92f)
        if (rows.isEmpty()) {
            picture?.invoke(p, RectF(left, top, right, bottom))
            return
        }
        val listRight = if (picture != null) left + (right - left) * 0.58f else right
        val width = listRight - left
        val valueAt = left + width * 0.36f
        var y = top + p.dp(28f)
        for ((i, row) in rows.withIndex()) {
            val lines = p.wrap(row.value, 26f, listRight - valueAt, 3)
            val height = p.dp(14f) + lines.size * p.dp(32f)
            // Not enough room for this row and the ones after it: say how many are left out.
            if (y + height - p.dp(32f) > bottom - (if (i < rows.lastIndex) p.dp(32f) else 0f)) {
                p.text(tr("{0} more", rows.size - i), left, y, 22f, p.muted)
                break
            }
            p.text(row.name, left, y, 24f, p.muted, room = width * 0.34f)
            lines.forEachIndexed { n, line -> p.text(line, valueAt, y + n * p.dp(32f), 26f, p.colour(row.level), bold = true) }
            row.bar?.let { bar ->
                val barTop = y + (lines.size - 1) * p.dp(32f) + p.dp(8f)
                p.paint.style = Paint.Style.FILL; p.paint.color = p.grid
                canvas.drawRect(left, barTop, listRight, barTop + p.dp(4f), p.paint)
                p.paint.color = p.colour(if (row.level == 0) 1 else row.level)
                canvas.drawRect(left, barTop, left + width * bar.coerceIn(0f, 1f), barTop + p.dp(4f), p.paint)
            }
            y += height + p.dp(6f)
        }
        picture?.invoke(p, RectF(listRight + p.dp(16f), top, right, bottom))
    }

    companion object {
        /** The last sweep as a line and the seconds before it as a waterfall. */
        fun spectrum(sweeps: List<Ev.Sweep>, measuring: Boolean): Painter.(RectF) -> Unit = picture@{ box ->
            val reading = SpectrumReading.of(sweeps)
            if (reading == null) {
                text(if (measuring) tr("Waiting for the radio…") else tr("Press the start button to measure"), box.left, box.top + dp(34f), 26f, muted)
                return@picture
            }
            val bins = reading.sweep.rssi.size
            val lineBottom = box.top + box.height() * 0.42f
            fun x(i: Int) = box.left + i / (bins - 1f) * box.width()
            fun y(d: Float) = lineBottom - (d.coerceIn(-120f, -60f) + 120f) / 60f * (lineBottom - box.top)
            for (d in listOf(-60f, -80f, -100f, -120f)) {
                paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(1f); paint.color = grid
                canvas.drawLine(box.left, y(d), box.right, y(d), paint)
                text("${d.toInt()}", box.right - dp(30f), y(d) - dp(3f), 12f, muted)
            }
            val path = Path()
            reading.sweep.rssi.forEachIndexed { i, raw ->
                val d = SpectrumReading.dbm(raw) ?: -120f
                if (i == 0) path.moveTo(x(i), y(d)) else path.lineTo(x(i), y(d))
            }
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(2.5f); paint.color = strong
            canvas.drawPath(path, paint)
            // The waterfall, newest on top; the colour is the height above the noise.
            val top = lineBottom + dp(8f)
            val labels = dp(20f)
            val lines = 40
            val h = (box.bottom - labels - top) / lines
            val cell = box.width() / bins
            paint.style = Paint.Style.FILL
            sweeps.takeLast(lines).asReversed().forEachIndexed { row, s ->
                val over = SpectrumReading.overloaded(s)
                s.rssi.forEachIndexed { i, raw ->
                    val above = (SpectrumReading.dbm(raw) ?: reading.noiseDbm) - reading.noiseDbm
                    paint.color = if (over) Color.rgb(142, 59, 42) else when {
                        above < 3 -> Color.rgb(20, 40, 34); above < 8 -> Color.rgb(31, 111, 92); above < 14 -> Color.rgb(127, 209, 165)
                        above < 24 -> Color.rgb(242, 209, 107); else -> Color.rgb(232, 131, 58)
                    }
                    canvas.drawRect(box.left + i * cell, top + row * h, box.left + (i + 1) * cell + 1f, top + (row + 1) * h + 1f, paint)
                }
            }
            for (i in 0..4) {
                val mhz = "%.1f".format((reading.sweep.startKhz + reading.sweep.stepKhz.toLong() * bins * i / 4) / 1000.0)
                text(mhz, box.left + (box.width() - dp(36f)) * i / 4, box.bottom - dp(4f), 13f, muted)
            }
        }

        /** The satellites as seen looking up: north at the top, the middle straight above. */
        fun sky(satellites: List<GpsSat>): Painter.(RectF) -> Unit = { box ->
            val cx = box.centerX()
            val cy = box.centerY()
            val r = minOf(box.width(), box.height()) / 2 - dp(14f)
            paint.style = Paint.Style.STROKE; paint.strokeWidth = dp(1.2f); paint.color = grid
            for (part in listOf(1f, 2 / 3f, 1 / 3f)) canvas.drawCircle(cx, cy, r * part, paint)
            canvas.drawLine(cx - r, cy, cx + r, cy, paint); canvas.drawLine(cx, cy - r, cx, cy + r, paint)
            text("N", cx - dp(5f), cy - r - dp(2f), 13f, muted)
            for (s in satellites) {
                val d = (90 - s.elevation).coerceIn(0, 90) / 90f * r
                val a = s.azimuth * PI.toFloat() / 180f
                paint.style = Paint.Style.FILL; paint.color = if (s.used) strong else grid
                canvas.drawCircle(cx + d * sin(a), cy - d * cos(a), dp(7f), paint)
            }
        }
    }
}
