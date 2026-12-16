package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Test

class CoverageTest {
    private val here = CarMap.Geo(56.15, 10.2)
    private val far = CarMap.Geo(56.25, 10.2)
    private val day = 86_400_000L

    private fun fills(layer: Coverage.Layer, list: List<Coverage.Meas>) = Coverage.cells(list, layer, WarDrive.FIELD_RADIUS_M, 40 * day).map { it.fill }.toSet()

    @Test fun everyLayerShowsMeasuredDataOnly() {
        val heard = Coverage.Meas(39 * day + 1, here, "aa", -5, null)
        val silent = Coverage.Meas(0, far, null, null, null)
        val all = listOf(heard, silent)
        assertEquals(setOf(Coverage.Fill.MEDIUM, Coverage.Fill.NONE), fills(Coverage.Layer.BEST, all))
        assertEquals(setOf(Coverage.Fill.NODE, Coverage.Fill.NONE), fills(Coverage.Layer.REPEATER, all))
        // No repeater said how well it heard us: the heard field is left empty.
        assertEquals(setOf(Coverage.Fill.NONE), fills(Coverage.Layer.UP, all))
        assertEquals(setOf(Coverage.Fill.NONE), fills(Coverage.Layer.DEAD, all))
        assertEquals(setOf(Coverage.Fill.TODAY, Coverage.Fill.OLD), fills(Coverage.Layer.AGE, all))
    }

    @Test fun theSharedMapTakesTheServersFieldsAsTheyAre() {
        assertEquals(listOf(250, 250, 5000, 5000), listOf(400.0, 800.0, 1600.0, 6400.0).map { SharedMap.radius(it) })
        assertEquals("9.80,57.20,10.00,57.40", SharedMap.area(57.27, 9.86, 57.31, 9.93, 250))
        assertEquals("9.00,57.00,10.00,58.00", SharedMap.area(57.27, 9.86, 57.31, 9.93, 5000))
        val fields = SharedMap.parse(
            """{"radius_m":250,"cells":[{"lat":57.29,"lon":9.89,"snr":-4,"nodes":["aa","bb"],"heard":[{"node":"aa","snr":-9},{"node":"bb","snr":-4}],"last":"2026-12-13"},
            {"lat":57.3,"lon":9.9,"snr":null,"last":"2026-10-01"},{"lat":"x"}]}""",
        )
        assertEquals(2, fields.size)
        val now = java.time.Instant.parse("2026-12-15T00:00:00Z").toEpochMilli()
        fun of(layer: Coverage.Layer) = fields.mapNotNull { SharedMap.fill(it, layer, now)?.fill }
        assertEquals(listOf(Coverage.Fill.MEDIUM, Coverage.Fill.NONE), of(Coverage.Layer.BEST))
        assertEquals("bb", SharedMap.fill(fields[0], Coverage.Layer.REPEATER, now)?.node)
        assertEquals(listOf(Coverage.Fill.NONE), of(Coverage.Layer.DEAD))
        assertEquals(emptyList<Coverage.Fill>(), of(Coverage.Layer.UP))
        assertEquals(listOf(Coverage.Fill.WEEK, Coverage.Fill.OLD), of(Coverage.Layer.AGE))
    }

    @Test fun oneAnswerWinsOverSilenceInTheSameField() {
        val list = listOf(Coverage.Meas(0, here, null, null, null), Coverage.Meas(0, here, "aa", 3, 1))
        assertEquals(setOf(Coverage.Fill.STRONG), fills(Coverage.Layer.BEST, list))
        assertEquals(emptySet<Coverage.Fill>(), fills(Coverage.Layer.DEAD, list))
    }
}
