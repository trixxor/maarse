package dk.maarse.app

import android.content.Context
import android.net.ConnectivityManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * The newest released firmware for every board "New radio by cable" offers, kept on the phone when the person wants
 * it, so that a radio can be set up without internet. Looked for once a day, on Wi-Fi.
 */
object FirmwareLibrary {
    private const val RELEASE = "https://github.com/trixxor/maarse/releases/latest/download/"
    private const val DAY_MS = 86_400_000L

    /** [version] is empty until something is kept; [error] is an English text, translated by the screen. */
    data class Status(val version: String = "", val files: Int = 0, val checked: Long = 0, val busy: Boolean = false, val error: String = "")

    private val _status = MutableStateFlow(Status())
    val status = _status.asStateFlow()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private fun dir(ctx: Context) = File(ctx.filesDir, "firmware").apply { mkdirs() }
    private fun index(ctx: Context) = runCatching { JSONObject(File(dir(ctx), "index.json").readText()) }.getOrElse { JSONObject() }

    private fun sha256(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

    /** File name to checksum, from the text of SHA256SUMS. */
    fun sums(text: String): Map<String, String> = text.lineSequence().map { it.trim().split(Regex("\\s+")) }
        .filter { it.size == 2 && it[0].length == 64 }.associate { it[1].removePrefix("*") to it[0].lowercase() }

    /** "…/releases/download/v0.9.24/SHA256SUMS" gives "0.9.24". */
    fun versionIn(url: String?): String = Regex("/releases/download/v?([0-9][0-9.]*)/").find(url.orEmpty())?.groupValues?.get(1).orEmpty()

    private fun open(name: String, follow: Boolean = true) = (URL(RELEASE + name).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 30_000
        instanceFollowRedirects = follow
    }

    /** One file of the newest release. */
    fun fetch(name: String, progress: ((Float) -> Unit)? = null): ByteArray {
        val broken = "Could not download the firmware. Check the internet connection."
        val c = open(name)
        try {
            if (c.responseCode != 200) throw FlashError(broken)
            val total = c.contentLength
            val out = java.io.ByteArrayOutputStream()
            val buf = ByteArray(32 * 1024)
            c.inputStream.use { input ->
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    if (out.size() > 32 * 1024 * 1024) throw FlashError(broken)
                    if (total > 0) progress?.invoke(out.size().toFloat() / total)
                }
            }
            return out.toByteArray()
        } catch (e: java.io.IOException) {
            throw FlashError(broken)
        } finally {
            c.disconnect()
        }
    }

    private fun newestVersion(): String {
        val c = open("SHA256SUMS", follow = false)
        return try { versionIn(c.getHeaderField("Location")) } catch (e: java.io.IOException) { "" } finally { c.disconnect() }
    }

    /** The kept file, if it is there and undamaged. */
    fun kept(ctx: Context, name: String): ByteArray? {
        val want = index(ctx).optJSONObject("files")?.optString(name).orEmpty()
        val data = runCatching { File(dir(ctx), name).readBytes() }.getOrNull() ?: return null
        return data.takeIf { sha256(it) == want }
    }

    /** Fetch [name], check it, and keep it when the person wants firmware kept. */
    fun fresh(ctx: Context, name: String, want: String, progress: ((Float) -> Unit)? = null): ByteArray {
        val data = fetch(name, progress)
        if (sha256(data) != want) throw FlashError("The download is damaged. Try again.")
        if (Node.prefs.keepFirmware) store(ctx, name, data, want)
        return data
    }

    @Synchronized private fun store(ctx: Context, name: String, data: ByteArray, sum: String) {
        val part = File(dir(ctx), "$name.part")
        part.writeBytes(data)
        if (!part.renameTo(File(dir(ctx), name))) return
        val j = index(ctx)
        j.put("files", (j.optJSONObject("files") ?: JSONObject()).put(name, sum))
        File(dir(ctx), "index.json").writeText(j.toString())
    }

    @Synchronized private fun note(ctx: Context, version: String) {
        val j = index(ctx).put("checked", System.currentTimeMillis())
        if (version.isNotEmpty()) j.put("version", version)
        File(dir(ctx), "index.json").writeText(j.toString())
    }

    /** Read what is kept, for the screen. */
    fun refresh(ctx: Context) {
        val j = index(ctx)
        _status.value = _status.value.copy(
            version = j.optString("version"), checked = j.optLong("checked"),
            files = FlashBoard.ALL.count { File(dir(ctx), it.file).isFile },
        )
    }

    /** Bring everything up to the newest release. */
    fun update(context: Context) {
        if (_status.value.busy) return
        val ctx = context.applicationContext
        _status.value = _status.value.copy(busy = true, error = "")
        scope.launch {
            val failed = runCatching {
                val version = newestVersion()
                val newest = sums(String(fetch("SHA256SUMS"), Charsets.US_ASCII))
                val have = index(ctx).optJSONObject("files")
                for (board in FlashBoard.ALL) {
                    val want = newest[board.file] ?: continue
                    if (have?.optString(board.file) == want && File(dir(ctx), board.file).isFile) continue
                    fresh(ctx, board.file, want)
                    refresh(ctx)
                }
                note(ctx, version)
            }.exceptionOrNull()
            _status.value = _status.value.copy(busy = false, error = failed?.let { (it as? FlashError)?.message ?: "Could not download the firmware. Check the internet connection." }.orEmpty())
            refresh(ctx)
        }
    }

    /** Once a day, on a connection that does not count data, when the person has chosen to keep firmware. */
    fun autoUpdate(ctx: Context) {
        if (!Node.prefs.keepFirmware) return
        refresh(ctx)
        val metered = (ctx.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager)?.isActiveNetworkMetered != false
        if (!metered && System.currentTimeMillis() - _status.value.checked > DAY_MS) update(ctx)
    }

    fun remove(ctx: Context) {
        dir(ctx).deleteRecursively()
        _status.value = Status()
    }
}
