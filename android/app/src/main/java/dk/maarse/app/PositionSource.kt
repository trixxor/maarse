package dk.maarse.app

/** Whose GPS is used: the radio's when it has a position, otherwise the phone's if the person allows it. */
object PositionSource {
    enum class From { RADIO, PHONE }

    data class Fix(val at: CarMap.Geo, val from: From)

    /** The radio's own position from its status (keys 116 and 117, degrees x 10^7); null without one. */
    fun radio(stats: Map<Int, Int>): CarMap.Geo? {
        val lat = stats[116] ?: return null
        val lon = stats[117] ?: return null
        return if (lat == 0 && lon == 0) null else CarMap.Geo(lat / 1e7, lon / 1e7)
    }

    private val POSITION = setOf(116, 117)

    /**
     * A status frame merged into what is known. The firmware sends a full frame (it starts with key 1) and then more
     * frames; the position comes in the last one and only while there is a fix, so a full frame drops the old one.
     */
    fun mergeStats(old: Map<Int, Int>, items: List<Pair<Int, Int>>): Map<Int, Int> {
        val full = items.any { it.first == 1 }
        val kept = if (full) old.filterKeys { (it in 60..70 || it >= 93) && it !in POSITION } else old
        return kept + items
    }

    /** What is left when the connection to the radio ends: its position no longer counts. */
    fun forget(stats: Map<Int, Int>): Map<Int, Int> = stats - POSITION

    fun choose(radio: CarMap.Geo?, phone: CarMap.Geo?, usePhone: Boolean): Fix? = when {
        radio != null -> Fix(radio, From.RADIO)
        usePhone && phone != null -> Fix(phone, From.PHONE)
        else -> null
    }
}
