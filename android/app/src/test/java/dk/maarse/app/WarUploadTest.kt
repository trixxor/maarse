package dk.maarse.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assume.assumeNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException

/** Sending the saved points: nothing may leave the queue before the server has said what became of it. */
class WarUploadTest {
    @get:Rule val folder = TemporaryFolder()

    private fun point(n: Int, trip: Char = 'a') = WarDrive.Point(
        id = "%032x".format(n), trip = trip.toString().repeat(32), t = System.currentTimeMillis() - 60_000 + n,
        lat = 56.1 + n * 0.00001, lon = 10.2, from = PositionSource.From.RADIO, accM = null, node = "c".repeat(32), snr = 1, rssi = -80,
        radio = WarDrive.Radio(869_618, 62_500, 8, 5, 22),
        equipment = WarDrive.Equipment(null, WarDrive.Antenna.BUILTIN, null, WarDrive.Placement.INSIDE, ""),
        app = "android test",
    )

    private fun queue(count: Int) = TripStore(folder.newFile()).also { q -> (1..count).forEach { q.add(point(it)) } }

    private class Account(override var key: String? = null, override var nickname: String? = null) : WarUpload.Account

    /** A server that accepts everything, records what it is asked and can be told to answer otherwise. */
    private class Fake : WarUpload.Http {
        val asked = mutableListOf<String>()
        val batches = mutableListOf<Int>()
        var answer: ((method: String, path: String) -> Pair<Int, String>?) = { _, _ -> null }
        override fun call(method: String, path: String, key: String?, body: String?): Pair<Int, String> {
            asked += "$method $path ${key ?: "-"}"
            answer(method, path)?.let { return it }
            return when (path) {
                "contributor" -> 200 to "{\"id\":\"${"1".repeat(32)}\",\"key\":\"secret\"}"
                "points" -> {
                    val points = JSONObject(body!!).getJSONArray("points")
                    batches += points.length()
                    val ids = JSONArray((0 until points.length()).map { points.getJSONObject(it).getString("id") })
                    200 to JSONObject().put("accepted", ids).put("refused", JSONArray()).toString()
                }
                else -> 200 to "{\"deleted\":0}"
            }
        }
    }

    @Test fun registersOnceAndSendsInBatchesOfAtMost200() {
        val q = queue(450)
        val account = Account(nickname = "Driver")
        val server = Fake()
        val result = WarUpload.send(q, account, server)
        assertEquals(listOf(200, 200, 50), server.batches)
        assertEquals("secret", account.key)
        assertEquals(WarUpload.Result(sent = 450, refused = emptyMap(), problem = null), result)
        assertEquals(0, q.all().size)
        assertEquals(1, server.asked.count { it.startsWith("POST contributor") })
        // Nothing waiting: nothing is asked.
        server.asked.clear()
        WarUpload.send(q, account, server)
        assertEquals(emptyList<String>(), server.asked)
    }

    @Test fun aRefusedPointLeavesTheQueueAndIsCounted() {
        val q = queue(2)
        val server = Fake()
        server.answer = { _, path ->
            if (path == "points") 200 to "{\"accepted\":[\"${"%032x".format(1)}\"],\"refused\":[{\"id\":\"${"%032x".format(2)}\",\"reason\":\"outside\"}]}" else null
        }
        assertEquals(WarUpload.Result(1, mapOf("outside" to 1), null), WarUpload.send(q, Account("secret"), server))
        assertEquals(0, q.all().size)
    }

    @Test fun nothingLeavesTheQueueWhenTheServerDoesNotConfirm() {
        for ((status, problem) in listOf(
            401 to WarUpload.Problem.UNKNOWN_KEY, 403 to WarUpload.Problem.BLOCKED, 404 to WarUpload.Problem.NOT_ACCEPTING,
            429 to WarUpload.Problem.TOO_MANY, 507 to WarUpload.Problem.FULL, 500 to WarUpload.Problem.SERVER,
        )) {
            val q = queue(3)
            val server = Fake().apply { answer = { _, _ -> status to "{\"error\":\"x\"}" } }
            assertEquals(problem, WarUpload.send(q, Account("secret"), server).problem)
            assertEquals(3, q.all().size)
        }
        val q = queue(3)
        val down = object : WarUpload.Http {
            override fun call(method: String, path: String, key: String?, body: String?): Pair<Int, String> = throw IOException("no network")
        }
        assertEquals(WarUpload.Problem.NO_NETWORK, WarUpload.send(q, Account("secret"), down).problem)
        // An answer that is not what was expected (a captive portal) confirms nothing.
        val portal = Fake().apply { answer = { _, _ -> 200 to "<html>log in</html>" } }
        assertEquals(WarUpload.Problem.SERVER, WarUpload.send(q, Account("secret"), portal).problem)
        assertEquals(3, q.all().size)
    }

    @Test fun aTakenNicknameStopsBeforeAnythingIsSent() {
        val q = queue(3)
        val account = Account(nickname = "Driver")
        val server = Fake().apply { answer = { _, path -> if (path == "contributor") 409 to "{\"error\":\"nickname taken\"}" else null } }
        assertEquals(WarUpload.Problem.NICKNAME_TAKEN, WarUpload.send(q, account, server).problem)
        assertNull(account.key)
        assertEquals(3, q.all().size)
        assertEquals(emptyList<Int>(), server.batches)
    }

    @Test fun deletingRemovesFromTheServerFirstAndThenHere() {
        val saved = TripStore(folder.newFile())
        val q = TripStore(folder.newFile())
        listOf(point(1, 'a'), point(2, 'b')).forEach { saved.add(it); q.add(it) }
        val down = Fake().apply { answer = { _, _ -> 500 to "{}" } }
        assertEquals(WarUpload.Problem.SERVER, WarUpload.delete(saved, q, Account("secret"), down, "a".repeat(32)))
        // What was asked to be deleted is never uploaded afterwards; it stays here so the person can try again.
        assertEquals(2, saved.all().size)
        assertEquals(listOf("b".repeat(32)), q.all().map { it.trip })
        val server = Fake()
        assertNull(WarUpload.delete(saved, q, Account("secret"), server, "a".repeat(32)))
        assertEquals(listOf("DELETE mine?trip=${"a".repeat(32)} secret"), server.asked)
        assertEquals(listOf("b".repeat(32)), saved.all().map { it.trip })
        assertEquals(1, q.all().size)
        server.asked.clear()
        assertNull(WarUpload.delete(saved, q, Account("secret"), server, null))
        assertEquals(listOf("DELETE mine secret"), server.asked)
        assertEquals(0, saved.all().size + q.all().size)
        // Never uploaded: only the phone has anything to delete.
        saved.add(point(3))
        val never = Fake()
        assertNull(WarUpload.delete(saved, q, Account(), never, null))
        assertEquals(emptyList<String>(), never.asked)
        assertEquals(0, saved.all().size)
    }

    /**
     * Against a real server, only when asked: MAARSE_WD_SERVER=http://127.0.0.1:port. Registers, uploads, reads the
     * point back as its owner and deletes everything again.
     */
    @Test fun againstARealServer() {
        val address = System.getenv("MAARSE_WD_SERVER")
        assumeNotNull(address)
        val http = WarHttp(address)
        val q = queue(250)
        val account = Account(nickname = "Live test ${System.currentTimeMillis() % 100000}")
        val result = WarUpload.send(q, account, http)
        assertEquals(WarUpload.Result(250, emptyMap(), null), result)
        val mine = http.call("GET", "mine?since=0", account.key, null)
        assertEquals(200, mine.first)
        assertEquals(250, JSONObject(mine.second).getJSONArray("points").length())
        assertNotNull(account.key)
        assertEquals(250, JSONObject(http.call("DELETE", "mine", account.key, null).second).getInt("deleted"))
    }
}
