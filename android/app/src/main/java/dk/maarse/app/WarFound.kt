package dk.maarse.app

/**
 * What a war driving trip found, per repeater: how many points, the best signal, how far away it is and when it
 * was first heard. The list and the statistics of the trip are made from this.
 */
object WarFound {
    data class Found(val addr: String, val points: Int, val bestSnr: Int?, val farthestM: Double?, val firstAt: Long)

    enum class Order { NEWEST, STRONGEST, FARTHEST }

    data class Summary(val found: Int, val new: Int, val points: Int, val bestSnr: Int?, val farthestM: Double?)

    /**
     * [addr] was heard: [distM] is the distance from here to the repeater, when its position is known. [point] says
     * whether a point of the trip was saved for it just now (a repeater heard only in passing counts as found, not as a point).
     */
    fun record(all: Map<String, Found>, addr: String, snr: Int?, distM: Double?, now: Long, point: Boolean = true): Map<String, Found> {
        val old = all[addr]
        val best = listOfNotNull(old?.bestSnr, snr).maxOrNull()
        val far = listOfNotNull(old?.farthestM, distM).maxOrNull()
        return all + (addr to Found(addr, (old?.points ?: 0) + if (point) 1 else 0, best, far, old?.firstAt ?: now))
    }

    fun sorted(all: Collection<Found>, order: Order): List<Found> = when (order) {
        Order.NEWEST -> all.sortedByDescending { it.firstAt }
        Order.STRONGEST -> all.sortedWith(compareByDescending<Found> { it.bestSnr ?: Int.MIN_VALUE }.thenByDescending { it.points })
        Order.FARTHEST -> all.sortedWith(compareByDescending<Found> { it.farthestM ?: -1.0 }.thenByDescending { it.points })
    }

    /** [before]: the repeaters this phone had heard on earlier trips; the others are new to it. */
    fun summary(all: Collection<Found>, before: Set<String>) = Summary(
        found = all.size, new = all.count { it.addr !in before }, points = all.sumOf { it.points },
        bestSnr = all.mapNotNull { it.bestSnr }.maxOrNull(), farthestM = all.mapNotNull { it.farthestM }.maxOrNull(),
    )

    fun km(m: Double?): String = if (m == null) "–" else if (m < 1000) "${m.toInt()} m" else "%.1f km".format(m / 1000)
    fun db(snr: Int?): String = if (snr == null) "–" else (if (snr > 0) "+" else "") + "$snr dB"
}
