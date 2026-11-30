package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** The saved war driving points: they must outlive the app and a half-written line. */
class TripStoreTest {
    @get:Rule val folder = TemporaryFolder()

    private fun point(id: Char, trip: Char) = WarDrive.Point(
        id = id.toString().repeat(32), trip = trip.toString().repeat(32), t = 1_795_000_000_000, lat = 56.1, lon = 10.2,
        from = PositionSource.From.RADIO, accM = null, node = "c".repeat(32), snr = 1, rssi = -80,
        radio = WarDrive.Radio(869_618, 62_500, 8, 5, 22),
        equipment = WarDrive.Equipment(null, WarDrive.Antenna.BUILTIN, null, WarDrive.Placement.INSIDE, ""),
        app = "android test",
    )

    @Test fun pointsSurviveReopening() {
        val file = folder.newFile("points.jsonl")
        TripStore(file).apply { add(point('1', 'a')); add(point('2', 'a')) }
        assertEquals(listOf(point('1', 'a'), point('2', 'a')), TripStore(file).all())
    }

    @Test fun aTornOrForeignLineIsSkipped() {
        val file = folder.newFile("points.jsonl")
        TripStore(file).add(point('1', 'a'))
        file.appendText("not json\n{\"id\":\"x\"}\n{\"id\":\"2222")
        val store = TripStore(file)
        assertEquals(listOf(point('1', 'a')), store.all())
        // A new point after a torn line must not be glued to it.
        store.add(point('3', 'a'))
        assertEquals(listOf(point('1', 'a'), point('3', 'a')), TripStore(file).all())
    }

    @Test fun removeAndDeleteTrip() {
        val file = folder.newFile("points.jsonl")
        val store = TripStore(file)
        listOf(point('1', 'a'), point('2', 'a'), point('3', 'b')).forEach(store::add)
        assertEquals(2, store.trip("a".repeat(32)).size)
        store.remove(setOf("1".repeat(32)))
        assertEquals(listOf(point('2', 'a'), point('3', 'b')), TripStore(file).all())
        store.deleteTrip("a".repeat(32))
        assertEquals(listOf(point('3', 'b')), TripStore(file).all())
    }
}
