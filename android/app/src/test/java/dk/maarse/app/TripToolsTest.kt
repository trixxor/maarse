package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** "Are you OK?" and "A message's journey": the same cases as tools/trip_tools_test.mjs for the web client. */
class TripToolsTest {
    private val min = 60_000L
    private val peter = "3".repeat(32)

    @Test
    fun warningComesFirstThenTheAlarm() {
        var t = CheckInRules.start(peter, 30, 0)
        assertEquals(30 * min, t.due)
        assertEquals(CheckInRules.Act.NONE, CheckInRules.tick(t, 29 * min).second)
        val (warned, act) = CheckInRules.tick(t, 30 * min)
        assertEquals(CheckInRules.Act.WARN, act)
        t = warned
        assertEquals(CheckInRules.Phase.WARN, t.phase)
        assertEquals(35 * min, CheckInRules.nextWake(t, 30 * min))
        assertEquals(CheckInRules.Act.NONE, CheckInRules.tick(t, 35 * min - 1).second)
        val (alarmed, alarm) = CheckInRules.tick(t, 35 * min)
        assertEquals(CheckInRules.Act.ALARM, alarm)
        assertEquals(CheckInRules.Phase.ALARM, alarmed.phase)
    }

    @Test
    fun noticedHoursLateStillWarnsFirst() {
        val t = CheckInRules.start(peter, 15, 0)
        val (warned, act) = CheckInRules.tick(t, 600 * min)
        assertEquals(CheckInRules.Act.WARN, act)
        assertEquals(605 * min, CheckInRules.nextWake(warned, 600 * min))
    }

    @Test
    fun answeringStartsTheClockAgain() {
        var t = CheckInRules.tick(CheckInRules.start(peter, 60, 0), 60 * min).first
        t = CheckInRules.ok(t, 62 * min)
        assertEquals(CheckInRules.Phase.RUN, t.phase)
        assertEquals(122 * min, t.due)
        assertEquals(62 * min, t.answeredAt)
    }

    @Test
    fun anUnconfirmedAlarmIsSentThreeTimes() {
        var t = CheckInRules.start(peter, 15, 0)
        t = CheckInRules.tick(t, 15 * min).first
        var now = 20 * min
        var sends = 0
        while (now < 60 * min) {
            val (next, act) = CheckInRules.tick(t, now)
            t = next
            if (act == CheckInRules.Act.ALARM) { t = CheckInRules.sent(t, now, sends.toLong()); sends++ }
            now += min
        }
        assertEquals(CheckInRules.MAX_SENDS, sends)
        assertNull(CheckInRules.nextWake(t, now))
    }

    @Test
    fun aWaitingOrArrivedAlarmIsNotSentAgain() {
        var t = CheckInRules.tick(CheckInRules.start(peter, 15, 0), 15 * min).first
        t = CheckInRules.sent(CheckInRules.tick(t, 20 * min).first, 20 * min, 7)
        assertEquals(CheckInRules.Act.NONE, CheckInRules.tick(t, 40 * min, waiting = true).second)
        // It is looked at again, so a message waiting on the phone gets out.
        assertEquals(45 * min, CheckInRules.nextWake(t, 40 * min, waiting = true))
        assertEquals(CheckInRules.Act.NONE, CheckInRules.tick(t.copy(delivered = true), 40 * min).second)
        assertNull(CheckInRules.nextWake(t.copy(delivered = true), 40 * min))
        assertTrue(CheckInRules.arrived("mailbox"))
        assertFalse(CheckInRules.arrived("sent"))
        assertTrue(CheckInRules.neverLeft("queued"))
    }

    @Test
    fun theTripSurvivesARestart() {
        val t = CheckInRules.sent(CheckInRules.start(peter, 120, 5, CheckInRules.Pos(56.15, 10.2, 3)), 9, 11)
        assertEquals(t, CheckInRules.parse(CheckInRules.json(t)))
        assertNull(CheckInRules.parse("{}"))
    }

    private fun alarm(pos: Boolean): String {
        val now = 3 * 24 * 3600_000L
        val t = CheckInRules.start(peter, 30, 0, if (pos) CheckInRules.Pos(-56.123456, -101.234567, 0) else null)
        return CheckInRules.alarmText(t, now)
    }

    @Test
    fun theAlarmHasPositionAndTime() {
        assertTrue(alarm(true).startsWith("ALARM:"))
        assertTrue(alarm(true).contains("-56.12346, -101.23457"))
        assertTrue(alarm(false).contains("position is not known"))
        assertEquals("30 min", CheckInRules.interval(30))
        assertEquals("4 h", CheckInRules.interval(240))
    }

    /** Every message the tools send fits in one radio message, in English and in Danish. */
    @Test
    fun messagesFitOneRadioMessage() {
        val file = listOf("../../i18n/da.json", "../i18n/da.json", "i18n/da.json").map { File(it) }.firstOrNull { it.isFile }
        assertNotNull(file)
        val da = org.json.JSONObject(file!!.readText()).getJSONObject("texts")
        val translator = Translator(da.keys().asSequence().associateWith { da.getString(it) })
        val texts = listOf(CheckInRules.startText(240), CheckInRules.startText(30), CheckInRules.endText(), CheckInRules.clearText(), alarm(true), alarm(false), JourneyRules.testText())
        for (en in texts) {
            assertTrue("$en: ${en.toByteArray().size}", en.toByteArray().size <= 148)
            val other = translator.translate(en)
            assertTrue("not translated: $en", other != en)
            assertTrue("$other: ${other.toByteArray().size}", other.toByteArray().size <= 148)
        }
    }

    private val nodes = listOf(
        JourneyRules.Known("00aa" + "1".repeat(28), "Hill", CarMap.Geo(56.1, 10.1)),
        JourneyRules.Known("00bb" + "2".repeat(28), "Server", null),
        JourneyRules.Known("00cc" + "3".repeat(28), "One of two", null),
        JourneyRules.Known("00cc" + "4".repeat(28), "Two of two", null),
    )
    private val me = JourneyRules.Stop("", "a".repeat(32), null, CarMap.Geo(56.0, 10.0))
    private val to = JourneyRules.Stop("3333", peter, "Peter", CarMap.Geo(56.3, 10.3))

    @Test
    fun theSignalOfEachLegBothWays() {
        // me -> Hill -> Server -> Peter; the server leg is internet both ways.
        val way = JourneyRules.build(me, to, listOf(0x00aa, 0x00bb), listOf(7, -3, 10), listOf(10, 2, 8), nodes, false)
        assertEquals(listOf("Hill", "Server", "Peter"), way.stops.drop(1).map { it.name })
        assertEquals(JourneyRules.Leg(7, 8, false), way.legs[0])
        assertEquals(JourneyRules.Leg(-3, 2, false), way.legs[1])
        assertEquals(JourneyRules.Leg(10, 10, true), way.legs[2])
        assertEquals(-3, way.legs[1].worst)
    }

    @Test
    fun aRadioOfOurOwnHasNoInternetLeg() {
        val way = JourneyRules.build(me, to, emptyList(), listOf(10), listOf(10), nodes, true)
        assertFalse(way.legs[0].internet)
        assertTrue(JourneyRules.build(me, to, emptyList(), listOf(10), listOf(10), nodes, false).legs[0].internet)
    }

    @Test
    fun unknownStopsAndMissingValuesAreSaid() {
        val way = JourneyRules.build(me, to, listOf(0x00cc, 0x0abc), listOf(1), listOf(1, 2, 3), nodes, false)
        assertNull(way.stops[1].name)
        assertNull(way.stops[2].name)
        assertEquals("0abc", way.stops[2].id)
        assertNull(way.legs[0].out)
        assertEquals(3, way.legs[0].back)
        // The map goes from us to Peter past the two unknown stops.
        val lines = JourneyRules.lines(way)
        assertEquals(1, lines.size)
        assertEquals(JourneyRules.Line.UNKNOWN_BETWEEN, lines[0].third)
    }

    @Test
    fun linesKeepInternetApart() {
        val way = JourneyRules.build(me, to, listOf(0x00aa), listOf(2, 10), listOf(10, 3), nodes, false)
        assertEquals(listOf(JourneyRules.Line.RADIO, JourneyRules.Line.INTERNET), JourneyRules.lines(way).map { it.third })
    }
}
