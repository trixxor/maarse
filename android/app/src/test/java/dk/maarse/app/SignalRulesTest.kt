package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same cases as tools/signal_tools_test.mjs: the web client and the app must behave alike. */
class SignalRulesTest {
    private val rep = "a".repeat(32)
    private val other = "b".repeat(32)
    private val here = CarMap.Geo(56.0, 10.0)
    /** About [m] metres north of [here]. */
    private fun north(m: Double) = CarMap.Geo(56.0 + m / 111_195.0, 10.0)

    @Test fun scale() {
        assertEquals(0, SignalRules.percent(-13, 9))
        assertEquals(100, SignalRules.percent(10, 9))
        assertEquals(100, SignalRules.percent(20, 9))
        assertEquals(57, SignalRules.percent(0, 9))
        assertEquals("Weak", SignalRules.word(SignalRules.percent(-8, 9)))
        // Close by the SNR stands still; the strength in dBm still tells the way.
        assertTrue(SignalRules.nearPercent(10, -50, 9) > SignalRules.nearPercent(10, -80, 9))
        assertTrue(SignalRules.nearPercent(5, -95, 9) >= SignalRules.nearPercent(4, -95, 9))
        assertTrue(SignalRules.beepMs(90) < SignalRules.beepMs(10))
        assertEquals(200L, SignalRules.beepMs(100))
    }

    @Test fun aimScansAboutEveryTenSecondsAndKeepsTheBest() {
        val m = SignalRules.Meter(SignalRules.Kind.AIM, rep, SignalRules.Method.SCAN, 0)
        var scans = 0
        var last = -100_000L
        var t = 0L
        while (t < 60_000) {
            m.tick(t)?.let {
                assertTrue("never more often than every 10 s", t - last >= 10_000)
                last = t; scans++
                m.onScanStarted(true, t, 9)
                m.onAnswer(other, 9, 9, -60, t + 1000)
                m.onAnswer(rep, if (scans == 2) 6 else 0, if (scans == 2) 4 else -3, -90, t + 1500)
            }
            t += 1000
        }
        assertEquals(6, scans)
        assertEquals(SignalRules.percent(4, 9), m.best)
        assertEquals("the weakest direction", SignalRules.percent(-3, 9), m.reading?.pct)
        assertEquals(6, m.answers)
    }

    @Test fun silenceIsCountedAndARefusedScanIsNot() {
        val m = SignalRules.Meter(SignalRules.Kind.AIM, rep, SignalRules.Method.SCAN, 0)
        m.tick(0); m.onScanStarted(false, 0, null)
        assertTrue(m.refused)
        assertNull(m.tick(4000))
        assertTrue(m.tick(5000) != null)
        assertEquals(0, m.misses)
        m.onScanStarted(true, 5000, null)
        m.tick(14_000)
        assertEquals(1, m.misses)
        assertEquals(SignalRules.Trend.NONE, m.trend)
    }

    @Test fun aRadioThatSaysNothingIsNotAMiss() {
        val m = SignalRules.Meter(SignalRules.Kind.AIM, rep, SignalRules.Method.SCAN, 0)
        m.tick(0); m.tick(9000)
        assertTrue(m.mute)
        assertEquals(0, m.misses)
    }

    @Test fun stopsAfterTenMinutes() {
        val m = SignalRules.Meter(SignalRules.Kind.AIM, rep, SignalRules.Method.SCAN, 0)
        var scans = 0
        for (s in 0..900) if (m.tick(s * 1000L) != null) { scans++; m.onScanStarted(true, s * 1000L, null) }
        assertEquals(SignalRules.Phase.TIME_UP, m.phase)
        // A repeater has 30 answers saved and earns one every 15 s: 70 in ten minutes.
        assertTrue("$scans", scans in 50..70)
    }

    @Test fun foxHuntSearchesOnceThenPings() {
        val m = SignalRules.Meter(SignalRules.Kind.FOX, rep, SignalRules.Method.TRACE, 0)
        assertEquals(SignalRules.Send.Trace(1), m.tick(0))
        assertNull("nothing more while the search runs", m.tick(30_000))
        m.onTrace(emptyList(), listOf(-2), listOf(-6), 31_000)
        assertEquals(SignalRules.Phase.RUN, m.phase)
        assertEquals(-6, m.reading?.down)
        assertEquals(-2, m.reading?.up)
        assertEquals(SignalRules.Send.Trace(0), m.tick(32_000))
        m.onTrace(emptyList(), listOf(0), listOf(2), 33_000)
        assertEquals(SignalRules.Trend.WARMER, m.trend)
        assertEquals(SignalRules.Send.Trace(0), m.tick(43_000))
        m.onTrace(emptyList(), listOf(0), listOf(-8), 44_000)
        assertEquals(SignalRules.Trend.COLDER, m.trend)
    }

    @Test fun anUnansweredSearchIsNotRepeatedByItself() {
        val m = SignalRules.Meter(SignalRules.Kind.FOX, rep, SignalRules.Method.TRACE, 0)
        m.tick(0)
        var sent = 0
        for (s in 1..600) if (m.tick(s * 1000L) != null) sent++
        assertEquals(0, sent)
        assertEquals(SignalRules.Phase.NOT_FOUND, m.phase)
    }

    @Test fun anAnswerThroughAnotherRadioStopsTheHunt() {
        val m = SignalRules.Meter(SignalRules.Kind.FOX, rep, SignalRules.Method.TRACE, 0)
        m.tick(0)
        m.onTrace(listOf(7), listOf(1, 2), listOf(3, 4), 2000)
        assertEquals(SignalRules.Phase.RELAYED, m.phase)
        assertNull(m.tick(20_000))
        assertNull(m.reading)
    }

    @Test fun walkDotsAndSummary() {
        val w = SignalRules.Walk(rep, "c".repeat(32), 0)
        assertNull("no position, nothing sent", w.tick(0, null))
        assertEquals(SignalRules.Send.Scan("c".repeat(32)), w.tick(1000, here))
        w.onScanStarted(true, 1000, 9)
        w.onAnswer(rep, 5, 2, -80, 3000)
        assertNull("not moved", w.tick(20_000, north(10.0)))
        assertNull("not 15 s yet", w.tick(15_000, north(100.0)))
        assertTrue(w.tick(20_000, north(100.0)) != null)
        w.onScanStarted(true, 20_000, null)
        w.onAnswer(rep, -9, -4, -110, 22_000) // we hear it badly: yellow
        w.tick(40_000, north(200.0)); w.onScanStarted(true, 40_000, null)
        w.onAnswer(rep, 3, null, -90, 42_000) // an answer to somebody else: yellow
        w.tick(60_000, north(300.0)); w.onScanStarted(true, 60_000, null)
        w.tick(69_000, north(300.0)) // nobody answered: red
        w.tick(80_000, north(400.0)); w.onScanStarted(false, 80_000, null)
        w.tick(90_000, north(400.0)) // refused: no dot, asked again
        w.onScanStarted(true, 90_000, null); w.onAnswer(rep, 4, 4, -90, 91_000)
        assertEquals(listOf("green", "yellow", "yellow", "red", "green"), w.dots.map { it.q.wire })
        val s = SignalRules.summary(w.dots, null)
        assertEquals(2, s.green); assertEquals(2, s.yellow); assertEquals(1, s.red)
        assertEquals(400.0, s.farM!!, 2.0)
        assertEquals(500.0, SignalRules.summary(w.dots, north(-100.0)).farM!!, 2.0)
        val csv = SignalRules.csv(rep, w.dots).trim().lines()
        assertEquals(6, csv.size)
        assertEquals("time_iso,repeater,lat,lon,result,we_hear_it_snr_db,it_hears_us_snr_db,rssi_dbm", csv[0])
        assertEquals("1970-01-01T00:00:01Z,$rep,56.0,10.0,green,5,2,-80", csv[1])
        val record = SignalRules.Saved(0, rep, "Hill", w.dots)
        assertEquals(listOf(record), SignalRules.parseSaved(SignalRules.savedJson(listOf(record))))
        assertEquals(emptyList<SignalRules.Saved>(), SignalRules.parseSaved("nonsense"))
    }
}
