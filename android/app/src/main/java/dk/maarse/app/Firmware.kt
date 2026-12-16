package dk.maarse.app

import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject

/**
 * Is a radio still on its way? Its link to the host is up but it has not answered yet, or (`expected`: this phone
 * has a radio of its own) it has not reached the host. A radio that can send an update ends the question.
 */
fun radioConnecting(d: JSONObject?, expected: Boolean): Boolean {
    val a = d?.optJSONArray("devices") ?: return false
    val radios = (0 until a.length()).map { a.getJSONObject(it) }.filter { it.optString("kind") != "wifi-modem" }
    if (radios.any { it.optInt("board") != 0 }) return false
    return radios.any { it.optInt("state") == 255 } || (expected && radios.isEmpty())
}

/**
 * Firmware updates of the radios attached to the host (the phone's own node, or your home
 * computer): the app's side of `maarse-host/src/fwupdate.rs`. The web client does the same
 * through the same HTTP API.
 *
 * The host sends the firmware to a radio on USB, Bluetooth or Wi-Fi; the radio checks the
 * signature and the version itself. A phone host has no `curl`, so the app downloads the
 * signed files from the latest GitHub release, keeps a copy of the newest ones for use without
 * internet, and hands them to the host (`/api/firmware/upload?source=github`), which then does
 * the same as on a PC.
 */
object Firmware {
    private val main = Handler(Looper.getMainLooper())
    private val http by lazy { OkHttpClient() }
    private const val LATEST = "https://github.com/trixxor/maarse/releases/latest/download/"
    private val BOARDS = listOf("xiao-nrf52840", "wismesh-tag", "heltec-v4", "xiao-esp32s3")
    private val octet = "application/octet-stream".toMediaType()
    private val json = "application/json".toMediaType()

    /** The host's answer to `GET /api/firmware` (null until it has answered). */
    val data = MutableStateFlow<JSONObject?>(null)
    /** What happened last, in plain words. */
    val message = MutableStateFlow("")
    val busy = MutableStateFlow(false)

    /** Is there a host to ask? A radio alone over Bluetooth has none. */
    fun available() = Node.hostBase() != null

    private fun call(method: String, path: String, body: ByteArray? = null, type: okhttp3.MediaType = json, done: (Result<JSONObject>) -> Unit) {
        val base = Node.hostBase()
        if (base == null) {
            main.post { done(Result.failure(Exception("Updating from the app needs the phone as node, or your home computer."))) }
            return
        }
        Thread {
            val r = runCatching {
                val rb = Request.Builder().url(base.first + path)
                if (base.second.isNotEmpty()) rb.header("Authorization", "Bearer " + base.second)
                rb.method(method, body?.toRequestBody(type) ?: if (method == "GET") null else ByteArray(0).toRequestBody(type))
                http.newCall(rb.build()).execute().use { resp ->
                    val t = resp.body?.string() ?: ""
                    val j = runCatching { JSONObject(t) }.getOrNull() ?: throw Exception(t.ifBlank { resp.message })
                    j
                }
            }
            main.post { done(r) }
        }.start()
    }

    private fun take(r: Result<JSONObject>) {
        r.onSuccess { j ->
            if (j.has("devices")) data.value = j
            j.optString("message").takeIf { it.isNotBlank() }?.let { message.value = it }
        }
        r.onFailure { message.value = it.message ?: "No answer from the host." }
    }

    fun refresh() = call("GET", "/api/firmware") { take(it) }

    fun connecting(d: JSONObject?) = radioConnecting(d, (Node.prefs.mode == Mode.PHONE || Node.prefs.mode == Mode.SERVER) && Node.prefs.bleAddress != null && Node.hasRadio())

    /** A check begun while the radio is still connecting gives it a little while before saying anything about it. */
    private suspend fun waitForRadio() {
        var left = 10
        while (connecting(data.value) && left-- > 0) { delay(2_000); api("GET", "/api/firmware") }
    }

    private fun download(name: String): ByteArray =
        http.newCall(Request.Builder().url(LATEST + name).header("User-Agent", "maarse-app").build()).execute().use { r ->
            if (!r.isSuccessful) throw Exception("$name: HTTP ${r.code}")
            r.body?.bytes() ?: ByteArray(0)
        }

    // ---------- the newest firmware, kept on the phone ----------

    private var kept: File? = null

    /** At start: keeps the newest release on the phone, so that a radio can be updated without internet. */
    fun keepCopy(ctx: Context) {
        val dir = File(ctx.filesDir, "firmware").apply { mkdirs() }
        kept = dir
        val checked = File(dir, "checked")
        if (System.currentTimeMillis() - checked.lastModified() < 24 * 3_600_000L) return
        Thread { if (refreshCopy()) runCatching { checked.writeText("") } }.start()
    }

    /** Downloads what is newer than what the phone holds. False when GitHub could not be reached. */
    @Synchronized
    private fun refreshCopy(): Boolean {
        val dir = kept ?: return false
        var reached = false
        for (b in BOARDS) runCatching {
            val manifest = download("maarse-$b-ota.manifest")
            reached = true
            val old = saved(b)
            if (old != null && old.first.contentEquals(manifest)) return@runCatching
            val image = download("maarse-$b-ota.bin")
            // A release published in between the two files gives a pair that does not belong together.
            val sum = MessageDigest.getInstance("SHA-256").digest(image)
            require((0..manifest.size - sum.size).any { manifest.copyOfRange(it, it + sum.size).contentEquals(sum) })
            for ((name, bytes) in listOf("$b.bin" to image, "$b.manifest" to manifest)) {
                val part = File(dir, "$name.part")
                part.writeBytes(bytes)
                require(part.renameTo(File(dir, name)))
            }
        }
        return reached
    }

    /** The manifest and the image kept for a board. */
    private fun saved(board: String): Pair<ByteArray, ByteArray>? = kept?.let { dir ->
        runCatching { File(dir, "$board.manifest").readBytes() to File(dir, "$board.bin").readBytes() }.getOrNull()
    }

    /** The boards whose newest firmware is on this phone, by product name. */
    fun keptNames(): String = BOARDS.filter { saved(it) != null }.joinToString(", ") { PRODUCTS[it] ?: it }

    /** The person's own build: a `.manifest` or a `.bin` file picked on the phone. */
    fun uploadOwn(ctx: Context, uri: Uri, name: String) {
        Thread {
            val bytes = runCatching { ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
            main.post {
                if (bytes == null) { message.value = "Could not read that file."; return@post }
                call("POST", "/api/firmware/upload?source=local&name=" + Uri.encode(name), bytes, octet) { take(it); refresh() }
            }
        }.start()
    }

    // ---------- the guided update: my radio, or a repeater near me ----------
    // Same steps as the web client (`fwCheck`, `fwStart`, `fwFollow` in index.html).

    enum class Step { WHICH, CHECK, CHECKED, READY, PROGRESS, RESULT, TRIAL }

    data class Flow(
        val repeater: Boolean,
        val step: Step = Step.WHICH,
        val id: Int = -1,
        val node: String = "",
        val name: String = "",
        /** Checking: 0 own radio, 1 repeater, 2 new version. */
        val at: Int = 0,
        /** Result of the check: "new", "current" or a problem code. */
        val outcome: String = "",
        val board: String = "",
        val source: String = "github",
        val from: String = "",
        val to: String = "",
        /** The host's job we follow (its start time), and the first progress seen. */
        val job: Long = 0,
        val p0At: Long = 0,
        val p0Sent: Long = 0,
        val ok: Boolean = false,
        val reason: String = "",
        val unsure: Boolean = false,
        /** The speed over the air: false is the fast one. */
        val slow: Boolean = false,
        val failedFast: Boolean = false,
    )

    /** Failures that another speed cannot help with. */
    private val NOT_SPEED = listOf("not_admin", "budget", "board", "sender_old", "up_to_date", "went_back", "stopped", "download")

    val flow = MutableStateFlow<Flow?>(null)
    /** "Use my own file instead of the latest release" (under Advanced). */
    val own = MutableStateFlow(false)

    private val scope = CoroutineScope(Dispatchers.Main)
    private var work: Job? = null

    /** A repeater's two replies to the version question: what it runs and which board it is. */
    private class Question(val node: String) {
        val answer = CompletableDeferred<String>()
        var current: Long? = null
        var board: Int? = null
    }

    private var question: Question? = null

    /** Repeaters in radio reach that answered the scan (address -> how well we heard it). */
    val hits = MutableStateFlow<Map<String, Int>>(emptyMap())

    // A repeater that has not announced itself since the program started is found by asking who is in radio reach.
    fun onScan(e: Ev.ScanAnswer) {
        if (flow.value?.repeater == true && e.role in 1..3) hits.value = hits.value + (e.addr to e.snr)
    }
    val PRODUCTS = mapOf("heltec-v4" to "Heltec V4", "xiao-nrf52840" to "XIAO nRF52840", "xiao-esp32s3" to "XIAO ESP32-S3", "wismesh-tag" to "WisMesh Tag")
    private val BOARD_NAMES = mapOf(1 to "xiao-nrf52840", 2 to "wismesh-tag", 3 to "heltec-v4", 4 to "xiao-esp32s3")

    fun onReply(from: String, inner: Ev?): Boolean {
        val q = question ?: return false
        if (q.node != from) return false
        when (inner) {
            is Ev.OtaState -> q.current = inner.current
            is Ev.Board -> q.board = inner.board
            is Ev.Error -> { q.answer.complete(if (inner.text.contains("not an administrator", ignoreCase = true)) "not_admin" else "no_answer"); return true }
            else -> return false
        }
        if (q.current != null && q.board != null) q.answer.complete("")
        return true
    }

    private suspend fun api(method: String, path: String, body: ByteArray? = null, type: okhttp3.MediaType = json): JSONObject? {
        val got = CompletableDeferred<JSONObject?>()
        call(method, path, body, type) { r -> take(r); got.complete(r.getOrNull()) }
        return got.await()
    }

    private suspend fun give(name: String, bytes: ByteArray) =
        api("POST", "/api/firmware/upload?source=github&name=" + Uri.encode(name), bytes, octet)

    /**
     * Looks for the newest release and gives it to the host, which checks the signatures. Without internet the
     * copy kept on the phone is given.
     */
    private suspend fun fetchRelease() {
        val online = withContext(Dispatchers.IO) { refreshCopy() }
        api("GET", "/api/firmware")
        var have = 0
        for (b in BOARDS) {
            val (manifest, image) = withContext(Dispatchers.IO) { saved(b) } ?: continue
            have++
            give("maarse-$b-ota.manifest", manifest)
            val there = data.value?.optJSONObject("github")?.optJSONArray("boards")?.let { l ->
                (0 until l.length()).map { l.getJSONObject(it) }.any { it.optString("name") == b && it.optBoolean("image") }
            } ?: false
            if (!there) give("maarse-$b-ota.bin", image)
        }
        if (!online) message.value = if (have == 0) "Could not reach GitHub." else "Could not reach GitHub. The firmware saved on this phone is used."
    }

    fun check() {
        busy.value = true
        scope.launch { fetchRelease(); api("GET", "/api/firmware"); busy.value = false }
    }

    fun home() {
        work?.cancel()
        question = null
        flow.value = null
    }

    fun go(step: Step) { flow.value = flow.value?.copy(step = step) }
    fun speed(slow: Boolean) { flow.value = flow.value?.copy(slow = slow) }

    fun choose(id: Int = -1, node: String = "") {
        flow.value = flow.value?.let { it.copy(id = if (id >= 0) id else it.id, node = node.ifEmpty { it.node }) }
    }

    private fun devices(d: JSONObject?): List<JSONObject> = d?.optJSONArray("devices").let { a -> (0 until (a?.length() ?: 0)).map { a!!.getJSONObject(it) } }

    /** The radios that can send a repeater its new firmware. */
    fun senders(d: JSONObject?) = devices(d).filter { it.optString("kind") != "wifi-modem" && it.optInt("board") != 0 }

    fun begin(repeater: Boolean) {
        val list = devices(data.value)
        val trial = list.firstOrNull { it.optBoolean("trial") }
        flow.value = Flow(repeater, id = list.firstOrNull()?.optInt("id") ?: -1)
        if (repeater) { hits.value = emptyMap(); Node.send(Cmd.getNeighbors()); Node.send(Cmd.scan()) }
        else if (trial != null) flow.value = flow.value?.copy(step = Step.TRIAL, id = trial.optInt("id"))
        else if (list.size <= 1) runCheck()
    }

    /** The newest firmware for a board: the release, or the person's own file if they chose that. */
    private fun offer(board: String): JSONObject? {
        val d = data.value ?: return null
        val list = if (own.value) d.optJSONArray("local") else d.optJSONObject("github")?.optJSONArray("boards")
        return (0 until (list?.length() ?: 0)).map { list!!.getJSONObject(it) }
            .firstOrNull { it.optString("name") == board && (!own.value || it.optBoolean("image")) }
    }

    private fun ver(v: Long) = "${v shr 16}.${(v shr 8) and 255}.${v and 255}"

    private fun set(f: (Flow) -> Flow) { flow.value = flow.value?.let(f) }

    private suspend fun fetchNew() {
        val gh = data.value?.optJSONObject("github")
        val stale = System.currentTimeMillis() / 1000 - (gh?.optLong("checked_at") ?: 0) > 600 || (gh?.optJSONArray("boards")?.length() ?: 0) == 0
        if (!own.value && stale) { fetchRelease(); api("GET", "/api/firmware") }
    }

    fun runCheck() {
        work?.cancel()
        flow.value = flow.value?.copy(step = Step.CHECK, at = 0) ?: return
        work = scope.launch { checkSteps() }
    }

    private suspend fun checkSteps() {
        fun problem(p: String) = set { it.copy(step = Step.CHECKED, outcome = p) }
        api("GET", "/api/firmware")
        waitForRadio()
        val f = flow.value ?: return
        val board: String
        val current: Long
        if (!f.repeater) {
            // A radio that reconnects gets a new number.
            val dev = devices(data.value).let { l -> l.firstOrNull { it.optInt("id") == f.id } ?: l.singleOrNull() } ?: return problem("no_radio")
            set { it.copy(id = dev.optInt("id")) }
            if (dev.optInt("state") == 255) return problem("silent")
            if (dev.optInt("state") == 5 || dev.optInt("board") == 0) return problem("cable")
            board = dev.optString("board_name")
            current = dev.optLong("current")
            set { it.copy(at = 2, name = PRODUCTS[board] ?: "Radio") }
            fetchNew()
        } else {
            val sender = senders(data.value).firstOrNull() ?: return problem(devices(data.value).filter { it.optString("kind") != "wifi-modem" }
                .let { l -> if (l.isEmpty()) "no_radio" else if (l.all { it.optInt("state") == 255 }) "silent" else "old_radio" })
            set { it.copy(at = 1, id = sender.optInt("id")) }
            val q = Question(f.node)
            question = q
            // Asked again until both replies are here: a repeater that has restarted needs two questions
            // to set up encryption again before it can answer, and a packet may be lost.
            // 90 s: a repeater that has just restarted was first reached again after 58 s (route search).
            val answered = withTimeoutOrNull(90_000) {
                var a: String? = null
                while (a == null) {
                    if (q.current == null || q.board == null) Node.send(Cmd.remote(Node.req(), f.node, Cmd.otaStatus()))
                    a = withTimeoutOrNull(11_000) { q.answer.await() }
                }
                a
            }
            question = null
            // The version without the board: a repeater too old to say what it is.
            val bad = answered ?: if (q.current != null) "board" else "no_answer"
            if (bad.isNotEmpty()) return problem(bad)
            board = BOARD_NAMES[q.board] ?: return problem("board")
            current = q.current ?: 0
            set { it.copy(at = 2, name = Node.label(f.node)) }
            fetchNew()
        }
        val o = offer(board) ?: return problem("download")
        set {
            it.copy(step = Step.CHECKED, outcome = if (o.optLong("version") > current) "new" else "current", board = board,
                source = if (own.value) "local" else "github", from = ver(current), to = o.optString("version_text"))
        }
    }

    fun start() {
        val f = flow.value ?: return
        flow.value = f.copy(step = Step.PROGRESS, job = 0, p0At = 0)
        work = scope.launch { startSteps(f) }
    }

    private fun fail(reason: String) = set { it.copy(step = Step.RESULT, ok = false, reason = reason, unsure = false) }

    /** Starts the update. From GitHub the app fetches the image first: the phone's host has no `curl`. */
    private suspend fun startSteps(f: Flow) {
        val t0 = System.currentTimeMillis() / 1000
        if (f.source == "github") {
            val got = withContext(Dispatchers.IO) { refreshCopy(); saved(f.board) } ?: return fail("download")
            give("maarse-${f.board}-ota.manifest", got.first)
            give("maarse-${f.board}-ota.bin", got.second)
        }
        val body = JSONObject().put("source", f.source)
        if (f.repeater) body.put("sender", f.id).put("node", f.node).put("board", f.board).put("profile", if (f.slow) 0 else 1) else body.put("id", f.id)
        val r = api("POST", if (f.repeater) "/api/firmware/fast" else "/api/firmware/update", body.toString().toByteArray())
        val job = r?.optJSONObject("job")
        if (r != null && job != null && job.optLong("started") >= t0 - 5) {
            set { it.copy(job = job.optLong("started")) }
            follow(r)
        } else {
            val m = r?.optString("message") ?: ""
            fail(if (m.contains("up to date", true)) "up_to_date" else if (Regex("GitHub|download|firmware for|image", RegexOption.IGNORE_CASE).containsMatchIn(m)) "download" else "")
        }
    }

    /** Follows the host's job: a running one is shown even after leaving the page and coming back. */
    fun follow(d: JSONObject) {
        val j = d.optJSONObject("job") ?: return
        val state = j.optString("state")
        if (flow.value == null && state == "running") {
            flow.value = Flow(j.optString("node").isNotEmpty() || j.optBoolean("fast"), Step.PROGRESS, j.optInt("id"), j.optString("node"), job = j.optLong("started"))
        }
        val f = flow.value ?: return
        if (f.step != Step.PROGRESS || f.job != j.optLong("started")) return
        val sent = j.optLong("sent")
        val total = j.optLong("total")
        if (state != "running") {
            val reason = j.optString("reason")
            val ok = state == "done"
            val unsure = !ok && total > 0 && sent >= total && reason != "went_back"
            val failedFast = f.failedFast || (f.repeater && !f.slow && !ok && !unsure && reason !in NOT_SPEED)
            flow.value = f.copy(step = Step.RESULT, ok = ok, reason = reason, unsure = unsure, failedFast = failedFast)
        } else if (sent > 0 && f.p0At == 0L) {
            flow.value = f.copy(p0At = System.currentTimeMillis(), p0Sent = sent)
        }
    }

    fun stop() = call("POST", "/api/firmware/stop", "{}".toByteArray()) { take(it) }

    /** "Keep this version" (true) or "Go back" (false) for a radio that is testing new firmware. */
    fun confirm(id: Int, keep: Boolean) =
        call("POST", "/api/firmware/confirm", """{"id":$id,"keep":$keep}""".toByteArray()) { take(it) }
}
