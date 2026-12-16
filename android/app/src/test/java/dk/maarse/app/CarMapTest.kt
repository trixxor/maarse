package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The arithmetic behind the car map: where things are drawn, coverage cells and what may be shown. */
class CarMapTest {
    private val here = CarMap.Geo(56.9, 9.5)
    private val view = CarMap.View(here, metresPerPixel = 10.0, centerX = 400f, centerY = 300f)

    private fun spot(lat: Double, lon: Double, snr: Int) = History.Spot(0, (lat * 1e6).toInt(), (lon * 1e6).toInt(), snr)

    @Test fun theCentreIsDrawnInTheMiddleAndNorthIsUp() {
        assertEquals(400f, view.x(here.lon), 0.01f)
        assertEquals(300f, view.y(here.lat), 0.01f)
        // 1000 m north is 100 pixels up (within the map projection's round earth).
        assertEquals(200f, view.y(here.lat + 1000 / CarMap.METRES_PER_DEGREE_LAT), 1f)
        assertTrue(view.x(here.lon + 0.01) > 400f)
    }

    @Test fun draggingTheMapMovesWhatIsInTheMiddle() {
        val lon = 9.52
        val lat = 56.91
        val dx = view.x(lon) - 400f
        val dy = view.y(lat) - 300f
        val moved = view.panned(dx, dy)
        assertEquals(400f, moved.x(lon), 1f)
        assertEquals(300f, moved.y(lat), 1f)
    }

    @Test fun zoomingStaysWithinItsLimits() {
        assertEquals(5.0, view.zoomed(2f).metresPerPixel, 1e-9)
        assertEquals(CarMap.CLOSEST, view.zoomed(1e6f).metresPerPixel, 1e-9)
        assertEquals(CarMap.FARTHEST, view.zoomed(1e-6f).metresPerPixel, 1e-9)
        assertEquals(10.0, view.zoomed(0f).metresPerPixel, 1e-9)
    }

    @Test fun theScaleBarIsARoundLengthThatFits() {
        assertEquals(1000, CarMap.scaleMetres(10.0, maxPixels = 150f))
        assertEquals(200, CarMap.scaleMetres(2.0, maxPixels = 150f))
    }

    @Test fun nearbySpotsShareOneCellThatKeepsTheBestSignal() {
        val cells = CarMap.cells(listOf(spot(56.9000, 9.5000, -12), spot(56.90001, 9.50001, 4)), radiusM = 200.0)
        assertEquals(1, cells.size)
        assertEquals(4, cells.single().snr)
    }

    @Test fun spotsFarApartGetCellsOfTheirOwnCloseToThem() {
        val cells = CarMap.cells(listOf(spot(56.90, 9.50, 1), spot(56.95, 9.50, -3)), radiusM = 200.0)
        assertEquals(2, cells.size)
        val low = cells.minByOrNull { it.centre.lat }!!
        assertEquals(56.90, low.centre.lat, 0.002)
        assertEquals(9.50, low.centre.lon, 0.004)
    }

    @Test fun signalQualityUsesTheSameLimitsAsThePhoneMap() {
        assertEquals("never smaller than a measurement field", 400.0, CarMap.cellRadius(0.2, 38f), 0.0)
        assertEquals(1600.0, CarMap.cellRadius(30.0, 38f), 0.0)
        assertEquals(6400.0, CarMap.cellRadius(1000.0, 38f), 0.0)
        assertEquals(CarMap.Quality.SILENT, CarMap.quality(CarMap.SILENT))
        assertEquals(CarMap.Quality.STRONG, CarMap.quality(0))
        assertEquals(CarMap.Quality.MEDIUM, CarMap.quality(-1))
        assertEquals(CarMap.Quality.MEDIUM, CarMap.quality(-10))
        assertEquals(CarMap.Quality.WEAK, CarMap.quality(-11))
    }

    @Test fun onlyARecentRadioMeasurementCountsAsTheStrongestSignal() {
        val internet = Neighbor(1, "aaaaaaaa", snr = 10, rssi = 0, ageS = 1, count = 9)
        val old = Neighbor(2, "bbbbbbbb", snr = 8, rssi = -60, ageS = 3600, count = 2)
        val radio = Neighbor(3, "cccccccc", snr = -4, rssi = -101, ageS = 30, count = 5)
        assertEquals(radio, CarMap.strongest(listOf(internet, old, radio)))
        assertNull(CarMap.strongest(listOf(internet, old)))
    }

    @Test fun coverageIsShownOnlyWhenTheRadioIsTheNode() {
        assertTrue(CarMap.coverageTrusted(Mode.BLE))
        assertEquals(false, CarMap.coverageTrusted(Mode.PHONE))
        assertEquals(false, CarMap.coverageTrusted(Mode.REMOTE))
    }

    @Test fun aTapFindsTheNearestPointWithinReach() {
        val a = CarMap.Point("a", "A", CarMap.Geo(here.lat, here.lon))
        val b = CarMap.Point("b", "B", CarMap.Geo(here.lat + 0.01, here.lon))
        assertEquals("a", CarMap.hit(listOf(a, b), view, 410f, 305f, reach = 40f)?.id)
        assertNull(CarMap.hit(listOf(a, b), view, 700f, 300f, reach = 40f))
    }
}
