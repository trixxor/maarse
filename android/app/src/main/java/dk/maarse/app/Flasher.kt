package dk.maarse.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbEndpoint
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.os.Build
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.security.MessageDigest

/**
 * "New radio by cable": fetch the newest firmware and put it on the board in the phone's USB port.
 * Runs outside the screen, so turning the phone or leaving the page does not stop a write half way.
 */
object Flasher {
    private const val ACTION = "dk.maarse.app.FLASH_USB"

    /** [step] and [error] are English texts, translated by the screen. */
    data class State(val busy: Boolean = false, val step: String = "", val progress: Float = -1f, val done: Boolean = false, val error: String = "")

    private val _state = MutableStateFlow(State())
    val state = _state.asStateFlow()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun reset() {
        if (!_state.value.busy) _state.value = State()
    }

    private fun step(text: String, progress: Float = -1f) = _state.update { it.copy(step = text, progress = progress) }

    /**
     * [file] is the person's own firmware file; null fetches the newest release. With [erase] everything on the
     * radio goes too: it starts as a new one. The caller has asked the person to confirm that.
     */
    fun install(context: Context, board: FlashBoard, file: ByteArray?, erase: Boolean = false) {
        if (_state.value.busy) return
        _state.value = State(busy = true)
        val ctx = context.applicationContext
        scope.launch {
            // The app's own connection may be holding the very port that is about to be written.
            val wasRunning = Node.prefs.running
            val mode = Node.prefs.mode
            if (wasRunning) withContext(Dispatchers.Main) { Node.stop() }
            val result = runCatching {
                val image = file ?: download(ctx, board)
                if (board.esp) flashEsp(ctx, board, image, erase) else { flashNrf(ctx, board, image, erase); false }
            }
            if (wasRunning) withContext(Dispatchers.Main) { Node.start(mode) }
            _state.value = result.fold(
                { kept ->
                    State(done = true, step = when {
                        erase && !board.gateway -> "The radio is erased and ready. It is a new radio now, with the Bluetooth code 123456. If a phone or computer was paired with it, remove the old pairing there first."
                        !board.gateway -> "The radio is ready. Connect to it under My radio."
                        kept -> "The gateway kept its settings and connects to the backbone again."
                        else -> "Done. Join the Wi-Fi maarse-gate and open 192.168.4.1 to set up the gateway. The setup code is on its display."
                    })
                },
                { State(error = (it as? FlashError)?.message ?: "Something went wrong. Unplug the radio, plug it in and try again.") },
            )
        }
    }

    // ---------- the file ----------

    /** The newest release, from the phone when it is kept there; without internet, the kept one. */
    private fun download(ctx: Context, board: FlashBoard): ByteArray {
        step("Downloading the newest firmware…")
        val kept = FirmwareLibrary.kept(ctx, board.file)
        return try {
            val want = FirmwareLibrary.sums(String(FirmwareLibrary.fetch("SHA256SUMS"), Charsets.US_ASCII))[board.file]
                ?: throw FlashError("The download is damaged. Try again.")
            if (kept != null && MessageDigest.getInstance("SHA-256").digest(kept).joinToString("") { "%02x".format(it) } == want) kept
            else FirmwareLibrary.fresh(ctx, board.file, want) { step("Downloading the newest firmware…", it) }
        } catch (e: FlashError) {
            kept ?: throw e
        }
    }

    // ---------- finding the board ----------

    private fun manager(ctx: Context) = ctx.getSystemService(Context.USB_SERVICE) as UsbManager

    private fun drive(d: UsbDevice): UsbInterface? = (0 until d.interfaceCount).map { d.getInterface(it) }
        .firstOrNull { it.interfaceClass == UsbConstants.USB_CLASS_MASS_STORAGE && it.interfaceProtocol == 0x50 }

    private suspend fun find(ctx: Context, waitMs: Long, match: (UsbDevice) -> Boolean): UsbDevice? {
        val end = System.currentTimeMillis() + waitMs
        while (true) {
            manager(ctx).deviceList.values.firstOrNull(match)?.let { return it }
            if (System.currentTimeMillis() >= end) return null
            delay(300)
        }
    }

    /** Android asks the person once for each plugged in device. */
    private suspend fun allow(ctx: Context, d: UsbDevice): UsbDeviceConnection {
        val usb = manager(ctx)
        if (!usb.hasPermission(d)) {
            step("Tap Allow so Må:rse can use the radio.")
            val answer = CompletableDeferred<Boolean>()
            val receiver = object : BroadcastReceiver() {
                override fun onReceive(c: Context, i: Intent) {
                    answer.complete(i.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false))
                }
            }
            val filter = IntentFilter(ACTION)
            if (Build.VERSION.SDK_INT >= 33) ctx.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED) else ctx.registerReceiver(receiver, filter)
            try {
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
                usb.requestPermission(d, PendingIntent.getBroadcast(ctx, 1, Intent(ACTION).setPackage(ctx.packageName), flags))
                if (withTimeoutOrNull(60_000) { answer.await() } != true) throw FlashError("USB access was not allowed.")
            } finally {
                ctx.unregisterReceiver(receiver)
            }
        }
        return usb.openDevice(d) ?: throw FlashError("Could not open the USB radio")
    }

    // ---------- ESP32-S3 ----------

    private class Cdc(val c: UsbDeviceConnection, val port: UsbRadio.Port) : SerialIo {
        private val buf = ByteArray(4096)
        private val ctl = port.control?.id ?: 0

        init {
            port.control?.let { c.claimInterface(it, true) }
            if (!c.claimInterface(port.data, true)) throw FlashError("Another app is using the USB radio")
            baud(115200)
        }

        fun baud(rate: Int) {
            val line = byteArrayOf(rate.toByte(), (rate shr 8).toByte(), (rate shr 16).toByte(), 0, 0, 0, 8)
            c.controlTransfer(0x21, 0x20, 0, ctl, line, 7, 500)
        }

        override fun lines(dtr: Boolean, rts: Boolean) {
            c.controlTransfer(0x21, 0x22, (if (dtr) 1 else 0) or (if (rts) 2 else 0), ctl, null, 0, 500)
        }

        override fun write(data: ByteArray) {
            var i = 0
            while (i < data.size) {
                val w = c.bulkTransfer(port.write, data, i, minOf(data.size - i, maxOf(port.write.maxPacketSize, 64)), 2000)
                if (w <= 0) throw FlashError("Could not write to the USB radio")
                i += w
            }
        }

        override fun read(timeoutMs: Int): ByteArray {
            val n = c.bulkTransfer(port.read, buf, buf.size, maxOf(timeoutMs, 1))
            return if (n > 0) buf.copyOf(n) else ByteArray(0)
        }
    }

    /** True when the board's own settings were kept (gateways only; a node's live in a partition never written). */
    private suspend fun flashEsp(ctx: Context, board: FlashBoard, file: ByteArray, erase: Boolean): Boolean {
        espImageProblem(file)?.let { throw FlashError(it) }
        val image = trimEspImage(file)
        step("Looking for the radio…")
        val device = find(ctx, 30_000) { it.vendorId == 0x303a && UsbRadio.portOf(it) != null }
            ?: throw FlashError("No radio found. Plug it in with a USB cable that carries data.")
        val port = UsbRadio.portOf(device)!!
        val c = allow(ctx, device)
        try {
            val rom = EspRom(Cdc(c, port))
            step("Preparing the radio…")
            rom.enterLoader()
            rom.sync()
            if (erase) {
                step("Erasing the radio. This takes a few minutes. Do not unplug it.", 0f)
                rom.eraseAll(board.flashMb shl 20) { step("Erasing the radio. This takes a few minutes. Do not unplug it.", it) }
            }
            step("Installing. Do not unplug the radio.", 0f)
            val kept = rom.write(image, board.gateway && !erase) { step("Installing. Do not unplug the radio.", it) }
            rom.restart()
            return kept
        } finally {
            c.close()
        }
    }

    // ---------- nRF52840 ----------

    /** USB mass storage, bulk only transport: just enough SCSI to read and write sectors. */
    private class MassStorage(private val c: UsbDeviceConnection, itf: UsbInterface) : Sectors {
        private val input: UsbEndpoint
        private val output: UsbEndpoint
        private var tag = 0

        init {
            val eps = (0 until itf.endpointCount).map { itf.getEndpoint(it) }.filter { it.type == UsbConstants.USB_ENDPOINT_XFER_BULK }
            input = eps.first { it.direction == UsbConstants.USB_DIR_IN }
            output = eps.first { it.direction == UsbConstants.USB_DIR_OUT }
            // Takes the drive away from Android while the board is written.
            if (!c.claimInterface(itf, true)) throw FlashError("Another app is using the USB radio")
        }

        private fun move(ep: UsbEndpoint, data: ByteArray) {
            var i = 0
            while (i < data.size) {
                val n = c.bulkTransfer(ep, data, i, data.size - i, 5000)
                if (n <= 0) throw FlashError("The board stopped answering.")
                i += n
            }
        }

        private fun scsi(command: ByteArray, data: ByteArray, toBoard: Boolean) {
            val cbw = ByteArray(31)
            byteArrayOf(0x55, 0x53, 0x42, 0x43).copyInto(cbw)
            tag++
            for (i in 0..3) { cbw[4 + i] = (tag shr (8 * i)).toByte(); cbw[8 + i] = (data.size shr (8 * i)).toByte() }
            cbw[12] = if (toBoard) 0 else 0x80.toByte()
            cbw[14] = command.size.toByte()
            command.copyInto(cbw, 15)
            move(output, cbw)
            move(if (toBoard) output else input, data)
            val csw = ByteArray(13)
            move(input, csw)
            if (csw[12] != 0.toByte()) throw FlashError("The board reported a write error.")
        }

        private fun rw(op: Int, sector: Long, count: Int) = byteArrayOf(
            op.toByte(), 0, (sector shr 24).toByte(), (sector shr 16).toByte(), (sector shr 8).toByte(), sector.toByte(),
            0, (count shr 8).toByte(), count.toByte(), 0,
        )

        override fun read(sector: Long) = ByteArray(512).also { scsi(rw(0x28, sector, 1), it, false) }
        override fun write(sector: Long, data: ByteArray) = scsi(rw(0x2A, sector, data.size / 512), data, true)
    }

    /** Opening the port at 1200 baud and dropping it makes the board restart into its bootloader. */
    private suspend fun touch(ctx: Context, d: UsbDevice) {
        val port = UsbRadio.portOf(d) ?: return
        val c = allow(ctx, d)
        try {
            val cdc = Cdc(c, port)
            cdc.baud(1200)
            cdc.lines(true, false)
            // Take what the radio says meanwhile: firmware that is stuck sending to us does not see the restart request.
            val until = System.currentTimeMillis() + 300
            while (System.currentTimeMillis() < until) cdc.read(50)
            cdc.lines(false, false)
            delay(200)
        } finally {
            c.close()
        }
    }

    private suspend fun flashNrf(ctx: Context, board: FlashBoard, file: ByteArray, erase: Boolean) {
        uf2Problem(file)?.let { throw FlashError(it) }
        // Before the radio is touched: a file that cannot erase must not be installed as if it had.
        val written = if (!erase) file else uf2Wipe(file)
            ?: throw FlashError("This firmware file is too old to erase the radio. Choose a newer file, or turn erasing off.")
        step("Looking for the radio…")
        // Må:rse firmware (0x1209), and Adafruit, Seeed and RAK boards with other firmware.
        val first = find(ctx, 8_000) { drive(it) != null || it.vendorId in listOf(0x1209, 0x239a, 0x2886) && UsbRadio.portOf(it) != null }
            ?: find(ctx, 0) { UsbRadio.portOf(it) != null }
            ?: throw FlashError("No radio found. Plug it in with a USB cable that carries data.")
        if (drive(first) == null) {
            step("Preparing the radio…")
            touch(ctx, first)
        }
        var device = find(ctx, 8_000) { drive(it) != null }
        if (device == null) {
            // Some firmware does not restart on request: the button still works, and we keep waiting for it.
            step("Press the reset button on the board twice quickly.")
            device = find(ctx, 60_000) { drive(it) != null }
        }
        if (device == null) throw FlashError("The board did not start its bootloader. Press its reset button twice quickly and try again.")
        val c = allow(ctx, device)
        try {
            val disk = MassStorage(c, drive(device)!!)
            step("Preparing the radio…")
            uf2Refusal(board, file, uf2Info(disk))?.let { throw FlashError(it) }
            step("Installing. Do not unplug the radio.", 0f)
            uf2Write(disk, written) { step("Installing. Do not unplug the radio.", it) }
        } finally {
            c.close()
        }
        step("Waiting for the radio to start…")
        find(ctx, 90_000) { UsbRadio.portOf(it) != null && drive(it) == null }
    }
}
