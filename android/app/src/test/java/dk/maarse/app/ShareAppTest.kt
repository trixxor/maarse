package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Test

class ShareAppTest {
    @Test fun fileNameKeepsOnlySafeCharacters() {
        assertEquals("Maarse-0.9.15.apk", ShareApp.fileName("0.9.15"))
        assertEquals("Maarse-1.0-beta-1.apk", ShareApp.fileName("1.0 beta/1"))
        assertEquals("Maarse.apk", ShareApp.fileName(null))
        assertEquals("Maarse.apk", ShareApp.fileName("../"))
    }

    @Test fun fingerprintIsGroupedInFours() {
        val hex = "0123456789abcdef".repeat(4)
        val s = ShareApp.groupFingerprint(hex)
        assertEquals(4, s.lines().size)
        assertEquals("0123 4567 89AB CDEF", s.lines()[0])
        assertEquals(hex.uppercase(), s.filter { it.isLetterOrDigit() })
        assertEquals("AB12 CD34", ShareApp.groupFingerprint("ab:12:cd:34"))
    }

    @Test fun megabytesRoundToWhole() {
        assertEquals(80L, ShareApp.megabytes(80_400_000))
        assertEquals(81L, ShareApp.megabytes(80_500_000))
        assertEquals(0L, ShareApp.megabytes(300_000))
    }

    @Test fun sha256() {
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", ShareApp.sha256Hex(ByteArray(0)))
    }
}
