package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The numbers shown beside the car's spectrum picture. */
class SpectrumReadingTest {
    /** A sweep with every step at [dbm] except the steps given in [peaks]. Raw values are -dBm times 2. */
    private fun sweep(dbm: Int, vararg peaks: Pair<Int, Int>): Ev.Sweep {
        val raw = IntArray(64) { -dbm * 2 }
        peaks.forEach { (step, value) -> raw[step] = -value * 2 }
        return Ev.Sweep(0, 863_000, 110, raw)
    }

    @Test fun rawValuesBecomeDbmAndFailureCodesAreNotValues() {
        assertEquals(-105f, SpectrumReading.dbm(210))
        assertNull(SpectrumReading.dbm(248))
        assertNull(SpectrumReading.dbm(255))
    }

    @Test fun noiseIsTheMiddleValueAndTheStrongestStepHasItsFrequency() {
        val r = SpectrumReading.of(listOf(sweep(-105), sweep(-105, 20 to -70)))!!
        assertEquals(-105f, r.noiseDbm)
        assertEquals(-70f, r.strongestDbm)
        assertEquals(865.2, r.strongestMhz, 1e-9)
    }

    @Test fun anOverloadedSweepDoesNotCount() {
        // A transmitter close by lifts every step above -60 dBm.
        val r = SpectrumReading.of(listOf(sweep(-100, 3 to -80), sweep(-40)))!!
        assertEquals(-100f, r.noiseDbm)
        assertEquals(-80f, r.strongestDbm)
        assertNull(SpectrumReading.of(listOf(sweep(-40))))
        assertNull(SpectrumReading.of(emptyList()))
    }
}
