package dk.maarse.app

import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.util.zip.Deflater

/**
 * Putting firmware on a radio over a USB cable: the two protocols, free of Android so they can be tested.
 * ESP32-S3 boards are written through the chip's ROM loader, nRF52840 boards through their UF2 bootloader.
 * The same boards and files as the web flasher (maarse-client/flash.html).
 */
class FlashBoard(val id: String, val name: String, val esp: Boolean, val gateway: Boolean = false, val flashMb: Int = 16) {
    val file = "maarse-$id." + if (esp) "bin" else "uf2"

    companion object {
        val ALL = listOf(
            FlashBoard("heltec-v4", "Heltec WiFi LoRa 32 V4", true),
            FlashBoard("xiao-esp32s3", "Seeed XIAO ESP32-S3 + Wio-SX1262", true, flashMb = 8),
            FlashBoard("heltec-v4-gateway", "Heltec V4 MeshCore gateway (OLED)", true, gateway = true),
            FlashBoard("heltec-v4-tft-gateway", "Heltec V4 MeshCore gateway (TFT)", true, gateway = true),
            FlashBoard("xiao-nrf52840", "Seeed XIAO nRF52840 + Wio-SX1262", false),
            FlashBoard("wismesh-tag", "RAK WisMesh Tag", false),
        )
    }
}

/** A problem the person can be told about, in English (translated where it is shown). */
class FlashError(message: String) : Exception(message)

private fun le32(vararg v: Long): ByteArray = ByteArray(v.size * 4) { i -> (v[i / 4] shr (8 * (i % 4))).toByte() }
private fun ByteArray.u8(o: Int) = this[o].toInt() and 0xff
private fun ByteArray.u16(o: Int) = u8(o) or (u8(o + 1) shl 8)
private fun ByteArray.u32(o: Int): Long = u16(o).toLong() or (u16(o + 2).toLong() shl 16)

fun md5Hex(b: ByteArray): String = MessageDigest.getInstance("MD5").digest(b).joinToString("") { "%02x".format(it) }

// ---------- ESP32-S3 ----------

/** The serial port as the ROM loader needs it. */
interface SerialIo {
    fun write(data: ByteArray)

    /** Whatever has arrived, waiting at most [timeoutMs]; empty when nothing did. */
    fun read(timeoutMs: Int): ByteArray
    fun lines(dtr: Boolean, rts: Boolean)
    fun pause(ms: Long) = Thread.sleep(ms)
}

/** The image as written: the released file is padded with 0xFF to the full flash, only the used sectors go on. */
fun trimEspImage(image: ByteArray): ByteArray {
    var end = image.size
    while (end > 0 && image[end - 1] == 0xff.toByte()) end--
    return image.copyOf(minOf(image.size, (end + 4095) / 4096 * 4096))
}

/** A whole image (boot loader, partition table and program), not the program alone; null when it is. */
fun espImageProblem(b: ByteArray): String? = when {
    b.size < 0x20000 || b[0] != 0xE9.toByte() || b[0x8000] != 0xAA.toByte() || b[0x8001] != 0x50.toByte() ->
        "This is not a complete firmware file for this board."
    else -> null
}

private const val PARTITIONS = 0x8000
private const val PARTITIONS_LEN = 0xC00

/** Where the image keeps its settings (the NVS partition), or null. */
fun nvsArea(image: ByteArray): IntRange? {
    var o = PARTITIONS
    while (o + 32 <= minOf(image.size, PARTITIONS + PARTITIONS_LEN)) {
        if (image[o] != 0xAA.toByte() || image[o + 1] != 0x50.toByte()) break
        if (image[o + 2] == 1.toByte() && image[o + 3] == 2.toByte()) {
            val start = image.u32(o + 4).toInt()
            val end = start + image.u32(o + 8).toInt()
            return if (start > 0 && end < image.size) start until end else null
        }
        o += 32
    }
    return null
}

fun slip(p: ByteArray): ByteArray {
    val o = ByteArrayOutputStream(p.size + 16)
    o.write(0xC0)
    for (b in p) when (b) {
        0xC0.toByte() -> { o.write(0xDB); o.write(0xDC) }
        0xDB.toByte() -> { o.write(0xDB); o.write(0xDD) }
        else -> o.write(b.toInt())
    }
    o.write(0xC0)
    return o.toByteArray()
}

/** The ESP32-S3 ROM loader (no helper program is sent to the chip). */
class EspRom(private val io: SerialIo) {
    private var pending = ByteArray(0)
    private var attached = false

    /** Restart the chip into its loader over the native USB port's control lines. */
    fun enterLoader() {
        for ((dtr, rts, wait) in listOf(
            Triple(false, false, 100L), Triple(true, false, 100L), Triple(true, true, 0L),
            Triple(false, true, 100L), Triple(false, false, 300L),
        )) { io.lines(dtr, rts); io.pause(wait) }
    }

    fun restart() {
        io.lines(false, true); io.pause(100); io.lines(false, false)
    }

    private fun frame(deadline: Long): ByteArray? {
        while (true) {
            val a = pending.indexOf(0xC0.toByte())
            if (a >= 0) {
                var b = a + 1
                while (b < pending.size && pending[b] != 0xC0.toByte()) b++
                if (b < pending.size) {
                    if (b == a + 1) { pending = pending.copyOfRange(b, pending.size); continue }
                    val raw = pending.copyOfRange(a + 1, b)
                    pending = pending.copyOfRange(b + 1, pending.size)
                    return unslip(raw)
                }
            }
            val left = deadline - System.currentTimeMillis()
            if (left <= 0) return null
            val got = io.read(minOf(left, 100).toInt())
            if (got.isNotEmpty()) pending += got
        }
    }

    private fun unslip(b: ByteArray): ByteArray {
        val o = ByteArrayOutputStream(b.size)
        var i = 0
        while (i < b.size) {
            if (b[i] == 0xDB.toByte() && i + 1 < b.size) { o.write(if (b[i + 1] == 0xDC.toByte()) 0xC0 else 0xDB); i += 2 }
            else o.write(b[i++].toInt())
        }
        return o.toByteArray()
    }

    /** Send a command and return what it answers, without the status bytes. */
    private fun command(op: Int, data: ByteArray, check: Int = 0, timeoutMs: Long = 3000): ByteArray {
        val head = byteArrayOf(0, op.toByte(), data.size.toByte(), (data.size shr 8).toByte()) + le32(check.toLong())
        io.write(slip(head + data))
        val deadline = System.currentTimeMillis() + timeoutMs
        while (true) {
            val f = frame(deadline) ?: throw FlashError("The board stopped answering.")
            if (f.size >= 8 && f[0] == 1.toByte() && f.u8(1) == op) {
                val body = f.copyOfRange(8, f.size)
                if (body.size < 4) return body
                if (body[body.size - 4] != 0.toByte()) throw FlashError("The board reported a write error.")
                return body.copyOf(body.size - 4)
            }
        }
    }

    fun sync() {
        val hello = byteArrayOf(0x07, 0x07, 0x12, 0x20) + ByteArray(32) { 0x55 }
        repeat(10) {
            try {
                command(0x08, hello, timeoutMs = 300)
                // The loader answers a sync several times: let them pass.
                io.pause(100)
                while (io.read(20).isNotEmpty()) Unit
                pending = ByteArray(0)
                return
            } catch (_: FlashError) {
            }
        }
        throw FlashError("The board does not answer. Hold BOOT, press RST once, let go of BOOT and try again.")
    }

    private fun sumOnBoard(offset: Int, size: Int) =
        String(command(0x13, le32(offset.toLong(), size.toLong(), 0, 0), timeoutMs = 60_000), Charsets.US_ASCII).lowercase()

    /** Checks the chip and gets the flash ready to be written. */
    private fun attach() {
        if (attached) return
        val info = command(0x14, ByteArray(0))
        if (info.size >= 16 && info.u32(12) != 9L) throw FlashError("This is not an ESP32-S3 board.")
        command(0x0D, ByteArray(8))
        command(0x0B, le32(0, 16L * 1024 * 1024, 65536, 4096, 256, 0xffff))
        attached = true
    }

    /**
     * Erase all [size] bytes of the flash: every partition and everything outside them. The loader without its
     * helper program has no command for that, so the whole flash is written empty (0xFF, which packs to almost
     * nothing) a megabyte at a time and checked on the chip.
     */
    fun eraseAll(size: Int, progress: (Float) -> Unit) {
        attach()
        val empty = ByteArray(1 shl 20) { 0xff.toByte() }
        val parts = size / empty.size
        for (i in 0 until parts) writePart(i * empty.size, empty) { progress((i + it) / parts) }
    }

    /**
     * Write [image] at address 0, compressed, and check what is on the chip afterwards. With [keepSettings] the
     * settings partition is left as it is when the board already has this layout; true when it was kept.
     */
    fun write(image: ByteArray, keepSettings: Boolean = false, progress: (Float) -> Unit): Boolean {
        attach()
        val keep = nvsArea(image)?.takeIf {
            keepSettings && sumOnBoard(PARTITIONS, PARTITIONS_LEN) == md5Hex(image.copyOfRange(PARTITIONS, PARTITIONS + PARTITIONS_LEN))
        }
        val parts = if (keep == null) listOf(0 to image)
        else listOf(0 to image.copyOfRange(0, keep.first), keep.last + 1 to image.copyOfRange(keep.last + 1, image.size))
        val total = parts.sumOf { it.second.size }.toFloat()
        var before = 0
        for ((offset, data) in parts) {
            writePart(offset, data) { progress((before + it * data.size) / total) }
            before += data.size
        }
        return keep != null
    }

    private fun writePart(offset: Int, data: ByteArray, progress: (Float) -> Unit) {
        val block = 0x400
        val zipped = deflate(data)
        val blocks = (zipped.size + block - 1) / block
        val size = ((data.size + block - 1) / block * block).toLong()
        command(0x10, le32(size, blocks.toLong(), block.toLong(), offset.toLong(), 0), timeoutMs = 90_000)
        for (i in 0 until blocks) {
            val part = zipped.copyOfRange(i * block, minOf((i + 1) * block, zipped.size))
            var check = 0xEF
            for (b in part) check = check xor (b.toInt() and 0xff)
            command(0x11, le32(part.size.toLong(), i.toLong(), 0, 0) + part, check, timeoutMs = 40_000)
            progress((i + 1f) / blocks)
        }
        if (sumOnBoard(offset, data.size) != md5Hex(data)) throw FlashError("The check after writing failed. Try again.")
    }

    private fun deflate(data: ByteArray): ByteArray {
        val d = Deflater(9)
        d.setInput(data)
        d.finish()
        val out = ByteArrayOutputStream()
        val buf = ByteArray(65536)
        while (!d.finished()) out.write(buf, 0, d.deflate(buf))
        d.end()
        return out.toByteArray()
    }
}

// ---------- nRF52840: the UF2 drive ----------

/** A drive read and written in sectors of 512 bytes. */
interface Sectors {
    fun read(sector: Long): ByteArray
    fun write(sector: Long, data: ByteArray)
}

private const val NRF_FAMILY = 0xADA52840L
private const val NRF_GUARD = 0x1000L

// "Erase everything": the bootloader refuses blocks for the data area (0xEA000 and up), so the file carries a
// request in the swap state page, and the boot guard in the same file erases at the next start. The numbers are
// those of maarse_nrfboot::map (checked by tools/flash_wipe_test.mjs).
private const val NRF_WIPE_MARK = 0x2FF0L
private const val NRF_WIPE_MAGIC = "MaarseWipeAll-01"

/** A copy of the UF2 [file] with the request in it, or null when its boot guard cannot carry it out. */
fun uf2Wipe(file: ByteArray): ByteArray? {
    val blocks = (0..file.size - 512 step 512).filter { file.u32(it + 16) == 256L }.associateBy { file.u32(it + 12) }
    val guard = ByteArray(0x1000) { 0 }
    for (a in 0 until 0x1000 step 256) blocks[NRF_GUARD + a]?.let { file.copyInto(guard, a, it + 32, it + 288) }
    val page = blocks[NRF_WIPE_MARK - NRF_WIPE_MARK % 256] ?: return null
    if (!String(guard, Charsets.ISO_8859_1).contains(NRF_WIPE_MAGIC)) return null
    val out = file.copyOf()
    NRF_WIPE_MAGIC.toByteArray().copyInto(out, page + 32 + (NRF_WIPE_MARK % 256).toInt())
    return out
}

fun uf2Problem(file: ByteArray): String? {
    if (file.isEmpty() || file.size % 512 != 0) return "This is not a complete firmware file for this board."
    for (o in file.indices step 512) {
        if (file.u32(o) != 0x0A324655L || file.u32(o + 4) != 0x9E5D5157L || file.u32(o + 28) != NRF_FAMILY)
            return "This is not a complete firmware file for this board."
    }
    return null
}

fun uf2Start(file: ByteArray): Long = (file.indices step 512).minOf { file.u32(it + 12) }

/** Where things are on the bootloader's small FAT drive. */
private class Layout(val rootStart: Long, val rootSectors: Int, val dataStart: Long, val perCluster: Int)

private fun layout(drive: Sectors): Layout {
    val b = drive.read(0)
    if (b.u8(510) != 0x55 || b.u8(511) != 0xAA || b.u16(11) != 512) throw FlashError("This is not the bootloader drive of an nRF52840 board.")
    val root = b.u16(14) + b.u8(16) * b.u16(22).toLong()
    val rootSectors = (b.u16(17) * 32 + 511) / 512
    return Layout(root, rootSectors, root + rootSectors, b.u8(13))
}

/** The text of INFO_UF2.TXT: which bootloader and board this is. */
fun uf2Info(drive: Sectors): String {
    val l = layout(drive)
    for (s in 0 until l.rootSectors) {
        val dir = drive.read(l.rootStart + s)
        for (o in 0 until 512 step 32) {
            if (String(dir, o, 11, Charsets.US_ASCII) != "INFO_UF2TXT") continue
            val first = dir.u16(o + 26)
            val size = minOf(dir.u32(o + 28).toInt(), 512)
            return String(drive.read(l.dataStart + (first - 2L) * l.perCluster), 0, size, Charsets.US_ASCII)
        }
    }
    throw FlashError("This is not the bootloader drive of an nRF52840 board.")
}

/** Why [file] must not go onto the board that says [info], or null. */
fun uf2Refusal(board: FlashBoard, file: ByteArray, info: String): String? {
    val boardId = Regex("Board-ID:\\s*(\\S+)").find(info)?.groupValues?.get(1).orEmpty().lowercase()
    if (board.id == "xiao-nrf52840" && (boardId.contains("rak") || boardId.contains("wismesh")) ||
        board.id == "wismesh-tag" && boardId.contains("xiao")
    ) return "The plugged in board is another kind than the one you chose."
    val start = uf2Start(file)
    val version = Regex("UF2 Bootloader\\s+v?(\\d+)\\.(\\d+)\\.(\\d+)").find(info)?.destructured
    if (start == NRF_GUARD) {
        if (version != null) {
            val (a, b, c) = version
            if (a.toLong() * 1_000_000 + b.toLong() * 1000 + c.toLong() < 4001)
                return "This board has an old bootloader. It needs version 0.4.1 or newer."
        }
    } else if ((start == 0x26000L || start == 0x27000L) && Regex("SoftDevice:\\s*not found", RegexOption.IGNORE_CASE).containsMatchIn(info)) {
        return "This firmware file is too old for this board."
    }
    return null
}

/**
 * Copy a UF2 file onto the drive. The bootloader takes each 512 byte block by what is in it, whatever sector it lands
 * on, and restarts after the last one, so the answer to the very last write may never come.
 */
fun uf2Write(drive: Sectors, file: ByteArray, progress: (Float) -> Unit) {
    // Past the drive's own small files, where nothing is read back.
    val from = layout(drive).dataStart + 1000
    val blocks = file.size / 512
    val step = 8
    var i = 0
    while (i < blocks) {
        val n = minOf(step, blocks - i)
        try {
            drive.write(from + i, file.copyOfRange(i * 512, (i + n) * 512))
        } catch (e: FlashError) {
            if (i + n < blocks) throw e
        }
        i += n
        progress(i.toFloat() / blocks)
    }
}
