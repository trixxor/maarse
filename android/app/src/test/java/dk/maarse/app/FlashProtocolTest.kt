package dk.maarse.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class FlashProtocolTest {
    private fun put(b: ByteArray, o: Int, v: Long, n: Int = 4) {
        for (i in 0 until n) b[o + i] = (v shr (8 * i)).toByte()
    }

    private fun uf2(blocks: Int, start: Long = 0x1000) = ByteArray(blocks * 512).also { f ->
        for (i in 0 until blocks) {
            put(f, i * 512, 0x0A324655L); put(f, i * 512 + 4, 0x9E5D5157L)
            put(f, i * 512 + 12, start + i * 256); put(f, i * 512 + 28, 0xADA52840L)
        }
    }

    /** A bootloader drive as ghostfat lays it out: boot sector, two FATs of 2 sectors, one root sector, then files. */
    private class Disk(info: String) : Sectors {
        val written = mutableListOf<Pair<Long, Int>>()
        private val sectors = mutableMapOf<Long, ByteArray>()

        init {
            val boot = ByteArray(512)
            boot[510] = 0x55; boot[511] = 0xAA.toByte()
            boot[12] = 2; boot[13] = 1; boot[14] = 1; boot[16] = 2; boot[17] = 16; boot[22] = 2
            sectors[0] = boot
            val root = ByteArray(512)
            "INFO_UF2TXT".toByteArray().copyInto(root, 32)
            root[32 + 26] = 2; root[32 + 28] = info.length.toByte()
            sectors[5] = root
            sectors[6] = info.toByteArray().copyOf(512)
        }

        override fun read(sector: Long) = sectors[sector] ?: ByteArray(512)
        override fun write(sector: Long, data: ByteArray) { written.add(sector to data.size) }
    }

    @Test fun slipEscapesTheFrameBytes() {
        assertArrayEquals(
            byteArrayOf(0xC0.toByte(), 1, 0xDB.toByte(), 0xDC.toByte(), 0xDB.toByte(), 0xDD.toByte(), 0xC0.toByte()),
            slip(byteArrayOf(1, 0xC0.toByte(), 0xDB.toByte())),
        )
    }

    @Test fun thePaddingOfTheReleasedImageIsNotWritten() {
        val image = ByteArray(64 * 1024) { 0xff.toByte() }.also { it[4100] = 1 }
        assertEquals(8192, trimEspImage(image).size)
    }

    @Test fun theProgramAloneIsNotAWholeImage() {
        assertNotNull(espImageProblem(ByteArray(0x30000).also { it[0] = 0xE9.toByte() }))
        assertNull(espImageProblem(ByteArray(0x30000).also { it[0] = 0xE9.toByte(); it[0x8000] = 0xAA.toByte(); it[0x8001] = 0x50 }))
    }

    @Test fun uf2FilesAreChecked() {
        assertNull(uf2Problem(uf2(3)))
        assertNotNull(uf2Problem(ByteArray(1024)))
        assertNotNull(uf2Problem(uf2(3).copyOf(1000)))
        assertEquals(0x1000L, uf2Start(uf2(3)))
    }

    @Test fun theBoardIsReadAndAWrongOneRefused() {
        val info = "UF2 Bootloader 0.6.1\r\nBoard-ID: nRF52840-SeeedXiao-v1\r\nSoftDevice: not found\r\n"
        assertEquals(info, uf2Info(Disk(info)))
        val xiao = FlashBoard.ALL.first { it.id == "xiao-nrf52840" }
        val tag = FlashBoard.ALL.first { it.id == "wismesh-tag" }
        assertNull(uf2Refusal(xiao, uf2(1), info))
        assertNotNull(uf2Refusal(tag, uf2(1), info))
        assertNotNull(uf2Refusal(xiao, uf2(1), info.replace("0.6.1", "0.3.0")))
        assertNotNull(uf2Refusal(xiao, uf2(1, 0x27000), info))
    }

    @Test fun everyBlockIsWrittenPastTheDrivesOwnFiles() {
        val disk = Disk("x")
        var last = 0f
        uf2Write(disk, uf2(19)) { last = it }
        assertEquals(listOf(1006L to 4096, 1014L to 4096, 1022L to 1536), disk.written)
        assertEquals(1f, last)
    }

    /** A file as maarse-uf2 makes it: from the guard up, past the swap state page. */
    private fun firmware(canErase: Boolean) = uf2(40).also { f ->
        for (i in 0 until 40) { put(f, i * 512 + 16, 256); f.fill(0xff.toByte(), i * 512 + 32, i * 512 + 288) }
        // In the guard's page, across a block boundary.
        if (canErase) {
            val magic = "MaarseWipeAll-01".toByteArray()
            magic.copyInto(f, 3 * 512 + 32 + 248, 0, 8)
            magic.copyInto(f, 4 * 512 + 32, 8, 16)
        }
    }

    @Test fun theEraseRequestGoesInTheSwapStatePageAlone() {
        val file = firmware(true)
        val out = uf2Wipe(file)!!
        val at = out.indices.filter { out[it] != file[it] }.map { file.addressOf(it) }
        // maarse_nrfboot::map::WIPE_MARK
        assertEquals((0x2FF0L until 0x3000L).toList(), at)
        assertNull(uf2Wipe(firmware(false)))
        assertNull(uf2Wipe(uf2(3)))
    }

    private fun ByteArray.addressOf(i: Int): Long {
        val block = i - i % 512
        val start = (0..3).fold(0L) { v, k -> v or ((this[block + 12 + k].toLong() and 0xff) shl (8 * k)) }
        return start + i % 512 - 32
    }

    @Test fun erasingAnEspWritesAllOfItsFlashEmpty() {
        val flash = ByteArray(2 shl 20) { 0xff.toByte() }
        val rom = Board(flash, flash)
        EspRom(rom).eraseAll(flash.size) {}
        assertEquals(listOf(0, 1 shl 20), rom.begins)
    }

    @Test fun aGatewaysSettingsAreLeftAlone() {
        val image = ByteArray(0x20000) { (it % 5).toByte() }
        // One settings partition at 0x9000, 0x5000 long.
        image.fill(0, 0x8000, 0x8C00)
        image[0x8000] = 0xAA.toByte(); image[0x8001] = 0x50; image[0x8002] = 1; image[0x8003] = 2
        put(image, 0x8004, 0x9000); put(image, 0x8008, 0x5000)
        assertEquals(0x9000 until 0xE000, nvsArea(image))
        val flash = image.copyOf().also { it.fill(7, 0x9000, 0xE000) }
        val rom = Board(flash, image)
        assertEquals(true, EspRom(rom).write(image, keepSettings = true) {})
        assertEquals(listOf(0, 0xE000), rom.begins)
        // Another layout on the board: everything is written.
        val other = Board(ByteArray(0x20000), image)
        assertEquals(false, EspRom(other).write(image, keepSettings = true) {})
        assertEquals(listOf(0), other.begins)
    }

    /** A loader whose checksums are those of what is in [flash] before writing and of [image] after. */
    private class Board(private val flash: ByteArray, private val image: ByteArray) : SerialIo {
        val begins = mutableListOf<Int>()
        private var answer = ByteArray(0)

        private fun word(d: ByteArray, o: Int) = (0..3).fold(0) { v, i -> v or ((d[o + i].toInt() and 0xff) shl (8 * i)) }

        override fun write(data: ByteArray) {
            val op = data[2].toInt() and 0xff
            var text = ByteArray(0)
            // Frames here carry no escaped bytes in the fields that are read.
            if (op == 0x10) begins.add(word(data, 9 + 12))
            if (op == 0x13) {
                val from = word(data, 9)
                val src = if (begins.isEmpty()) flash else image
                text = md5Hex(src.copyOfRange(from, from + word(data, 13))).toByteArray()
            }
            val body = text + ByteArray(4)
            answer += slip(byteArrayOf(1, op.toByte(), body.size.toByte(), 0, 0, 0, 0, 0) + body)
        }

        override fun read(timeoutMs: Int) = answer.also { answer = ByteArray(0) }
        override fun lines(dtr: Boolean, rts: Boolean) = Unit
        override fun pause(ms: Long) = Unit
    }

    @Test fun theReleaseListIsRead() {
        val sum = "a".repeat(64)
        assertEquals(mapOf("maarse-x.bin" to sum, "maarse-y.uf2" to sum), FirmwareLibrary.sums("$sum  maarse-x.bin\n$sum *maarse-y.uf2\nnot a line\n"))
        assertEquals("0.9.24", FirmwareLibrary.versionIn("https://github.com/trixxor/maarse/releases/download/v0.9.24/SHA256SUMS"))
        assertEquals("", FirmwareLibrary.versionIn(null))
    }

    /** A loader that answers every command with success, as the ESP32-S3 ROM frames it. */
    private class Rom(private val md5: String) : SerialIo {
        val ops = mutableListOf<Int>()
        private var answer = ByteArray(0)

        override fun write(data: ByteArray) {
            val op = data[2].toInt() and 0xff
            ops.add(op)
            val body = (if (op == 0x13) md5.toByteArray() else ByteArray(0)) + ByteArray(4)
            answer += slip(byteArrayOf(1, op.toByte(), body.size.toByte(), 0, 0, 0, 0, 0) + body)
        }

        override fun read(timeoutMs: Int) = answer.also { answer = ByteArray(0) }
        override fun lines(dtr: Boolean, rts: Boolean) = Unit
        override fun pause(ms: Long) = Unit
    }

    @Test fun anImageIsWrittenAndChecked() {
        val image = ByteArray(8192) { (it % 7).toByte() }
        val rom = Rom(md5Hex(image))
        EspRom(rom).write(image) {}
        assertEquals(listOf(0x14, 0x0D, 0x0B, 0x10, 0x11, 0x13), rom.ops.distinct())
    }

    @Test(expected = FlashError::class) fun aWrongSumIsAnError() {
        EspRom(Rom("0".repeat(32))).write(ByteArray(4096)) {}
    }
}
