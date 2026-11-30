package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The rules of war driving and the point as it is saved and, later, uploaded. */
class WarDriveTest {
    private fun neighbour(prefix: String) = Neighbor(1, prefix, snr = -3, rssi = -90, ageS = 2, count = 1)
    private fun node(prefix: String, role: Int?, person: Boolean = false) =
        NodeEntry(prefix + "0".repeat(32 - prefix.length), role = role, person = person)

    @Test fun onlyRepeatersAndAnchorsThatAreNotPeopleCount() {
        val nodes = listOf(
            node("aaaaaaaa", 1), node("bbbbbbbb", 3), node("cccccccc", 2), node("dddddddd", 0),
            node("eeeeeeee", null), node("ffffffff", 1, person = true),
        )
        val heard = listOf("aaaaaaaa", "bbbbbbbb", "cccccccc", "dddddddd", "eeeeeeee", "ffffffff", "99999999").map(::neighbour)
        val counted = WarDrive.fixedNodes(heard, nodes)
        assertEquals(listOf("aaaaaaaa", "bbbbbbbb"), counted.keys.map { it.prefix })
        assertEquals(nodes[0].addr, counted.getValue(heard[0]))
    }

    @Test fun aPrefixThatTwoNodesShareCountsForNeither() {
        // The neighbour list names a node only by the start of its address: with two of them it is a guess.
        val nodes = listOf(node("aaaaaaaa", 1), NodeEntry("aaaaaaaa" + "1".repeat(24), role = 0, person = true))
        assertTrue(WarDrive.fixedNodes(listOf(neighbour("aaaaaaaa")), nodes).isEmpty())
    }

    @Test fun silenceNeedsTwoScansInARowWithoutAnAnswer() {
        val silence = WarDrive.Silence<String>()
        assertEquals("one lost answer says nothing", emptyList<String>(), silence.missed("a"))
        assertEquals("two do: both places", listOf("a", "b"), silence.missed("b"))
        assertEquals(listOf("c"), silence.missed("c"))
        silence.answered()
        assertEquals(emptyList<String>(), silence.missed("d"))
        silence.answered()
        assertEquals("an answer in between starts over", emptyList<String>(), silence.missed("e"))
    }

    @Test fun ownAndMovingRepeatersDoNotCount() {
        assertTrue(WarDrive.counts("aa", moving = false, own = setOf("bb")))
        assertFalse(WarDrive.counts("bb", moving = false, own = setOf("bb")))
        assertFalse(WarDrive.counts("aa", moving = true, own = emptySet()))
    }

    @Test fun warDrivingNeedsARadioOfOurOwn() {
        assertTrue(CarMap.warDriving(Mode.BLE, modem = false))
        assertTrue("the phone node with its radio as modem", CarMap.warDriving(Mode.PHONE, modem = true))
        assertFalse(CarMap.warDriving(Mode.PHONE, modem = false))
        assertFalse(CarMap.warDriving(Mode.REMOTE, modem = true))
        assertFalse(CarMap.warDriving(Mode.SERVER, modem = true))
    }

    @Test fun scansAfter200MetresButAtMostEvery15Seconds() {
        val here = CarMap.Geo(56.0, 10.0)
        fun north(metres: Double) = CarMap.Geo(56.0 + metres / 111_200.0, 10.0)
        assertTrue("the first", WarDrive.scanDue(null, 0, here, 0))
        assertFalse("not far enough", WarDrive.scanDue(here, 0, north(150.0), 60_000))
        assertFalse("too soon, however far", WarDrive.scanDue(here, 0, north(900.0), 14_999))
        assertTrue(WarDrive.scanDue(here, 0, north(210.0), 15_000))
        assertFalse("standing still", WarDrive.scanDue(here, 0, here, 3_600_000))
    }

    @Test fun aSilentPointAndTheWayUpSurviveTheWireFormat() {
        val silent = point.copy(node = null, snr = null, rssi = null)
        val o = WarDrive.json(silent)
        assertEquals("silent", o.getString("kind"))
        assertTrue(o.isNull("node") && o.isNull("snr") && o.isNull("rssi"))
        assertFalse(o.has("snr_up"))
        assertEquals(silent, WarDrive.parse(org.json.JSONObject(o.toString())))
        val both = point.copy(snrUp = -9)
        assertEquals(-9, WarDrive.json(both).getInt("snr_up"))
        assertEquals(both, WarDrive.parse(org.json.JSONObject(WarDrive.json(both).toString())))
        // The report says what is not there.
        val rows = Drive.report(listOf(silent, both), utc = java.util.TimeZone.getTimeZone("UTC")).lines()
        assertTrue(rows[1], rows[1].endsWith(",,silent,,,"))
        assertTrue(rows[2], rows[2].endsWith(",-9"))
    }

    private val point = WarDrive.Point(
        id = "a".repeat(32), trip = "b".repeat(32), t = 1_795_000_000_000, lat = 56.123456, lon = 10.654321,
        from = PositionSource.From.PHONE, accM = 8.0, node = "c".repeat(32), snr = -4, rssi = -97,
        radio = WarDrive.Radio(869_618, 62_500, 8, 5, 22),
        equipment = WarDrive.Equipment(3, WarDrive.Antenna.MAGNETIC, 3.0, WarDrive.Placement.ROOF, "on the Berlingo"),
        app = "android 0.5.0",
    )

    @Test fun aPointHasTheWireFormatAndSurvivesIt() {
        val o = WarDrive.json(point)
        assertEquals("device", o.getString("pos"))
        assertEquals("heard", o.getString("kind"))
        assertEquals(869_618L, o.getJSONObject("radio").getLong("freq_khz"))
        assertEquals(22, o.getJSONObject("radio").getInt("tx_dbm"))
        assertEquals("magnetic", o.getJSONObject("equipment").getString("antenna"))
        assertEquals("roof", o.getJSONObject("equipment").getString("placement"))
        assertEquals(3.0, o.getJSONObject("equipment").getDouble("gain_dbi"), 0.0)
        assertEquals(point, WarDrive.parse(org.json.JSONObject(o.toString())))
        // What is not known is null, not left out and not zero.
        val bare = point.copy(accM = null, from = PositionSource.From.RADIO, equipment = point.equipment.copy(board = null, gainDbi = null, note = ""))
        val b = WarDrive.json(bare)
        assertTrue(b.isNull("acc_m"))
        assertTrue(b.getJSONObject("equipment").isNull("board"))
        assertTrue(b.getJSONObject("equipment").isNull("gain_dbi"))
        assertEquals("radio", b.getString("pos"))
        assertEquals(bare, WarDrive.parse(org.json.JSONObject(b.toString())))
        assertNull(WarDrive.parse(org.json.JSONObject("{\"id\":\"x\"}")))
    }

    @Test fun theRadiosBoardAnswerIsRead() {
        // 0x9b | board (u16, little endian): 3 = Heltec V4; the command is 0x1b with no body.
        assertEquals(Ev.Board(3), decodeEvent(byteArrayOf(0x9b.toByte(), 3, 0)))
        org.junit.Assert.assertArrayEquals(byteArrayOf(1, 0, 0x1b), Cmd.otaStatus())
    }

    @Test fun atMostTenPointsInAFieldOf1KmAndAHundredMetresApart() {
        // The middle of a 1 km field, so that the points below stay inside it.
        val middle = CarMap.cells(listOf(History.Spot(0, 56_100000, 10_200000, 0)), WarDrive.FIELD_RADIUS_M).single().centre
        fun north(metres: Double) = CarMap.Geo(middle.lat + metres / 110_570.0, middle.lon)
        fun east(metres: Double) = CarMap.Geo(middle.lat, middle.lon + metres / (111_320.0 * Math.cos(Math.toRadians(middle.lat))))
        assertTrue(WarDrive.keep(middle, emptyList()))
        assertFalse(WarDrive.keep(north(90.0), listOf(middle)))
        assertTrue(WarDrive.keep(north(110.0), listOf(middle)))
        // Ten spread over the field, 110 m apart: the eleventh is left out, wherever in the field it is.
        val ten = (-2..2).flatMap { listOf(east(it * 110.0), CarMap.Geo(north(220.0).lat, east(it * 110.0).lon)) }
        assertEquals(10, ten.size)
        ten.forEachIndexed { i, p -> assertTrue("point $i", WarDrive.keep(p, ten.take(i))) }
        assertFalse(WarDrive.keep(north(-220.0), ten))
        // The next field has its own ten.
        assertTrue(WarDrive.keep(north(1500.0), ten))
    }

    @Test fun idsAre32HexAndDiffer() {
        val a = WarDrive.newId()
        assertTrue(a.matches(Regex("[0-9a-f]{32}")))
        assertNotEquals(a, WarDrive.newId())
    }
}
