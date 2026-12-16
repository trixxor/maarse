package dk.maarse.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The active scan: the wire format and the list of who answered. */
class ScanTest {
    private fun answer(first: Int, role: Int, snr: Int, rssi: Int, up: Int, moving: Int = 0) = byteArrayOf(0xc2.toByte()) +
        ByteArray(16) { if (it == 0) first.toByte() else 7 } +
        byteArrayOf(role.toByte(), snr.toByte(), rssi.toByte(), (rssi shr 8).toByte(), up.toByte(), moving.toByte())

    @Test fun theCommandAndTheRepliesAreRead() {
        assertArrayEquals(byteArrayOf(1, 0, 0x48), Cmd.scan())
        // Under a passing name: the 16 bytes of the name follow.
        assertArrayEquals(byteArrayOf(17, 0, 0x48) + ByteArray(16) { 0x5a }, Cmd.scan("5a".repeat(16)))
        assertEquals(Ev.ScanStarted(true, null), decodeEvent(byteArrayOf(0xc3.toByte(), 1)))
        assertEquals(Ev.ScanStarted(false, null), decodeEvent(byteArrayOf(0xc3.toByte(), 0)))
        // With the settings of the radio that sent it, numbers with the least byte first.
        fun le(v: Long, bytes: Int) = ByteArray(bytes) { (v shr (8 * it)).toByte() }
        val settings = le(869_525_000, 4) + le(125_000, 4) + byteArrayOf(9, 5, 22) + le(100, 2) + le(16, 2) + byteArrayOf(0)
        assertEquals(Ev.ScanStarted(true, RadioCfg(869_525_000, 125_000, 9, 5, 22, 100, 16, 0)), decodeEvent(byteArrayOf(0xc3.toByte(), 1) + settings))
        val address = "0a" + "07".repeat(15)
        assertEquals(Ev.ScanAnswer(address, 1, -7, -101, -3, false), decodeEvent(answer(10, 1, -7, -101, -3)))
        assertEquals(true, (decodeEvent(answer(10, 1, -7, -101, -3, moving = 1)) as Ev.ScanAnswer).moving)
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
