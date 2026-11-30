package dk.maarse.app

import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Sending war driving points to the server (docs/reference/war-driving-api.md): plain code, tested without a phone.
 * A point leaves the queue only when the server has said that it is stored or why it is not.
 */
object WarUpload {
    /** The most points in one request: the server takes 128 KB at a time. */
    const val BATCH = 200

    /** Who we are to the server. The key is made by the server and is the only proof of ownership. */
    interface Account {
        var key: String?
        var nickname: String?
    }

    /** One request below `/api/public/wardriving/`: the status and the answer. Throws [IOException] without a connection. */
    interface Http {
        fun call(method: String, path: String, key: String?, body: String?): Pair<Int, String>
    }

    enum class Problem(val text: String) {
        NO_NETWORK("No connection to the war driving server. The points are sent later."),
        NICKNAME_TAKEN("That nickname is taken. Choose another, or leave it empty."),
        BAD_NICKNAME("A nickname is 3 to 20 letters, digits, spaces, - _ or ."),
        UNKNOWN_KEY("The server no longer knows your key. \"Delete my data\" starts afresh."),
        BLOCKED("The server has blocked this contributor."),
        NOT_ACCEPTING("This server does not receive war driving."),
        TOO_MANY("The server asks to wait a little. The points are sent later."),
        FULL("The server's war driving storage is full."),
        SERVER("The server did not answer as expected. The points are sent later."),
    }

    data class Result(val sent: Int, val refused: Map<String, Int>, val problem: Problem?)

    private fun problemOf(status: Int) = when (status) {
        400 -> Problem.SERVER
        401 -> Problem.UNKNOWN_KEY
        403 -> Problem.BLOCKED
        404 -> Problem.NOT_ACCEPTING
        409 -> Problem.NICKNAME_TAKEN
        429 -> Problem.TOO_MANY
        507 -> Problem.FULL
        else -> Problem.SERVER
    }

    private fun nicknameBody(nickname: String?) = JSONObject().put("nickname", nickname ?: JSONObject.NULL).toString()

    /** Registers if needed. Null when there is a key. */
    private fun register(account: Account, http: Http): Problem? {
        if (account.key != null) return null
        val (status, body) = http.call("POST", "contributor", null, nicknameBody(account.nickname))
        if (status == 400) return Problem.BAD_NICKNAME
        if (status != 200) return problemOf(status)
        val key = runCatching { JSONObject(body).getString("key") }.getOrNull() ?: return Problem.SERVER
        account.key = key
        return null
    }

    /** Sends everything waiting in [queue]. */
    fun send(queue: TripStore, account: Account, http: Http): Result {
        var sent = 0
        val refused = HashMap<String, Int>()
        fun done(problem: Problem?) = Result(sent, refused, problem)
        try {
            while (true) {
                val batch = queue.all().take(BATCH)
                if (batch.isEmpty()) return done(null)
                register(account, http)?.let { return done(it) }
                val body = JSONObject().put("points", JSONArray(batch.map(WarDrive::json))).toString()
                val (status, answer) = http.call("POST", "points", account.key, body)
                if (status != 200) return done(problemOf(status))
                val reply = runCatching { JSONObject(answer) }.getOrNull() ?: return done(Problem.SERVER)
                val accepted = reply.optJSONArray("accepted") ?: return done(Problem.SERVER)
                val no = reply.optJSONArray("refused") ?: return done(Problem.SERVER)
                val gone = HashSet<String>()
                for (i in 0 until accepted.length()) gone += accepted.getString(i)
                sent += gone.size
                for (i in 0 until no.length()) {
                    val o = no.getJSONObject(i)
                    gone += o.optString("id")
                    refused.merge(o.optString("reason"), 1, Int::plus)
                }
                // An answer that settles none of them would be asked about for ever.
                if (batch.none { it.id in gone }) return done(Problem.SERVER)
                queue.remove(gone)
            }
        } catch (_: IOException) {
            return done(Problem.NO_NETWORK)
        } catch (_: org.json.JSONException) {
            return done(Problem.SERVER)
        }
    }

    /** Changes the nickname on the server, if there is a contributor there yet. */
    fun rename(account: Account, http: Http, nickname: String?): Problem? {
        val key = account.key
        if (key != null) {
            val status = try { http.call("PATCH", "contributor", key, nicknameBody(nickname)).first } catch (_: IOException) { return Problem.NO_NETWORK }
            if (status == 400) return Problem.BAD_NICKNAME
            if (status != 200) return problemOf(status)
        }
        account.nickname = nickname
        return null
    }

    /** Takes one trip, or everything, off the upload queue. */
    fun forget(store: TripStore, trip: String?) {
        if (trip == null) store.remove(store.all().mapTo(HashSet()) { it.id }) else store.deleteTrip(trip)
    }

    /**
     * Deletes one trip, or everything with [trip] null. It leaves the queue at once, so it is never uploaded
     * afterwards; then it is deleted on the server, and only then here, so that a failure leaves the person able to
     * try again. Null when it is done.
     */
    fun delete(saved: TripStore, queue: TripStore, account: Account, http: Http, trip: String?): Problem? {
        forget(queue, trip)
        val key = account.key
        if (key != null) {
            val status = try {
                http.call("DELETE", if (trip == null) "mine" else "mine?trip=$trip", key, null).first
            } catch (_: IOException) { return Problem.NO_NETWORK }
            // A key the server does not know has nothing there to delete: forget it.
            if (status == 401) account.key = null else if (status != 200) return problemOf(status)
        }
        forget(saved, trip)
        if (trip == null) account.nickname = null
        return null
    }
}

/** The requests over the internet. [server] is its address, for example https://nj01.dk.eu.maarse.dk. */
class WarHttp(private val server: String) : WarUpload.Http {
    override fun call(method: String, path: String, key: String?, body: String?): Pair<Int, String> {
        val url = server.trim().trimEnd('/') + "/api/public/wardriving/" + path
        val request = try {
            Request.Builder().url(url).apply {
                if (key != null) header("Authorization", "Bearer $key")
                method(method, body?.toRequestBody("application/json".toMediaType()))
            }.build()
        } catch (e: IllegalArgumentException) {
            throw IOException("not a server address", e)
        }
        client.newCall(request).execute().use { return it.code to (it.body?.string() ?: "") }
    }

    private companion object {
        val client by lazy {
            OkHttpClient.Builder().connectTimeout(10, TimeUnit.SECONDS).writeTimeout(30, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()
        }
    }
}
