package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CarGlideTest {
    private val start = CarMap.Geo(56.0, 10.0)
    private fun north(m: Double) = CarMap.Geo(start.lat + m / CarMap.METRES_PER_DEGREE_LAT, start.lon)
    private fun metres(g: CarGlide, now: Long) = (g.show(now)!!.lat - start.lat) * CarMap.METRES_PER_DEGREE_LAT

    @Test fun movesBetweenFixesWithoutJumping() {
        val g = CarGlide()
        g.fix(start, 22f, 0f, 0)
        assertEquals(11.0, metres(g, 500), 0.1)
        // The next fix is 2 m short of the prediction: no step back, and on the new track a second later.
        g.fix(north(20.0), 22f, 0f, 1000)
        assertEquals(22.0, metres(g, 1000), 0.1)
        assertEquals(42.0, metres(g, 2000), 0.1)
        assertTrue(g.moving(2000))
    }

    @Test fun standsStillWhenTheCarDoesOrThePositionStops() {
        val g = CarGlide()
        g.fix(start, 0f, 0f, 0)
        assertFalse(g.moving(100))
        g.fix(north(1.0), 22f, 0f, 1000)
        // The same position again changes nothing.
        g.fix(north(1.0), 22f, 0f, 3000)
        assertFalse("no fix for a while", g.moving(9000))
        assertEquals(56.0, metres(g, 60_000), 0.5)
    }
}
