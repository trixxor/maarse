package dk.maarse.app

import org.json.JSONArray
import org.json.JSONObject

/** The text of a game message: a line for people and the game's bytes, which no screen shows. */
object GameText {
    private val BYTES = Regex(" \\[mg1:[A-Za-z0-9_-]{8,}]$")

    fun isGame(text: String) = BYTES.containsMatchIn(text)

    /** What people read (and hear in the car). */
    fun shown(text: String): String =
        if (isGame(text)) text.replace(BYTES, "").replace(" (Needs Games in Må:rse.)", "") else text

    /** A message as a screen, a notification or the car gives it: a game's line is translated, people's words are not. */
    fun display(text: String): String = if (isGame(text)) tr(shown(text)) else text
}

/** One game as the shared rules describe it (`maarse_hostrules::games`). */
data class Game(
    val peer: String,
    val id: String,
    val game: String,
    val name: String,
    val rules: String,
    val status: String,
    val yourTurn: Boolean,
    val finished: Boolean,
    val gaveUp: Boolean,
    val sendAgain: Boolean,
    val warning: String?,
    val board: JSONObject,
) {
    /** The person has something to do here. */
    val mine get() = yourTurn || status == "invited"

    /** The status in words; `who` is the other player's name. */
    fun statusWords(who: String, tr: (String, String) -> String): String = tr(
        when (status) {
            "invited" -> "{0} asks you to play"
            "your_turn" -> "Your turn"
            "offered", "waiting" -> "Waiting for {0}"
            "won" -> if (gaveUp) "You won: {0} gave up" else "You won"
            "lost" -> if (gaveUp) "You gave up" else "You lost"
            "draw" -> "A draw"
            "declined" -> "{0} said no"
            "refused" -> "You said no"
            "cancelled" -> "The game was taken back"
            else -> "Played on your other screen"
        },
        who,
    )
}

data class GameKind(val game: String, val name: String, val rules: String, val firstChoice: Boolean)

/** The answer to one request: whether it worked, what to send and every game. */
class GameReply(
    val error: String?,
    val send: List<Pair<String, String>>,
    val games: List<Game>?,
    val catalog: List<GameKind>,
) {
    companion object {
        private fun JSONArray?.objects(): List<JSONObject> = if (this == null) emptyList() else (0 until length()).map { getJSONObject(it) }

        fun parse(json: String): GameReply {
            val o = JSONObject(json)
            return GameReply(
                if (o.optBoolean("ok")) null else o.optString("error"),
                o.optJSONArray("send").objects().map { it.getString("peer") to it.getString("text") },
                o.optJSONArray("games")?.objects()?.map {
                    Game(
                        it.getString("peer"), it.getString("id"), it.getString("game"), it.getString("name"), it.getString("rules"),
                        it.getString("status"), it.getBoolean("your_turn"), it.getBoolean("finished"), it.getBoolean("gave_up"),
                        it.getBoolean("send_again"), if (it.isNull("warning")) null else it.getString("warning"), it.getJSONObject("board"),
                    )
                },
                o.optJSONArray("catalog").objects().map { GameKind(it.getString("game"), it.getString("name"), it.getString("rules"), it.getBoolean("first_choice")) },
            )
        }
    }
}
