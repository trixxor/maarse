package dk.maarse.app

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import java.io.File
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.security.SecureRandom

/**
 * The phone node's LoRa radio over Bluetooth: maarse-host (in the `:host`
 * process) connects to 127.0.0.1:[PORT] with `--modem-tcp` and speaks the
 * serial modem protocol; this bridge passes the bytes to and from the radio
 * over Bluetooth (Nordic UART). The radio then only sends and receives; the
 * phone's host does the routing, the account, the post offices.
 *
 * Other apps can reach 127.0.0.1 too, so the host must first send the key
 * from `modem-tcp-key.txt` in its data folder.
 */
object ModemBridge {
    const val PORT = 47081
    private var server: ServerSocket? = null
    @Volatile private var running = false
    /** Raised by every start and stop, so an older bridge thread cannot undo a newer one. */
    @Volatile private var generation = 0
    /** The host's connection that is being served. */
    @Volatile private var host: Socket? = null
    /** The link was already made once more because the radio did not answer on it. */
    private var madeAgain = false
    private val main = Handler(Looper.getMainLooper())

    /** Turns the bridge on for the host's next start (writes key and flag). */
    fun configure(ctx: Context, on: Boolean) {
        val dir = HostFiles.dataDir(ctx, false).apply { mkdirs() }
        val flag = File(dir, "modem-bridge.txt")
        if (on) {
            val key = ByteArray(16).also { SecureRandom().nextBytes(it) }.hex()
            File(dir, "modem-tcp-key.txt").writeText(key)
            flag.writeText("on\n")
        } else {
            flag.delete()
            File(dir, "modem-tcp-key.txt").delete()
        }
    }

    fun enabled(ctx: Context) = File(HostFiles.dataDir(ctx, false), "modem-bridge.txt").exists()

    fun start(ctx: Context, radio: String) {
        if (running) return
        val key = File(HostFiles.dataDir(ctx, false), "modem-tcp-key.txt").readTextOrNull()?.trim()
        if (key.isNullOrEmpty()) {
            // The host started without a key: make one and restart the host so both use it.
            Node.note("Radio bridge: no key yet, making one and restarting the node")
            configure(ctx, true)
            Node.restartHost()
            return
        }
        running = true
        madeAgain = false
        val mine = ++generation
        Thread({
            try {
                // IPv4 on purpose: the host dials 127.0.0.1, and getLoopbackAddress() may be ::1.
                ServerSocket(PORT, 1, InetAddress.getByName("127.0.0.1")).use { srv ->
                    server = srv
                    while (generation == mine) {
                        val s = runCatching { srv.accept() }.getOrNull() ?: break
                        // One broken host connection must not end the bridge.
                        runCatching { serve(ctx.applicationContext, s, key, radio) }
                            .onFailure { Node.post { Node.note("Radio bridge: host connection lost (${it.message})") } }
                    }
                }
            } catch (e: Exception) {
                Node.post { Node.note("Radio bridge stopped: ${e.message}") }
            }
            if (generation == mine) running = false
        }, "modem-bridge").start()
    }

    val isRunning get() = running

    /** The radio is connected right now (screens follow it). */
    var connected by mutableStateOf(false)
        private set

    /** Ends the bridge, also the connection to the radio, so another radio can take its place. */
    fun stop() {
        generation++
        running = false
        runCatching { server?.close() }
        server = null
        runCatching { host?.close() }
        host = null
    }

    private fun isPaired(ctx: Context, radio: String) = runCatching {
        ctx.getSystemService(BluetoothManager::class.java).adapter.getRemoteDevice(radio).bondState == BluetoothDevice.BOND_BONDED
    }.getOrDefault(false)

    private fun readLine(i: InputStream): String {
        val b = StringBuilder()
        while (b.length < 100) {
            val c = i.read()
            if (c < 0 || c == '\n'.code) break
            b.append(c.toChar())
        }
        return b.toString()
    }

    /** One host connection: check the key, then pass bytes both ways until either side goes. */
    private fun serve(ctx: Context, s: Socket, key: String, radio: String) {
        s.use { sock ->
            host = sock
            sock.tcpNoDelay = true
            val input = sock.getInputStream()
            if (readLine(input).trim() != "KEY $key") return
            // A radio that did not pair is left alone until the person says "Try again".
            while (Node.unpaired.value?.radio == radio) { if (sock.isClosed) return; Thread.sleep(500) }
            val out = sock.getOutputStream()
            val done = java.util.concurrent.CountDownLatch(1)
            // Radio data arrives on the main thread, where Android forbids socket writes.
            val writer = java.util.concurrent.Executors.newSingleThreadExecutor()
            var link: Link? = null
            // Only watched for the radio's answer about its Bluetooth code.
            val frames = FrameDecoder()
            var asked = false
            // Asked until the radio answers: while the phone is still pairing, the radio hears nothing. A link that
            // was made before the pairing finished can stay deaf; then it is made once more.
            var answered = false
            var ask: Runnable? = null
            val listener = object : LinkListener {
                override fun onOpen(link: Link) {
                    connected = true
                    Node.note("Radio connected as the phone node's LoRa modem")
                    if (UsbRadio.isUsb(radio)) return
                    ask = object : Runnable {
                        var left = 20
                        var paired = 0
                        override fun run() {
                            if (answered || done.count == 0L || left-- == 0) return
                            if (isPaired(ctx, radio) && ++paired > 3 && !madeAgain) {
                                madeAgain = true
                                done.countDown()
                                return
                            }
                            link.send(Cmd.getBlePin())
                            main.postDelayed(this, 3_000)
                        }
                    }.also { it.run() }
                }
                override fun onFrame(link: Link, frame: ByteArray) {
                    for (ev in frames.push(frame).map(::decodeEvent).filterIsInstance<Ev.BlePin>()) {
                        answered = true
                        if (!ev.own) {
                            // With the factory code the radio is no modem.
                            asked = true
                            Node.note("The radio still has the factory Bluetooth code: choose your own")
                            Node.codeNeeded.value = { pin -> link.send(Cmd.setBlePin(pin)) }
                        } else if (asked) {
                            asked = false
                            Node.codeNeeded.value = null
                            // The host connects again and sets the radio up as its modem.
                            done.countDown()
                        }
                    }
                    // The connection may have ended just now (above, or by stop()); the writer then takes no more.
                    runCatching { writer.execute { runCatching { out.write(frame); out.flush() }.onFailure { done.countDown() } } }
                }
                override fun onClosed(link: Link, why: String) {
                    connected = false
                    Node.note("Radio (modem): $why")
                    done.countDown()
                }
            }
            Node.post { link = runCatching { if (UsbRadio.isUsb(radio)) UsbLink(ctx, radio, listener, raw = true) else BleLink(ctx, radio, listener, raw = true) }.getOrNull().also { if (it == null) done.countDown() } }
            val reader = Thread({
                val buf = ByteArray(512)
                try {
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        val l = link ?: run { Thread.sleep(20); link } ?: continue
                        l.send(buf.copyOf(n))
                    }
                } catch (_: Exception) {
                }
                done.countDown()
            }, "modem-bridge-in")
            reader.start()
            done.await()
            connected = false
            ask?.let(main::removeCallbacks)
            writer.shutdownNow()
            Node.post { link?.close() }
        }
    }
}

private fun File.readTextOrNull() = runCatching { readText() }.getOrNull()
