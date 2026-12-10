package dk.maarse.app

import android.content.Context
import android.util.AtomicFile
import kotlinx.coroutines.flow.MutableStateFlow
import org.json.JSONObject
import java.io.File

/**
 * Games between two contacts. The rules and the protocol are Rust, the same as
 * the web client's (`maarse_hostrules::games`); the app keeps its games, one
 * file per node address, and sends their messages. All calls on the main thread.
 */
object Games {
    val games = MutableStateFlow<List<Game>>(emptyList())
    val catalog = MutableStateFlow<List<GameKind>>(emptyList())
    /** The board a "preview" request answered with (the unsent parts of a move made), else null. */
    var preview: JSONObject? = null
        private set
    private var dir: File? = null
    private var me: String? = null

    init { System.loadLibrary("maarse_android") }

    @JvmStatic private external fun nativeWordList(lang: String, text: String): Int

    @JvmStatic private external fun nativeCall(store: String, request: String): String?

    fun init(context: Context) {
        dir = File(context.filesDir, "games")
        words = File(context.filesDir, "words")
    }

    private var words: File? = null
    private val loaded = HashMap<String, Long>()

    /**
     * Word lists for the word game: files/words/<language>.txt (da.txt, en.txt), one word per line.
     * Read again when a file changes. No list is bundled; they are installed separately.
     */
    private fun loadWordLists() {
        val files = words?.listFiles { f -> f.extension == "txt" } ?: return
        for (f in files) {
            if (loaded[f.name] == f.lastModified()) continue
            runCatching { nativeWordList(f.nameWithoutExtension, f.readText()) }
            loaded[f.name] = f.lastModified()
        }
    }

    /** The node has told us its address. */
    fun connected(addr: String) {
        if (me != addr) { me = addr; games.value = emptyList() }
        call("list")
    }

    /** A direct message from or to `peer`, whose sender the node has checked. */
    fun receive(peer: String, text: String, outgoing: Boolean = false, ts: Long = 0) {
        if (GameText.isGame(text)) call("receive", peer, text = text, outgoing = outgoing, ts = ts)
    }

    /** One request; the error in words, or null when it worked. */
    fun call(op: String, peer: String = "", game: String = "", id: String = "", choice: String = "", text: String = "", outgoing: Boolean = false, ts: Long = 0): String? {
        preview = null
        loadWordLists()
        val node = me ?: return "Connect to your node first"
        val folder = dir ?: return "Connect to your node first"
        return runCatching {
            val file = AtomicFile(File(folder.apply { mkdirs() }, "$node.json"))
            val store = if (file.baseFile.exists()) String(file.readFully()) else ""
            val request = JSONObject().put("op", op).put("peer", peer).put("game", game).put("id", id).put("choice", choice)
                .put("text", text).put("outgoing", outgoing).put("ts", ts).put("now", System.currentTimeMillis() / 1000)
            val answer = nativeCall(store, request.toString()) ?: return "The games cannot be read"
            val reply = GameReply.parse(answer.substringBefore('\n'))
            // Saved before anything is sent: a move that is not kept must not leave.
            val save = answer.substringAfter('\n', "")
            if (save.isNotEmpty()) {
                val out = file.startWrite()
                try { out.write(save.toByteArray()); file.finishWrite(out) } catch (e: Exception) { file.failWrite(out); throw e }
            }
            preview = reply.preview
            reply.games?.let { games.value = it; catalog.value = reply.catalog }
            reply.send.forEach { (to, message) -> Node.sendText("dm:$to", message) }
            reply.error
        }.getOrElse { Node.note("Games: ${it.message}"); "The games cannot be saved" }
    }
}
