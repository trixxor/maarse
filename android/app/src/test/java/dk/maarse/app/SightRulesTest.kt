package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin

/**
 * The rules of Sight (the camera bearing view): directions, markers, the bearing sweep and where bearings cross.
 * The web client has the direction and crossing cases too (tools/sight_test.mjs).
 */
class SightRulesTest {
    private val target = "a".repeat(32)
    private val me = CarMap.Geo(56.0, 10.0)

    /** A place so many metres east and north of [me]. */
    private fun at(east: Double, north: Double) = CarMap.Geo(56.0 + north / 111195.0, 10.0 + east / (111195.0 * cos(Math.toRadians(56.0))))

    private fun near(want: Double, got: Double, by: Double = 1.0) = assertTrue("$got is not about $want", abs(got - want) <= by)

    @Test
    fun anglesAndBearings() {
        near(350.0, SightRules.norm(-10.0))
        near(20.0, SightRules.diff(10.0, 350.0))
        near(-20.0, SightRules.diff(350.0, 10.0))
        near(0.0, SightRules.bearing(me, at(0.0, 1000.0)))
        near(90.0, SightRules.bearing(me, at(1000.0, 0.0)))
        near(225.0, SightRules.bearing(me, at(-1000.0, -1000.0)))
        assertEquals("N", SightRules.windShort(350.0))
        assertEquals("NE", SightRules.windShort(44.0))
        assertEquals("south-west", SightRules.windWord(228.0))
    }

    @Test
    fun turnLeftRightOrOnTarget() {
        assertEquals(SightRules.Turn(SightRules.Side.RIGHT, 40), SightRules.turn(60.0, 20.0))
        assertEquals(SightRules.Turn(SightRules.Side.LEFT, 30), SightRules.turn(350.0, 20.0))
        assertEquals(SightRules.Side.ON, SightRules.turn(62.0, 55.0).side)
        // A poor compass widens what counts as on target.
        assertEquals(SightRules.Side.ON, SightRules.turn(80.0, 55.0, errorDeg = 30.0).side)
    }

    /** The rotation matrix (device to east/north/up) of a phone held upright, its camera facing [deg]. */
    private fun upright(deg: Double): FloatArray {
        val a = Math.toRadians(deg)
        val s = sin(a).toFloat()
        val c = cos(a).toFloat()
        // Columns: device x (right), y (top), z (out of the screen).
        return floatArrayOf(c, 0f, -s, -s, 0f, -c, 0f, 1f, 0f)
    }

    @Test
    fun headingUprightAndFlat() {
        near(0.0, SightRules.headingFromMatrix(upright(0.0))!!)
        near(90.0, SightRules.headingFromMatrix(upright(90.0))!!)
        near(250.0, SightRules.headingFromMatrix(upright(250.0))!!)
        // Flat, screen up, top of the phone to the east: the top tells the way.
        near(90.0, SightRules.headingFromMatrix(floatArrayOf(0f, 1f, 0f, -1f, 0f, 0f, 0f, 0f, 1f))!!)
        near(0.0, SightRules.pitchFromMatrix(upright(10.0)))
    }

    @Test
    fun smoothingGoesTheShortWayAround() {
        val s = SightRules.Smoother()
        near(350.0, s.add(350.0, 0))
        val next = s.add(10.0, 100)
        assertTrue("$next", next > 350.0 || next < 10.0)
        var v = next
        for (i in 2..40) v = s.add(10.0, i * 100L)
        near(10.0, v)
    }

    @Test
    fun compassWarnings() {
        assertTrue(SightRules.compassPoor(1, null))
        assertTrue(SightRules.compassPoor(3, 45.0))
        assertTrue(!SightRules.compassPoor(3, 10.0))
        assertTrue(!SightRules.compassPoor(null, null))
    }

    private fun spot(name: String, kind: SightRules.Kind, east: Double, north: Double, prec: Int? = 3) =
        SightRules.Spot(name, name, kind, at(east, north), SightRules.radiusOf(prec))

    @Test
    fun coarsePositionsAndFilters() {
        assertEquals(10_000.0, SightRules.radiusOf(1), 0.0)
        assertEquals(1_000.0, SightRules.radiusOf(2), 0.0)
        assertEquals(0.0, SightRules.radiusOf(3), 0.0)
        assertEquals(0.0, SightRules.radiusOf(null), 0.0)
        val all = listOf(
            spot("far", SightRules.Kind.REPEATER, 0.0, 30_000.0),
            spot("hill", SightRules.Kind.REPEATER, 0.0, 4_000.0),
            spot("anna", SightRules.Kind.PERSON, 500.0, 0.0, 2),
        )
        assertEquals(listOf("hill"), SightRules.around(me, all, repeaters = true, people = false, maxM = 20_000.0).map { it.spot.name })
        assertEquals(listOf("anna", "hill", "far"), SightRules.around(me, all, repeaters = true, people = true, maxM = null).map { it.spot.name })
        // Closer than the position is rounded: the direction means nothing.
        assertTrue(SightRules.around(me, all, repeaters = false, people = true, maxM = null)[0].vague)
    }

    @Test
    fun markersOnTheScreen() {
        near(200.0, SightRules.screenX(90.0, 90.0, 60.0, 400f)!!.toDouble())
        near(400.0, SightRules.screenX(120.0, 90.0, 60.0, 400f)!!.toDouble())
        near(0.0, SightRules.screenX(330.0, 0.0, 60.0, 400f)!!.toDouble())
        assertNull(SightRules.screenX(180.0, 0.0, 60.0, 400f))
        // A tall view crops the sides of the camera picture.
        val tall = SightRules.horizontalFov(4.8, 6.4, 4.3, 0.5)
        val wide = SightRules.horizontalFov(4.8, 6.4, 4.3, 0.9)
        assertTrue(tall < wide)
        near(58.3, wide, 0.5)
        // Landscape: the long side of the sensor runs across the screen.
        near(73.3, SightRules.horizontalFov(4.8, 6.4, 4.3, 2.2), 0.5)
    }

    @Test fun headingHoldsWhenThePhoneLiesOnItsSide() {
        // Camera to the north, upright, turned counter-clockwise: device +X points up, +Y west, +Z towards us.
        val turned = floatArrayOf(0f, -1f, 0f, 0f, 0f, -1f, 1f, 0f, 0f)
        near(0.0, SightRules.headingFromMatrix(turned, 1)!!)
        // Turned clockwise: +X points down, +Y east.
        val other = floatArrayOf(0f, 1f, 0f, 0f, 0f, -1f, -1f, 0f, 0f)
        near(0.0, SightRules.headingFromMatrix(other, 3)!!)
    }

    // ---------- take a bearing ----------

    /** Turns a sweep through the sectors; [snr] says how well the radio is heard facing that way, null for no answer. */
    private fun run(snr: (Int) -> Int?, sectors: Int = 12, sweep: SightRules.Sweep = SightRules.Sweep(target, SignalRules.Method.SCAN, 0)): SightRules.Sweep {
        var t = 0L
        for (i in 0 until sectors) {
            val heading = i * 30.0
            assertNotNull("sector $i", sweep.tick(t, heading))
            sweep.onScanStarted(true, t, 9)
            val s = snr(i)
            if (s != null) sweep.onAnswer(target, s, s, -100, t + 1500, heading)
            else sweep.tick(t + SignalRules.WAIT_MS, heading)
            t += SignalRules.EVERY_MS
        }
        return sweep
    }

    @Test
    fun asksOnlyInAnEmptySectorAndNotTooOften() {
        val sweep = SightRules.Sweep(target, SignalRules.Method.SCAN, 0)
        // Between two sectors: wait until the person holds still in one.
        assertNull(sweep.tick(0, 15.0))
        assertNull(sweep.tick(0, null))
        assertNotNull(sweep.tick(1_000, 2.0))
        assertEquals(0, sweep.pending)
        sweep.onScanStarted(true, 1_000, 9)
        sweep.onAnswer(target, 3, 3, -100, 2_000, 0.0)
        assertEquals(1, sweep.measured)
        // Filled: nothing more is asked there.
        assertNull(sweep.tick(30_000, 0.0))
        assertNotNull(sweep.tick(31_000, 30.0))
        sweep.onScanStarted(true, 31_000, 9)
        sweep.onAnswer(target, 3, 3, -100, 32_000, 30.0)
        assertNull(sweep.tick(32_000 + 1_000, 60.0))
        assertNotNull(sweep.tick(31_000 + SignalRules.EVERY_MS, 60.0))
    }

    @Test
    fun noAnswerIsShownAsNoAnswer() {
        val sweep = run({ null }, sectors = 2)
        assertEquals(2, sweep.measured)
        assertNull(sweep.cells[0]!!.score)
        assertNull(sweep.cells[5])
        assertEquals(SightRules.Estimate.NotEnough, sweep.estimate())
    }

    @Test
    fun turningAwayBeforeTheAnswerDoesNotCount() {
        val sweep = SightRules.Sweep(target, SignalRules.Method.SCAN, 0)
        sweep.tick(0, 0.0)
        sweep.onScanStarted(true, 0, 9)
        sweep.onAnswer(target, 8, 8, -90, 2_000, 60.0)
        assertEquals(0, sweep.measured)
        assertNull(sweep.pending)
        // A refused scan and a radio that says nothing fill no sector either.
        sweep.tick(11_000, 60.0)
        sweep.onScanStarted(false, 11_000, 9)
        assertNull(sweep.pending)
        sweep.tick(17_000, 90.0)
        sweep.tick(17_000 + SignalRules.WAIT_MS, 90.0)
        assertNull(sweep.pending)
        assertEquals(0, sweep.measured)
    }

    @Test
    fun theStrongestDirectionWithItsRoughness() {
        // Strongest to the south (sector 6), shadowed by the body to the north.
        val sweep = run({ i -> 6 - 2 * minOf(abs(i - 6), 12 - abs(i - 6)) })
        val e = sweep.estimate() as SightRules.Estimate.Direction
        near(180.0, e.deg, 5.0)
        assertEquals(45, e.half)
    }

    @Test
    fun aFlatSignalGivesNoDirection() {
        assertEquals(SightRules.Estimate.NoDirection, run({ 2 }).estimate())
    }

    @Test
    fun aSweepStops() {
        val sweep = SightRules.Sweep(target, SignalRules.Method.SCAN, 0)
        assertNull(sweep.tick(SignalRules.LIMIT_MS, 0.0))
        assertTrue(sweep.over)
        // The repeater's budget of answers: never more than 30 questions for one bearing.
        val many = SightRules.Sweep(target, SignalRules.Method.SCAN, 0)
        var asks = 0
        var t = 0L
        while (t < SignalRules.LIMIT_MS) {
            if (many.tick(t, 0.0) != null) { asks++; many.onScanStarted(true, t, 9); many.onAnswer(target, 1, 1, -100, t + 500, 90.0) }
            t += 1000
        }
        assertEquals(SightRules.MAX_ASKS, asks)
        assertTrue(many.over)
    }

    @Test
    fun whereToTurnNext() {
        val sweep = run({ 1 }, sectors = 3)
        assertEquals(SightRules.Side.RIGHT, sweep.turnTo(60.0))
        assertEquals(SightRules.Side.ON, sweep.turnTo(90.0))
        assertEquals(SightRules.Side.LEFT, run({ 1 }, sectors = 3).turnTo(0.0))
        // Near the edge of an empty sector: turn on to its middle.
        assertEquals(SightRules.Side.LEFT, sweep.turnTo(104.0))
        assertEquals(SightRules.Side.RIGHT, sweep.turnTo(76.0))
    }

    // ---------- where it is ----------

    private fun bearing(east: Double, north: Double, deg: Double, half: Int = 45) =
        SightRules.Bearing(target, "Nordskoven", at(east, north), deg, half, 0)

    @Test
    fun twoBearingsCross() {
        val c = SightRules.cross(listOf(bearing(0.0, 0.0, 0.0), bearing(-2000.0, 2000.0, 90.0))) as SightRules.Cross.Found
        near(0.0, SignalRules.metres(c.at, at(0.0, 2000.0)), 20.0)
        // Two square-on bearings from 2 km, each 45 degrees rough: about 1.4 km.
        near(1414.0, c.radiusM, 60.0)
        val three = SightRules.cross(listOf(bearing(0.0, 0.0, 0.0), bearing(-2000.0, 2000.0, 90.0), bearing(-2000.0, 0.0, 45.0))) as SightRules.Cross.Found
        assertTrue(three.radiusM < c.radiusM)
    }

    @Test
    fun bearingsThatDoNotCross() {
        assertEquals(SightRules.Cross.NeedTwo, SightRules.cross(listOf(bearing(0.0, 0.0, 0.0))))
        assertEquals(SightRules.Cross.SameSpot, SightRules.cross(listOf(bearing(0.0, 0.0, 0.0), bearing(10.0, 0.0, 90.0))))
        assertEquals(SightRules.Cross.Parallel, SightRules.cross(listOf(bearing(0.0, 0.0, 0.0), bearing(1000.0, 0.0, 5.0))))
        // Pointing away from each other: the lines would only meet behind a spot.
        assertEquals(SightRules.Cross.NoMeet, SightRules.cross(listOf(bearing(0.0, 0.0, 180.0), bearing(-2000.0, 2000.0, 90.0))))
    }

    @Test
    fun savedBearingsKeepTheirText() {
        val list = listOf(bearing(0.0, 0.0, 12.0, 70))
        assertEquals(list, SightRules.parseSaved(SightRules.savedJson(list)))
        assertEquals(emptyList<SightRules.Bearing>(), SightRules.parseSaved("not json"))
    }
}
