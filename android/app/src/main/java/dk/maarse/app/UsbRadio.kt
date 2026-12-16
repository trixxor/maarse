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
import android.os.Handler
import android.os.Looper
import java.util.concurrent.LinkedBlockingQueue

/**
 * A Må:rse radio on the phone's USB port (through an OTG cable). The radio is a CDC-ACM serial port and speaks the
 * same length-prefixed companion protocol as over Bluetooth, so everything above [Link] is shared.
 *
 * A radio is stored as the address `usb:VVVV:PPPP` (vendor and product id) in the same setting as a Bluetooth address.
 */
object UsbRadio {
    const val PREFIX = "usb:"
    private const val ACTION_PERMISSION = "dk.maarse.app.USB_PERMISSION"

    fun isUsb(address: String?) = address?.startsWith(PREFIX) == true

    fun addressOf(d: UsbDevice) = PREFIX + "%04x:%04x".format(d.vendorId, d.productId)

    /** What the person sees for a radio: the name it reports, else a plain word. */
    fun labelOf(d: UsbDevice): String = d.productName?.takeIf { it.isNotBlank() } ?: "USB radio"

    /** The serial interface of a device: a bulk in and a bulk out endpoint, preferably the CDC data interface. */
    internal class Port(val control: UsbInterface?, val data: UsbInterface, val read: UsbEndpoint, val write: UsbEndpoint)

    internal fun portOf(d: UsbDevice): Port? {
        var control: UsbInterface? = null
        var best: Port? = null
        for (i in 0 until d.interfaceCount) {
            val itf = d.getInterface(i)
            if (itf.interfaceClass == UsbConstants.USB_CLASS_COMM) control = itf
            var rd: UsbEndpoint? = null
            var wr: UsbEndpoint? = null
            for (e in 0 until itf.endpointCount) {
                val ep = itf.getEndpoint(e)
                if (ep.type != UsbConstants.USB_ENDPOINT_XFER_BULK) continue
                if (ep.direction == UsbConstants.USB_DIR_IN) rd = ep else wr = ep
            }
            if (rd != null && wr != null) {
                val p = Port(null, itf, rd, wr)
                if (itf.interfaceClass == UsbConstants.USB_CLASS_CDC_DATA) return Port(control, itf, rd, wr)
                if (best == null) best = p
            }
        }
        return best?.let { Port(control, it.data, it.read, it.write) }
    }

    /** Devices that look like a serial radio. */
    fun devices(ctx: Context): List<UsbDevice> =
        (ctx.getSystemService(Context.USB_SERVICE) as? UsbManager)?.deviceList?.values.orEmpty().filter { portOf(it) != null }

    fun find(ctx: Context, address: String): UsbDevice? = devices(ctx).firstOrNull { addressOf(it) == address }

    /**
     * The name the radio's owner gave it, asked over the cable for a moment (the same command the app uses over Bluetooth).
     * Blocking, about a second at most. Null when Android has not given us access to the radio yet, when the app is already
     * using it (then the interface is taken), or when nothing answers.
     */
    fun probeName(ctx: Context, d: UsbDevice): String? {
        val usb = ctx.getSystemService(Context.USB_SERVICE) as? UsbManager ?: return null
        if (!usb.hasPermission(d)) return null
        val port = portOf(d) ?: return null
        val c = usb.openDevice(d) ?: return null
        try {
            port.control?.let { c.claimInterface(it, false) }
            if (!c.claimInterface(port.data, false)) return null
            val ctl = port.control?.id ?: 0
            c.controlTransfer(0x21, 0x20, 0, ctl, byteArrayOf(0x00, 0xC2.toByte(), 0x01, 0x00, 0x00, 0x00, 0x08), 7, 300)
            // DTR on, RTS off: the radio only talks to an open port, and RTS could reset some boards.
            c.controlTransfer(0x21, 0x22, 0x01, ctl, null, 0, 300)
            val q = Cmd.getName()
            if (c.bulkTransfer(port.write, q, q.size, 500) < 0) return null
            val dec = FrameDecoder()
            val buf = ByteArray(maxOf(port.read.maxPacketSize, 64) * 4)
            val end = System.currentTimeMillis() + 1200
            while (System.currentTimeMillis() < end) {
                val n = c.bulkTransfer(port.read, buf, buf.size, 150)
                if (n > 0) for (f in dec.push(buf.copyOf(n))) if (f.isNotEmpty() && (f[0].toInt() and 0xff) == 0xa4) return String(f, 1, f.size - 1, Charsets.UTF_8).trim().ifBlank { null }
            }
            return null
        } finally {
            runCatching { c.releaseInterface(port.data) }
            c.close()
        }
    }
}

/** The connection itself. Frames in and out are the same as over Bluetooth. */
class UsbLink(private val ctx: Context, private val address: String, private val l: LinkListener, private val raw: Boolean = false) : Link {
    private val main = Handler(Looper.getMainLooper())
    private val decoder = FrameDecoder()
    private val out = LinkedBlockingQueue<ByteArray>()
    private val usb = ctx.getSystemService(Context.USB_SERVICE) as UsbManager
    @Volatile private var closed = false
    @Volatile private var conn: UsbDeviceConnection? = null
    private var device: UsbDevice? = null
    private var receiver: BroadcastReceiver? = null
    override var name = "USB"; private set

    init {
        val d = UsbRadio.find(ctx, address)
        if (d == null) main.post { finish("The USB radio is not plugged in") }
        else {
            device = d
            name = "USB: " + UsbRadio.labelOf(d)
            watch()
            if (usb.hasPermission(d)) main.post { open(d) } else askPermission(d)
        }
    }

    private fun watch() {
        val r = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                val d = if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(UsbManager.EXTRA_DEVICE, UsbDevice::class.java)
                else @Suppress("DEPRECATION") i.getParcelableExtra(UsbManager.EXTRA_DEVICE)
                when (i.action) {
                    UsbManager.ACTION_USB_DEVICE_DETACHED -> if (d != null && d.deviceName == device?.deviceName) finish("The USB radio was unplugged")
                    "dk.maarse.app.USB_PERMISSION" ->
                        if (i.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false) && d != null) open(d)
                        else finish("USB access was not allowed. Connect again and tap Allow")
                }
            }
        }
        val f = IntentFilter().apply { addAction(UsbManager.ACTION_USB_DEVICE_DETACHED); addAction("dk.maarse.app.USB_PERMISSION") }
        if (Build.VERSION.SDK_INT >= 33) ctx.registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED) else ctx.registerReceiver(r, f)
        receiver = r
    }

    private fun askPermission(d: UsbDevice) {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val pi = PendingIntent.getBroadcast(ctx, 0, Intent("dk.maarse.app.USB_PERMISSION").setPackage(ctx.packageName), flags)
        usb.requestPermission(d, pi)
    }

    private fun open(d: UsbDevice) {
        if (closed || conn != null) return
        val port = UsbRadio.portOf(d) ?: return finish("This USB device has no serial port Må:rse can use")
        val c = usb.openDevice(d) ?: return finish("Could not open the USB radio")
        port.control?.let { c.claimInterface(it, true) }
        if (!c.claimInterface(port.data, true)) { c.close(); return finish("Another app is using the USB radio") }
        conn = c
        // CDC: 115200 baud 8N1, then raise DTR and RTS (the radio only talks to a port that is open).
        val ctl = port.control?.id ?: 0
        c.controlTransfer(0x21, 0x20, 0, ctl, byteArrayOf(0x00, 0xC2.toByte(), 0x01, 0x00, 0x00, 0x00, 0x08), 7, 500)
        c.controlTransfer(0x21, 0x22, 0x03, ctl, null, 0, 500)
        Thread({ readLoop(c, port.read) }, "usb-radio-in").start()
        Thread({ writeLoop(c, port.write) }, "usb-radio-out").start()
        main.post { if (!closed) l.onOpen(this) }
    }

    private fun readLoop(c: UsbDeviceConnection, ep: UsbEndpoint) {
        val buf = ByteArray(maxOf(ep.maxPacketSize, 64) * 8)
        var failures = 0
        while (!closed) {
            val n = c.bulkTransfer(ep, buf, buf.size, 200)
            if (n > 0) {
                failures = 0
                val v = buf.copyOf(n)
                main.post { if (!closed) deliver(v) }
            } else if (n < 0 && ++failures > 5 && UsbRadio.find(ctx, address) == null) {
                main.post { finish("The USB radio was unplugged") }
                return
            }
        }
    }

    private fun writeLoop(c: UsbDeviceConnection, ep: UsbEndpoint) {
        while (!closed) {
            val b = out.poll(200, java.util.concurrent.TimeUnit.MILLISECONDS) ?: continue
            var i = 0
            val step = maxOf(ep.maxPacketSize, 64)
            while (i < b.size && !closed) {
                val n = minOf(step, b.size - i)
                val w = c.bulkTransfer(ep, b, i, n, 1000)
                if (w < 0) { main.post { finish("Could not write to the USB radio") }; return }
                i += n
            }
        }
    }

    private fun deliver(v: ByteArray) {
        if (raw) l.onFrame(this, v) else for (f in decoder.push(v)) l.onFrame(this, f)
    }

    override fun send(frame: ByteArray) { out.add(frame) }

    private fun finish(why: String) {
        if (closed) return
        closed = true
        receiver?.let { runCatching { ctx.unregisterReceiver(it) } }
        receiver = null
        conn?.let { c -> runCatching { UsbRadio.portOf(device ?: return@let)?.let { p -> c.releaseInterface(p.data) } }; c.close() }
        conn = null
        l.onClosed(this, why)
    }

    override fun close() { main.post { finish("Disconnected") } }
}
