package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Whose GPS the app uses: the radio's when it has a position, otherwise the phone's if the person allows it. */
class PositionSourceTest {
    private val radio = CarMap.Geo(56.0, 10.0)
    private val phone = CarMap.Geo(57.0, 9.0)

    @Test fun theRadiosPositionWins() {
        assertEquals(PositionSource.Fix(radio, PositionSource.From.RADIO), PositionSource.choose(radio, phone, usePhone = true))
        assertEquals(PositionSource.Fix(radio, PositionSource.From.RADIO), PositionSource.choose(radio, phone, usePhone = false))
    }

    @Test fun thePhoneStandsInOnlyWhenChosen() {
        assertEquals(PositionSource.Fix(phone, PositionSource.From.PHONE), PositionSource.choose(null, phone, usePhone = true))
        assertNull(PositionSource.choose(null, phone, usePhone = false))
        assertNull(PositionSource.choose(null, null, usePhone = true))
    }

    /** The radio sends a full frame (it starts with key 1) and then its position, only while it has one. */
    @Test fun aLostFixDoesNotHangOn() {
        val had = mapOf(1 to 5, 105 to 3, 116 to 560_000_000, 117 to 100_000_000)
        val next = PositionSource.mergeStats(had, listOf(1 to 20, 105 to 2))
        assertNull(PositionSource.radio(next))
        val again = PositionSource.mergeStats(next, listOf(116 to 570_000_000, 117 to 90_000_000))
        assertEquals(CarMap.Geo(57.0, 9.0), PositionSource.radio(again))
    }

    @Test fun otherStatusValuesStayBetweenFrames() {
        val next = PositionSource.mergeStats(mapOf(1 to 5, 2 to 7, 61 to 8, 105 to 3), listOf(1 to 20))
        assertEquals(mapOf(1 to 20, 61 to 8, 105 to 3), next)
        assertEquals(mapOf(1 to 20, 61 to 8, 105 to 3, 4 to 2), PositionSource.mergeStats(next, listOf(4 to 2)))
    }

    @Test fun aClosedConnectionForgetsThePosition() {
        assertEquals(mapOf(105 to 3), PositionSource.forget(mapOf(105 to 3, 116 to 1, 117 to 2)))
    }

    @Test fun theRadiosPositionComesFromItsStatus() {
        assertEquals(CarMap.Geo(56.1234567, -9.5), PositionSource.radio(mapOf(116 to 561_234_567, 117 to -95_000_000)))
        assertNull(PositionSource.radio(mapOf(116 to 561_234_567)))
        // Zero in both is "no position".
        assertNull(PositionSource.radio(mapOf(116 to 0, 117 to 0)))
        assertNull(PositionSource.radio(emptyMap()))
    }
}
