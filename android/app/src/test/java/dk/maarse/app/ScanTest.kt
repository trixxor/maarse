package dk.maarse.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The active scan: the wire format and the list of who answered. */
class ScanTest {
    private fun answer(first: Int, role: Int, snr: Int, rssi: Int, up: Int) = byteArrayOf(0xc2.toByte()) +
        ByteArray(16) { if (it == 0) first.toByte() else 7 } + byteArrayOf(role.toByte(), snr.toByte(), rssi.toByte(), (rssi shr 8).toByte(), up.toByte())

    @Test fun theCommandAndTheRepliesAreRead() {
        assertArrayEquals(byteArrayOf(1, 0, 0x48), Cmd.scan())
        assertEquals(Ev.ScanStarted(true), decodeEvent(byteArrayOf(0xc3.toByte(), 1)))
        assertEquals(Ev.ScanStarted(false), decodeEvent(byteArrayOf(0xc3.toByte(), 0)))
        val address = "0a" + "07".repeat(15)
        assertEquals(Ev.ScanAnswer(address, 1, -7, -101, -3), decodeEvent(answer(10, 1, -7, -101, -3)))
        // -128: the answer was to somebody else.
        assertNull((decodeEvent(answer(10, 3, 5, -90, -128)) as Ev.ScanAnswer).upSnr)
    }

    @Test fun theListKeepsOneLineANodeAndTheOnesThatHearUsFirst() {
        val a = ScanNearby.Hit("a", 1, snr = 8, rssi = -80, upSnr = null)
        val b = ScanNearby.Hit("b", 3, snr = -5, rssi = -100, upSnr = -9)
        val c = ScanNearby.Hit("c", 1, snr = 2, rssi = -90, upSnr = 1)
        var list = listOf(a, b, c).fold(emptyList<ScanNearby.Hit>(), ScanNearby::merge)
        assertEquals(listOf("c", "b", "a"), list.map { it.addr })
        // A second answer replaces the first, and an answer to somebody else does not forget how well we were heard.
        list = ScanNearby.merge(list, c.copy(snr = 3, upSnr = null))
        assertEquals(3, list.size)
        assertEquals(c.copy(snr = 3), list.first { it.addr == "c" })
    }
}
