package dk.maarse.app

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The same known points as tools/regions_dk_test.mjs (web client). */
class RegionLookupTest {
    private val data = RegionLookup.parse(
        listOf("../../maarse-client/regions-dk.json", "../maarse-client/regions-dk.json").map(::File).first { it.isFile }.readText(),
    )

    private fun at(lat: Double, lon: Double) = RegionLookup.regionOf(lat, lon, data)

    @Test fun danishCities() {
        assertEquals("nordjylland", at(57.048, 9.919))
        assertEquals("midtjylland", at(56.157, 10.211))
        assertEquals("syddanmark", at(55.403, 10.402))
        assertEquals("sjaelland", at(55.642, 12.080))
        assertEquals("hovedstaden", at(55.676, 12.568))
        assertEquals("hovedstaden", at(55.100, 14.700)) // Ronne on Bornholm
        assertEquals("syddanmark", at(55.476, 8.459))
        assertEquals("midtjylland", at(55.815, 10.598)) // Samso
        assertEquals("sjaelland", at(55.50, 12.25)) // harbour: nearest border within 3 km
    }

    @Test fun outsideDenmarkSuggestsNothing() {
        assertNull(at(53.55, 9.99)) // Hamburg
        assertNull(at(54.78, 9.43)) // Flensburg
        assertNull(at(55.605, 13.0)) // Malmo
        assertNull(at(Double.NaN, 10.0))
    }
}
