package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CarBoardTest {
    private fun place(rows: Int, room: Float, columns: Int) = CarBoard.place(List(rows) { 46f }, room, 6f, 32f, columns)

    @Test
    fun rowsThatFitAreStacked() {
        assertEquals(listOf(CarBoard.Place(0, 0f), CarBoard.Place(0, 52f)), place(2, 98f, 1))
    }

    @Test
    fun theLastColumnKeepsRoomToSayWhatIsLeftOut() {
        // Three rows would fit 150, but then the fourth could not be mentioned.
        assertEquals(2, place(4, 150f, 1).size)
    }

    @Test
    fun aFullColumnGoesOnInTheNext() {
        val places = place(5, 160f, 2)
        assertEquals(listOf(0, 0, 0, 1, 1), places.map { it.column })
        assertEquals(0f, places[3].top, 0f)
    }

    @Test
    fun nothingFitsWithoutRoom() {
        assertEquals(emptyList<CarBoard.Place>(), place(3, 20f, 2))
    }

    @Test
    fun aHostsOwnMainsPowerIsNotARadios() {
        assertFalse(radioReportsPower(mapOf(82 to 1), Mode.PHONE))
        assertTrue(radioReportsPower(mapOf(82 to 1), Mode.BLE))
        assertTrue(radioReportsPower(mapOf(82 to 0, 49 to 3900), Mode.PHONE))
    }
}
