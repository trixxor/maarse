package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The decisions behind driving with Må:rse: the repeater ahead, what is recorded, and what is sent or saved. */
class DriveTest {
    private val here = CarMap.Geo(56.0, 10.0)
    private fun at(name: String, northKm: Double, eastKm: Double) =
        CarMap.Point(name, name, CarMap.Geo(56.0 + northKm / 111.32, 10.0 + eastKm / (111.32 * Math.cos(Math.toRadians(56.0)))))

    @Test fun distanceAndDirectionBetweenPlaces() {
        assertEquals(5.0, Drive.km(here, at("n", 5.0, 0.0).at), 0.05)
        assertEquals(0.0, Drive.bearing(here, at("n", 5.0, 0.0).at), 1.0)
        assertEquals(90.0, Drive.bearing(here, at("e", 0.0, 5.0).at), 1.0)
        assertEquals(270.0, Drive.bearing(here, at("w", 0.0, -5.0).at), 1.0)
    }

    @Test fun theNextRepeaterIsTheNearestOneAhead() {
        val all = listOf(at("behind", -2.0, 0.0), at("far", 9.0, 1.0), at("near", 4.0, -1.0), at("side", 0.1, 3.0))
        val next = Drive.ahead(here, heading = 0f, all)!!
        assertEquals("near", next.point.id)
        assertEquals(4.1, next.km, 0.1)
    }

    @Test fun headingAcrossNorthStillCountsAsAhead() {
        val next = Drive.ahead(here, heading = 350f, listOf(at("a", 3.0, 0.5)))
        assertEquals("a", next?.point?.id)
    }

    @Test fun withoutADirectionOrAnythingAheadThereIsNoNextRepeater() {
        assertNull(Drive.ahead(here, heading = null, listOf(at("n", 4.0, 0.0))))
        assertNull(Drive.ahead(here, heading = 180f, listOf(at("n", 4.0, 0.0))))
        // So close that it is where we are.
        assertNull(Drive.ahead(here, heading = 0f, listOf(at("here", 0.1, 0.0))))
    }

    @Test fun onlyAFreshRadioMeasurementIsRecordedAndEachOnlyOnce() {
        val fresh = Neighbor(1, "aaaaaaaa", snr = -3, rssi = -90, ageS = 4, count = 7)
        val stale = Neighbor(2, "bbbbbbbb", snr = 9, rssi = -60, ageS = 200, count = 3)
        val internet = Neighbor(3, "cccccccc", snr = 10, rssi = 0, ageS = 1, count = 50)
        val seen = HashMap<String, Int>()
        assertEquals(-3, Drive.record(listOf(fresh, stale, internet), seen, windowS = 15)?.snr)
        // The same packets again: nothing new was heard.
        assertNull(Drive.record(listOf(fresh, stale, internet), seen, windowS = 15))
        assertEquals(-7, Drive.record(listOf(fresh.copy(snr = -7, count = 8)), seen, windowS = 15)?.snr)
    }

    private fun point(t: Long, lat: Double, lon: Double, snr: Int) = WarDrive.Point(
        "a".repeat(32), "b".repeat(32), t, lat, lon, PositionSource.From.RADIO, null, "c".repeat(32), snr, -90,
        WarDrive.Radio(869_618, 62_500, 8, 5, 22),
        WarDrive.Equipment(null, WarDrive.Antenna.STICK, null, WarDrive.Placement.ROOF, ""), "android test",
    )

    @Test fun theReportListsEveryPointWithItsQuality() {
        val csv = Drive.report(listOf(point(0, 56.1, 10.2, 4), point(60_000, 56.2, 10.3, -14)), utc = java.util.TimeZone.getTimeZone("UTC"))
        val node = "c".repeat(32)
        assertEquals(
            "time,latitude,longitude,snr_db,quality,rssi_dbm,node,snr_up_db\n" +
                "1970-01-01 00:00:00,56.100000,10.200000,4,strong,-90,$node,\n" +
                "1970-01-01 00:01:00,56.200000,10.300000,-14,weak,-90,$node,\n",
            csv,
        )
    }

    @Test fun theEmergencyTextCarriesThePositionAndSaysWhenItIsUnknown() {
        assertEquals("EMERGENCY! My position: 56.12345, 9.50000", Drive.emergencyText(CarMap.Geo(56.123451, 9.5)))
        assertTrue(Drive.emergencyText(null).contains("not known"))
        assertTrue(Drive.emergencyText(CarMap.Geo(-56.123456, -179.123456)).toByteArray().size <= 142)
    }
}
