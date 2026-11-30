package dk.maarse.app

import android.content.Context
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * The phone's side of sharing war driving: when to upload, who we are to the server, and what the page shows.
 * Everything that talks to the server runs on one thread, one thing at a time.
 */
object WarSync {
    const val DEFAULT_SERVER = "https://nj01.dk.eu.maarse.dk"
    private const val EVERY_MS = 60_000L

    data class State(
        val waiting: Int = 0, val sent: Int = 0, val refused: Map<String, Int> = emptyMap(),
        val problem: WarUpload.Problem? = null, val busy: Boolean = false,
    )

    val state = MutableStateFlow(State())

    private val worker by lazy { Executors.newSingleThreadExecutor() }
    @Volatile private var triedAt = 0L

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences("wardriving", Context.MODE_PRIVATE)

    /** The server the points go to. */
    fun server(context: Context): String = prefs(context).getString("server", null)?.ifBlank { null } ?: DEFAULT_SERVER

    /** Another server has its own contributors: the key and nickname of the old one are kept for it. */
    fun setServer(context: Context, address: String) {
        prefs(context).edit().putString("server", address.trim().trimEnd('/')).apply()
        state.update { it.copy(problem = null) }
    }

    fun account(context: Context): WarUpload.Account {
        val p = prefs(context)
        val server = server(context)
        return object : WarUpload.Account {
            override var key: String?
                get() = p.getString("key $server", null)
                set(v) = p.edit().putString("key $server", v).apply()
            override var nickname: String?
                get() = p.getString("nickname", null)
                set(v) = p.edit().putString("nickname", v).apply()
        }
    }

    /** The waiting points go out now if [now] is set, otherwise at most once a minute. */
    fun due(context: Context, now: Boolean = false) {
        val app = context.applicationContext
        val queue = Mapping.queue(app)
        val waiting = queue.all().size
        state.update { it.copy(waiting = waiting) }
        if (waiting == 0 || (!now && SystemClock.elapsedRealtime() - triedAt < EVERY_MS)) return
        triedAt = SystemClock.elapsedRealtime()
        worker.execute {
            state.update { it.copy(busy = true) }
            val result = WarUpload.send(queue, account(app), WarHttp(server(app)))
            state.update {
                val refused = HashMap(it.refused)
                result.refused.forEach { (reason, n) -> refused.merge(reason, n, Int::plus) }
                State(queue.all().size, it.sent + result.sent, refused, result.problem, false)
            }
        }
    }

    /** Runs [work] with the server and gives its problem (null: done) to [done] on the main thread. */
    private fun ask(context: Context, work: (WarUpload.Http) -> WarUpload.Problem?, done: (WarUpload.Problem?) -> Unit) {
        val app = context.applicationContext
        worker.execute {
            val problem = work(WarHttp(server(app)))
            state.update { it.copy(waiting = Mapping.queue(app).all().size, problem = problem) }
            Node.post { done(problem) }
        }
    }

    fun rename(context: Context, nickname: String?, done: (WarUpload.Problem?) -> Unit) =
        ask(context, { WarUpload.rename(account(context), it, nickname) }, done)

    /** Deletes one trip, or everything with [trip] null, here and on the server. A running trip is stopped first. */
    fun delete(context: Context, trip: String?, done: (WarUpload.Problem?) -> Unit) {
        val app = context.applicationContext
        // Off the queue before the trip stops, since stopping uploads what is waiting.
        WarUpload.forget(Mapping.queue(app), trip)
        Mapping.stop()
        ask(app, { WarUpload.delete(Mapping.store(app), Mapping.queue(app), account(app), it, trip) }, done)
    }

    /** The top list as lines of name and number of cells; null when it cannot be read. */
    fun top(context: Context, done: (List<Pair<String, Int>>?) -> Unit) {
        val app = context.applicationContext
        worker.execute {
            val list = runCatching {
                val (status, body) = WarHttp(server(app)).call("GET", "top", null, null)
                check(status == 200)
                val all = JSONObject(body).getJSONArray("all")
                (0 until all.length()).map { all.getJSONObject(it).getString("nickname") to all.getJSONObject(it).getInt("cells") }
            }.getOrNull()
            Node.post { done(list) }
        }
    }
}
