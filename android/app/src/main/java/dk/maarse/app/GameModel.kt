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

/** What a game message says as an event, for the one small line the chat shows instead of a bubble. */
data class GameEvent(val kind: String, val game: String)

private val EVENT_LINES = listOf(
    "challenge" to Regex("^Shall we play (.+)\\?$"),
    "play" to Regex("^(.+): my move$"),
    "decline" to Regex("^(.+): no thanks$"),
    "resign" to Regex("^(.+): I give up$"),
    "withdraw" to Regex("^(.+): I take it back$"),
)

/** The event of a game message (challenge, play, decline, resign, withdraw) and the game's name, or null when the line is not one of ours. */
fun GameText.event(text: String): GameEvent? {
    val line = shown(text)
    for ((kind, re) in EVENT_LINES) re.find(line)?.let { return GameEvent(kind, it.groupValues[1]) }
    return null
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

/** `choices`: the languages of a word game as (key, name) pairs, null for games without a choice of that kind. */
data class GameKind(val game: String, val name: String, val rules: String, val firstChoice: Boolean, val choices: List<Pair<String, String>>? = null)

/** The answer to one request: whether it worked, what to send and every game. */
class GameReply(
    val error: String?,
    val send: List<Pair<String, String>>,
    val games: List<Game>?,
    val catalog: List<GameKind>,
    val preview: JSONObject? = null,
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
                o.optJSONArray("catalog").objects().map { k ->
                    GameKind(k.getString("game"), k.getString("name"), k.getString("rules"), k.getBoolean("first_choice"),
                        k.optJSONArray("choices").objects().map { it.getString("key") to it.getString("name") }.takeIf { k.has("choices") })
                },
                o.optJSONObject("preview"),
            )
        }
    }
}

/** What the chess board does with a tap on a square (the web client's `choose`/`onclick`). */
sealed interface ChessTap {
    /** Select (or unselect, `null`) a piece. */
    data class Select(val square: Int?) : ChessTap
    /** Several moves reach the square: ask which piece the pawn becomes (move texts like "e7e8q"). */
    data class Promotion(val moves: List<String>) : ChessTap
    /** One move: preview it. */
    data class Preview(val move: String) : ChessTap
}

/** Pure logic of the chess and backgammon screens; the wording and rules match the web client. */
object GameBoards {
    class ChessMove(val from: Int, val to: Int, val text: String)

    fun chessMoves(board: JSONObject): List<ChessMove> {
        val a = board.optJSONArray("moves") ?: return emptyList()
        return (0 until a.length()).map { a.getJSONArray(it).let { m -> ChessMove(m.getInt(0), m.getInt(1), m.getString(2)) } }
    }

    fun chessTap(moves: List<ChessMove>, sel: Int?, i: Int): ChessTap {
        val found = if (sel == null) emptyList() else moves.filter { it.from == sel && it.to == i }
        return when {
            found.size > 1 -> ChessTap.Promotion(found.map { it.text })
            found.size == 1 -> ChessTap.Preview(found[0].text)
            else -> ChessTap.Select(if (sel == i) null else i)
        }
    }

    /** Algebraic name of square index `i` seen from our side. */
    fun squareName(i: Int, white: Boolean): String {
        val file = if (white) i % 8 else 7 - i % 8
        val rank = if (white) 8 - (i shr 3) else (i shr 3) + 1
        return "abcdefgh"[file].toString() + rank
    }

    /** The move text sent: a trailing "=" offers a draw. */
    fun chessSend(part: String, offerDraw: Boolean) = part + if (offerDraw) "=" else ""

    val CHESS_END = mapOf(
        "mate" to "Checkmate.",
        "stalemate" to "Stalemate: no move is possible. A draw.",
        "repetition" to "The same position three times. A draw.",
        "fifty" to "50 moves without a capture or a pawn move. A draw.",
        "material" to "Too few pieces to checkmate. A draw.",
        "agreed" to "A draw by agreement.",
    )

    class Step(val from: Int, val die: Int, val to: Int)

    fun steps(board: JSONObject): List<Step> {
        val a = board.optJSONArray("steps") ?: return emptyList()
        return (0 until a.length()).map { a.getJSONArray(it).let { s -> Step(s.getInt(0), s.getInt(1), s.getInt(2)) } }
    }

    /** Two dice may reach the same place when bearing off: use the smaller one and keep the larger for later. */
    fun stepTo(steps: List<Step>, sel: Int?, to: Int): Step? =
        if (sel == null) null else steps.filter { it.from == sel && it.to == to }.minByOrNull { it.die }

    /** The part of a move one step makes: "from.die". */
    fun stepPart(s: Step) = "${s.from}.${s.die}"

    /** The parts joined for a preview ("from.die,..."). */
    fun join(parts: List<String>) = parts.joinToString(",")

    /** What "Send move" sends: the steps joined, or "pass" when nothing could move. */
    fun backgammonSend(parts: List<String>) = if (parts.isEmpty()) "pass" else join(parts)

    /** Which of the dice shown are already used, given the dice still `left`. */
    fun usedDice(dice: List<Int>, left: List<Int>): List<Pair<Int, Boolean>> {
        val faces = if (dice.size == 2 && dice[0] == dice[1]) List(4) { dice[0] } else dice
        val rest = left.toMutableList()
        return faces.map { n -> val i = rest.indexOf(n); if (i >= 0) rest.removeAt(i); n to (i < 0) }
    }

    /** The line about the other side's last turn (null: nothing to say). `who` is their name. */
    fun lastTurn(mine: Boolean, moved: Int, a: Int, b: Int, who: String, tr: (String, Array<Any>) -> String): String? =
        if (mine) (if (moved == 0) tr("You rolled {0} and {1} and could not move.", arrayOf(a, b)) else null)
        else if (moved > 0) tr("{0} rolled {1} and {2}.", arrayOf(who, a, b))
        else tr("{0} rolled {1} and {2} and could not move.", arrayOf(who, a, b))

    // ---- the word tile game (the web client's GM_BOARDS.words) ----

    /** The rack without the tiles already put on the board: a blank part ("r.c.L*") uses the "?" tile. */
    fun wordsLeft(rack: List<String>, parts: List<String>): List<String> {
        val left = rack.toMutableList()
        for (p in parts) {
            val i = left.indexOf(if (p.endsWith("*")) "?" else p.split(".")[2])
            if (i >= 0) left.removeAt(i)
        }
        return left
    }

    /** The part a tile on a square makes: "row.col.L", with a trailing "*" for a blank. Null: a blank without a letter. */
    fun wordsPart(pos: Int, size: Int, tile: String, letter: String?): String? {
        val l = if (tile == "?") letter ?: return null else tile
        return "${pos / size}.${pos % size}.$l" + if (tile == "?") "*" else ""
    }

    /** The parts without the tile put on `pos`. */
    fun wordsWithout(parts: List<String>, pos: Int, size: Int) =
        parts.filter { p -> p.split(".").let { it[0].toInt() * size + it[1].toInt() } != pos }

    /** The text sent to swap the rack tiles at these places (a blank is "?"). */
    fun wordsSwap(left: List<String>, picked: List<Int>) = "swap:" + picked.joinToString("") { left[it] }

    /** The squares of the board that are new in the move being made. */
    fun wordsPlaced(b: JSONObject, hasParts: Boolean): Set<Int> {
        val a = if (hasParts) b.optJSONArray("placed") else null
        return if (a == null) emptySet() else (0 until a.length()).map { a.getInt(it) }.toSet()
    }

    /** A lower case letter on the board is a blank. */
    fun wordsIsBlank(cell: String) = cell.isNotEmpty() && cell == cell.lowercase() && cell != cell.uppercase()

    /** The premium square: 2W, 3W, 2L or 3L (null: none). */
    fun wordsPremium(p: Char): String? = when (p) { 'D' -> "2W"; 'T' -> "3W"; 'd' -> "2L"; 't' -> "3L"; else -> null }

    /** What to tell the person about the next step; same texts as the web client. */
    fun wordsHint(blankPicked: Boolean, letter: String?, selected: Boolean) =
        if (blankPicked && letter == null) "Choose the letter the blank stands for, then tap a square."
        else if (!selected) "Drag a tile onto the board, or tap a tile and then a square." else "Now tap a square."

    /**
     * How far above the finger the lifted piece is drawn and tested: about one square (as drawn, zoom included), never less than
     * [minPx] (so the finger does not hide it) and never more than [maxPx]. The web client uses the same rule (gmLift).
     */
    /** Where the finger is along one axis, given the centre of the square on screen, the finger inside the square (unzoomed) and the square's unzoomed size. */
    fun fingerAxis(centre: Float, local: Float, size: Float, zoom: Float) = centre + (local - size / 2f) * zoom

    fun lift(cellPx: Float, minPx: Float, maxPx: Float) = cellPx.coerceIn(minPx, maxPx)

    // ---- Tilewords drag and drop: pure helpers (the web client has the same in gmCellAt, gmSlotAt, gmArrange, gmReorder) ----

    /**
     * The square of an n x n board under a screen point, or null outside the board. The board is drawn inside a box that starts at
     * ([left], [top]) and is [width] x [height] pixels, zoomed by [zoom] and moved by ([panX], [panY]) (zoom and pan as drawn).
     */
    fun squareAt(x: Float, y: Float, left: Float, top: Float, width: Float, height: Float, zoom: Float, panX: Float, panY: Float, n: Int): Int? {
        val cx = (x - left - panX) / zoom
        val cy = (y - top - panY) / zoom
        if (x < left || y < top || x >= left + width || y >= top + height) return null
        if (cx < 0f || cy < 0f || cx >= width || cy >= height) return null
        return (cy / height * n).toInt().coerceIn(0, n - 1) * n + (cx / width * n).toInt().coerceIn(0, n - 1)
    }

    /**
     * The backgammon point under a screen point, or null outside the board. The board is two rows of 13 columns (six points, the bar
     * which is 0.8 of a point wide, six points): the top row is 13..24, the bottom row 12..1. The bar answers 0 (top) or 25 (bottom).
     * The web client does the same with the element under the pointer.
     */
    fun pointAt(x: Float, y: Float, left: Float, top: Float, width: Float, height: Float): Int? {
        if (x < left || y < top || x >= left + width || y >= top + height) return null
        val u = (x - left) / width * 12.8f
        val col = if (u < 6f) u.toInt() else if (u < 6.8f) 6 else ((u - 0.8f).toInt() + 1).coerceAtMost(12)
        val topRow = y - top < height / 2f
        return if (topRow) (if (col < 6) 13 + col else if (col == 6) 0 else 19 + (col - 7)) else (if (col < 6) 12 - col else if (col == 6) 25 else 6 - (col - 7))
    }

    /** One text for one thing and another for several ("1 tile", "2 tiles"); the texts are translated as whole sentences. */
    fun plural(n: Int, one: String, many: String) = if (n == 1) one else many

    /** The slot whose centre is nearest to [x]. */
    fun slotAt(centres: List<Float>, x: Float): Int = centres.indices.minByOrNull { Math.abs(centres[it] - x) } ?: 0

    /** The rack in the order the person chose: the tiles of [order] still left first (in that order), new tiles after. */
    fun rackArrange(order: List<String>, left: List<String>): List<String> {
        val pool = left.toMutableList()
        val out = ArrayList<String>()
        for (t in order) { val i = pool.indexOf(t); if (i >= 0) { out.add(t); pool.removeAt(i) } }
        out.addAll(pool)
        return out
    }

    /** Moves the tile at [from] to the place [to] (clamped). */
    fun rackReorder(list: List<String>, from: Int, to: Int): List<String> {
        val a = list.toMutableList()
        val x = a.removeAt(from)
        a.add(to.coerceIn(0, a.size), x)
        return a
    }

    /** The parts after the tile put on [from] is moved to [to]; null when nothing is on [from] or it does not move. */
    fun wordsMovePart(parts: List<String>, from: Int, to: Int, size: Int): List<String>? {
        if (from == to) return null
        val i = parts.indexOfFirst { p -> p.split(".").let { it[0].toInt() * size + it[1].toInt() } == from }
        if (i < 0) return null
        val rest = parts[i].split(".").drop(2).joinToString(".")
        return parts.mapIndexed { j, p -> if (j == i) "${to / size}.${to % size}.$rest" else p }
    }
}
