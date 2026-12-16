package dk.maarse.app

/**
 * The layers of the coverage map, from measurements only: plain code. The PC web client has the same rules
 * (covCells in maarse-client/index.html).
 */
object Coverage {
    enum class Layer(val label: String) {
        BEST("Best signal"), REPEATER("Which repeater"), UP("How they hear us"), DEAD("Dead zones"), AGE("Age")
    }

    /** One measurement. Without [snr] we asked there and nothing answered. */
    data class Meas(val t: Long, val at: CarMap.Geo, val node: String?, val snr: Int?, val snrUp: Int?)

    /** NONE is grey: asked, nothing answered. */
    enum class Fill { STRONG, MEDIUM, WEAK, NONE, NODE, TODAY, WEEK, MONTH, OLD }

    data class Cell(val centre: CarMap.Geo, val fill: Fill, val node: String? = null)

    private const val DAY_MS = 86_400_000L

    internal fun signal(snr: Int) = when (CarMap.quality(snr)) {
        CarMap.Quality.STRONG -> Fill.STRONG
        CarMap.Quality.MEDIUM -> Fill.MEDIUM
        else -> Fill.WEAK
    }

    fun cells(all: List<Meas>, layer: Layer, radiusM: Double, now: Long): List<Cell> =
        all.groupBy { CarMap.cellKey(it.at, radiusM) }.mapNotNull { (key, here) ->
            val at = CarMap.cellCentre(key, radiusM)
            val heard = here.filter { it.snr != null }
            // Where nothing was heard the field is grey in every layer but the one for age.
            if (heard.isEmpty() && layer != Layer.AGE) return@mapNotNull Cell(at, Fill.NONE)
            when (layer) {
                Layer.BEST -> Cell(at, signal(heard.maxOf { it.snr!! }))
                Layer.REPEATER -> heard.filter { it.node != null }.maxByOrNull { it.snr!! }?.let { Cell(at, Fill.NODE, it.node) }
                Layer.UP -> heard.mapNotNull { it.snrUp }.maxOrNull()?.let { Cell(at, signal(it)) }
                Layer.DEAD -> null
                Layer.AGE -> {
                    val age = now - here.maxOf { it.t }
                    Cell(at, if (age < DAY_MS) Fill.TODAY else if (age < 7 * DAY_MS) Fill.WEEK else if (age < 30 * DAY_MS) Fill.MONTH else Fill.OLD)
                }
            }
        }

    /** The same colour for a repeater on the phone and on the computer: a hue from its address. */
    fun hue(node: String): Int = (node.fold(0L) { h, c -> (h * 31 + c.code) and 0xffffffffL } % 360).toInt()
}
