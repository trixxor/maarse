package dk.maarse.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import kotlinx.coroutines.flow.MutableStateFlow
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/**
 * Linking this phone to a computer that runs Må:rse (maarse-host).
 *
 * The computer announces itself on the local network as `_maarse._tcp` (mDNS). The phone finds it here, so nobody types
 * an address. The computer shows a six-digit code; the phone sends it to `/api/clients/enroll` and gets a key of its
 * own, kept as `remoteKey`. The computer can remove that key again without touching other devices.
 */
object Pairing {
    /** A computer found on the network. */
    data class Found(val name: String, val host: String, val port: Int) {
        val address get() = "$host:$port"
    }

    sealed interface Result {
        data object Ok : Result
        data object BadCode : Result
        data object Full : Result
        data class Failed(val reason: String) : Result
    }

    const val SERVICE = "_maarse._tcp."

    /** Computers found so far, newest search. Empty when nothing answers (guest Wi-Fi, VPN): use the QR code instead. */
    val found = MutableStateFlow<List<Found>>(emptyList())
    val searching = MutableStateFlow(false)

    private var manager: NsdManager? = null
    private var listener: NsdManager.DiscoveryListener? = null
    private val http by lazy { OkHttpClient.Builder().callTimeout(8, TimeUnit.SECONDS).build() }
    /** Android resolves one service at a time. */
    private val queue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false

    fun start(ctx: Context) {
        if (listener != null) return
        val nsd = ctx.applicationContext.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return
        manager = nsd
        found.value = emptyList()
        searching.value = true
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) { searching.value = false; listener = null }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onDiscoveryStopped(serviceType: String) { searching.value = false }
            override fun onServiceFound(info: NsdServiceInfo) { synchronized(queue) { queue.addLast(info) }; next() }
            override fun onServiceLost(info: NsdServiceInfo) {
                found.value = found.value.filterNot { it.name == info.serviceName }
            }
        }
        listener = l
        runCatching { nsd.discoverServices(SERVICE, NsdManager.PROTOCOL_DNS_SD, l) }.onFailure { listener = null; searching.value = false }
    }

    fun stop() {
        val l = listener ?: return
        listener = null
        runCatching { manager?.stopServiceDiscovery(l) }
        searching.value = false
    }

    @Suppress("DEPRECATION")
    private fun next() {
        val info: NsdServiceInfo
        synchronized(queue) {
            if (resolving || queue.isEmpty()) return
            info = queue.removeFirst()
            resolving = true
        }
        val done = { synchronized(queue) { resolving = false }; next() }
        runCatching {
            manager?.resolveService(info, object : NsdManager.ResolveListener {
                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) { done() }
                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    val host = serviceInfo.host?.hostAddress
                    if (host != null) {
                        val f = Found(serviceInfo.serviceName, host, serviceInfo.port)
                        found.value = found.value.filterNot { it.name == f.name } + f
                    }
                    done()
                }
            })
        }.onFailure { done() }
    }

    /**
     * Sends the code shown on the computer and, if it is right, keeps the key the computer answers with.
     * Runs on a worker thread; [done] is called from it.
     */
    fun enroll(address: String, code: String, deviceName: String, done: (Result) -> Unit) {
        Thread {
            val result = try {
                val origin = Node.originOf(address) ?: return@Thread done(Result.Failed("That address does not look right"))
                val body = JSONObject().put("code", code.trim()).put("name", deviceName).toString()
                    .toRequestBody("application/json".toMediaType())
                val req = Request.Builder().url(origin.resolve("/api/clients/enroll")!!).post(body).build()
                http.newCall(req).execute().use { r ->
                    when {
                        r.isSuccessful -> {
                            val key = JSONObject(r.body?.string().orEmpty()).optString("key")
                            if (key.isEmpty()) Result.Failed("The computer gave no key")
                            else {
                                Node.prefs.remoteAddr = address
                                Node.prefs.remoteKey = key
                                Result.Ok
                            }
                        }
                        r.code == 403 -> Result.BadCode
                        r.code == 409 -> Result.Full
                        else -> Result.Failed("The computer answered ${r.code}")
                    }
                }
            } catch (e: Exception) {
                Result.Failed(e.message ?: "No answer from the computer")
            }
            done(result)
        }.start()
    }

    /**
     * Reads a link from the QR code on the computer: `maarse:pair?host=192.168.1.20:8080&code=482913`.
     * Returns the address and code, or null if it is something else.
     */
    fun parseLink(text: String): Pair<String, String>? {
        val t = text.trim()
        if (!t.startsWith("maarse:pair?")) return null
        val q = t.substringAfter('?').split('&').mapNotNull { kv -> kv.split('=', limit = 2).takeIf { it.size == 2 }?.let { it[0] to it[1] } }.toMap()
        val host = q["host"]?.takeIf { it.isNotBlank() } ?: return null
        val code = q["code"]?.takeIf { it.length == 6 && it.all(Char::isDigit) } ?: return null
        return host to code
    }
}
