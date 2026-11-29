package dk.maarse.app

/** The numbers shown beside the car's spectrum picture: plain code, so it can be tested. */
object SpectrumReading {
    data class Reading(val sweep: Ev.Sweep, val noiseDbm: Float, val strongestDbm: Float, val strongestMhz: Double)

    /** dBm of a raw value (-dBm times 2); null for the failure codes (248 and up). */
    fun dbm(raw: Int): Float? = if (raw >= 248) null else -raw / 2f

    /**
     * A sweep where most steps read stronger than -60 dBm: a transmitter very close to the radio overloads it, so
     * the sweep says nothing about the band.
     */
    fun overloaded(s: Ev.Sweep): Boolean {
        val v = s.rssi.toList().mapNotNull { dbm(it) }
        return v.size >= 8 && v.count { it > -60f } >= v.size * 0.6
    }

    /** The newest usable sweep, the typical noise of the last ten, and its strongest step; null without one. */
    fun of(sweeps: List<Ev.Sweep>): Reading? {
        val usable = sweeps.filter { !overloaded(it) }
        val last = usable.lastOrNull() ?: return null
        val noise = usable.takeLast(10).flatMap { s -> s.rssi.toList().mapNotNull { dbm(it) } }.sorted()
        val strongest = last.rssi.toList().withIndex().mapNotNull { (i, raw) -> dbm(raw)?.let { i to it } }.maxByOrNull { it.second }
        if (noise.isEmpty() || strongest == null) return null
        return Reading(last, noise[noise.size / 2], strongest.second, (last.startKhz + last.stepKhz.toLong() * strongest.first) / 1000.0)
    }
}
