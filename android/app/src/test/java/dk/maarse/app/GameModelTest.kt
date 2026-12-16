package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GameModelTest {
    @Test
    fun gameBytesAreNeverShown() {
        val move = "Four in a row: my move [mg1:AQEBAgMEAQBhYmNkZWYD]"
        assertTrue(GameText.isGame(move))
        assertEquals("Four in a row: my move", GameText.shown(move))
        assertEquals(
            "Shall we play Four in a row?",
            GameText.shown("Shall we play Four in a row? (Needs Games in Må:rse.) [mg1:AAEBAgME]"),
        )
        for (plain in listOf("hello", "see [mg1:short]", "[mg1:AAEBAgME] is what I typed", "a (Needs Games in Må:rse.) b")) {
            assertFalse(GameText.isGame(plain))
            assertEquals(plain, GameText.shown(plain))
        }
    }

    @Test
    fun gameMessagesAreEvents() {
        assertEquals(GameEvent("play", "Tilewords"), GameText.event("Tilewords: my move [mg1:AAEBAgME]"))
        assertEquals(GameEvent("challenge", "Four in a row"), GameText.event("Shall we play Four in a row? (Needs Games in Må:rse.) [mg1:AAEBAgME]"))
        assertEquals(GameEvent("decline", "Chess"), GameText.event("Chess: no thanks [mg1:AAEBAgME]"))
        assertEquals(GameEvent("resign", "Chess"), GameText.event("Chess: I give up [mg1:AAEBAgME]"))
        assertEquals(null, GameText.event("hello"))
    }

    @Test
    fun theCarReadsTheLineOnly() {
        val m = Msg(1, "dm:aa", false, "aa", "Rock, paper, scissors: my move [mg1:AQIBAgMEAQBhYmNkZWYB]", 5, "", 0, 0)
        val lines = CarInbox.conversation("dm:aa", "Bo", listOf(m), 1) { it }!!.lines
        assertEquals("Rock, paper, scissors: my move", lines.single().text)
    }

    @Test
    fun aReplyFromTheSharedRules() {
        val reply = GameReply.parse(
            """{"ok":true,"send":[{"peer":"ab","text":"x"}],"catalog":[{"game":"rps","name":"Rock, paper, scissors","rules":"r","first_choice":true}],
            "games":[{"peer":"ab","id":"01","game":"four","name":"Four in a row","rules":"r","status":"won","your_turn":false,"finished":true,
            "gave_up":true,"send_again":false,"warning":null,"board":{"cells":"."}}]}""",
        )
        assertNull(reply.error)
        assertEquals(listOf("ab" to "x"), reply.send)
        assertTrue(reply.catalog.single().firstChoice)
        val g = reply.games!!.single()
        assertNull(g.warning)
        assertFalse(g.mine)
        assertEquals("You won: Bo gave up", g.statusWords("Bo") { text, who -> text.replace("{0}", who) })
        val failed = GameReply.parse("""{"ok":false,"error":"It is not your turn","send":[]}""")
        assertEquals("It is not your turn", failed.error)
        assertNull(failed.games)
    }

    private fun chessBoard() = org.json.JSONObject(
        """{"moves":[[12,4,"e2e4"],[12,20,"e2e3"],[8,0,"a7a8q"],[8,0,"a7a8r"],[8,0,"a7a8b"],[8,0,"a7a8n"]],"white":true}""",
    )

    @Test
    fun chessTaps() {
        val moves = GameBoards.chessMoves(chessBoard())
        assertEquals(ChessTap.Select(12), GameBoards.chessTap(moves, null, 12))
        assertEquals(ChessTap.Select(null), GameBoards.chessTap(moves, 12, 12))
        assertEquals(ChessTap.Select(33), GameBoards.chessTap(moves, 12, 33))
        assertEquals(ChessTap.Preview("e2e4"), GameBoards.chessTap(moves, 12, 4))
        assertEquals(ChessTap.Promotion(listOf("a7a8q", "a7a8r", "a7a8b", "a7a8n")), GameBoards.chessTap(moves, 8, 0))
        assertEquals("e2e4=", GameBoards.chessSend("e2e4", true))
        assertEquals("e2e4", GameBoards.chessSend("e2e4", false))
        assertEquals("a8", GameBoards.squareName(0, true))
        assertEquals("h8", GameBoards.squareName(7, true))
        assertEquals("h1", GameBoards.squareName(0, false))
        assertEquals("a8", GameBoards.squareName(63, false))
        assertEquals("Checkmate.", GameBoards.CHESS_END["mate"])
    }

    @Test
    fun backgammonSteps() {
        val board = org.json.JSONObject("""{"steps":[[6,2,4],[6,4,2],[3,3,0],[3,5,0],[25,2,23]]}""")
        val steps = GameBoards.steps(board)
        // Two dice reach the same place (taking off): the same pick as the web client, the smaller die.
        val off = GameBoards.stepTo(steps, 3, 0)!!
        assertEquals(3, off.die)
        assertNull(GameBoards.stepTo(steps, null, 0))
        assertNull(GameBoards.stepTo(steps, 6, 0))
        assertEquals("6.2", GameBoards.stepPart(GameBoards.stepTo(steps, 6, 4)!!))
        assertEquals("6.2,25.2", GameBoards.join(listOf("6.2", "25.2")))
        assertEquals("pass", GameBoards.backgammonSend(emptyList()))
        assertEquals("6.2,3.3", GameBoards.backgammonSend(listOf("6.2", "3.3")))
    }

    @Test
    fun backgammonDiceAndLastTurn() {
        assertEquals(listOf(3 to false, 5 to true), GameBoards.usedDice(listOf(3, 5), listOf(3)))
        assertEquals(listOf(2 to false, 2 to false, 2 to true, 2 to true), GameBoards.usedDice(listOf(2, 2), listOf(2, 2)))
        val tr = { t: String, a: Array<Any> -> a.foldIndexed(t) { i, s, x -> s.replace("{$i}", x.toString()) } }
        assertEquals("Bo rolled 3 and 4.", GameBoards.lastTurn(false, 2, 3, 4, "Bo", tr))
        assertEquals("Bo rolled 3 and 4 and could not move.", GameBoards.lastTurn(false, 0, 3, 4, "Bo", tr))
        assertEquals("You rolled 3 and 4 and could not move.", GameBoards.lastTurn(true, 0, 3, 4, "Bo", tr))
        assertNull(GameBoards.lastTurn(true, 2, 3, 4, "Bo", tr))
    }

    @Test
    fun aPreviewReply() {
        val reply = GameReply.parse("""{"ok":true,"send":[],"catalog":[],"preview":{"cells":"."}}""")
        assertEquals(".", reply.preview!!.getString("cells"))
        assertNull(GameReply.parse("""{"ok":false,"error":"That move is not allowed","send":[]}""").preview)
    }

    @Test
    fun wordTilesLeftInTheRack() {
        val rack = listOf("A", "B", "?", "A")
        assertEquals(listOf("A", "B", "?", "A"), GameBoards.wordsLeft(rack, emptyList()))
        assertEquals(listOf("B", "?"), GameBoards.wordsLeft(rack, listOf("6.6.A", "6.7.A")))
        assertEquals(listOf("A", "B", "A"), GameBoards.wordsLeft(rack, listOf("6.6.C*")))
    }

    @Test
    fun wordParts() {
        assertEquals("6.7.A", GameBoards.wordsPart(6 * 13 + 7, 13, "A", null))
        assertEquals("0.12.Z*", GameBoards.wordsPart(12, 13, "?", "Z"))
        assertNull(GameBoards.wordsPart(12, 13, "?", null))
        assertEquals(listOf("6.6.A"), GameBoards.wordsWithout(listOf("6.6.A", "6.7.B*"), 6 * 13 + 7, 13))
        assertEquals("swap:A?", GameBoards.wordsSwap(listOf("A", "B", "?"), listOf(0, 2)))
    }

    @Test
    fun wordBoardReading() {
        val b = org.json.JSONObject("""{"placed":[84,85]}""")
        assertEquals(setOf(84, 85), GameBoards.wordsPlaced(b, true))
        assertTrue(GameBoards.wordsPlaced(b, false).isEmpty())
        assertTrue(GameBoards.wordsIsBlank("a"))
        assertFalse(GameBoards.wordsIsBlank("A"))
        assertFalse(GameBoards.wordsIsBlank(""))
        assertEquals("3W", GameBoards.wordsPremium('T'))
        assertEquals("2L", GameBoards.wordsPremium('d'))
        assertNull(GameBoards.wordsPremium('.'))
        assertEquals("Choose the letter the blank stands for, then tap a square.", GameBoards.wordsHint(true, null, true))
        assertEquals("Now tap a square.", GameBoards.wordsHint(true, "Z", true))
        assertEquals("Drag a tile onto the board, or tap a tile and then a square.", GameBoards.wordsHint(false, null, false))
    }

    @Test
    fun wordLanguagesInTheCatalog() {
        val r = GameReply.parse("""{"ok":true,"send":[],"catalog":[{"game":"words","name":"W","rules":"r","first_choice":false,"choices":[{"key":"test","name":"Test"}]},
            {"game":"four","name":"F","rules":"r","first_choice":false}]}""")
        assertEquals(listOf("test" to "Test"), r.catalog[0].choices)
        assertNull(r.catalog[1].choices)
    }

    @Test
    fun liftIsAboutOneSquare() {
        val d = 2.75f
        // Tilewords on a 360 dp screen: a 15 x 15 board 344 dp wide, one square 22.9 dp; the lift is 32 dp (1.4 squares), not 54 dp (2.4).
        val w = 344f * d; val cell = w / 15f
        val lift = GameBoards.lift(cell, 32f * d, 56f * d)
        assertEquals(32f * d, lift, 0.01f)
        // The finger is on square row 8; the lifted tile is drawn and tested one lift higher: row 6 or 7, never 3 rows up.
        val fingerY = 100f + 8.5f * cell
        val row = GameBoards.squareAt(150f, fingerY - lift, 20f, 100f, w, w, 1f, 0f, 0f, 15)!! / 15
        assertTrue("row $row", row in 6..7)
        // Zoomed 2x: a square is twice as big on screen, the lift follows it (up to 56 dp).
        assertEquals(cell * 2f, GameBoards.lift(cell * 2f, 32f * d, 56f * d), 0.01f)
        assertEquals(56f * d, GameBoards.lift(cell * 4f, 32f * d, 56f * d), 0.01f)
        // Chess: a 44 dp square gives a 44 dp lift; the piece shown over a square is the square the drop uses.
        val c = 44f * d
        val cl = GameBoards.lift(c, 36f * d, 56f * d)
        assertEquals(44f * d, cl, 0.01f)
        val fx = c * 3.5f; val fy = c * 5.5f + cl
        assertEquals(5 * 8 + 3, GameBoards.squareAt(fx, fy - cl, 0f, 0f, c * 8, c * 8, 1f, 0f, 0f, 8))
    }

    @Test
    fun fingerOnAZoomedSquare() {
        // A square whose centre is at x = 500 on screen, 40 px wide unzoomed; the finger touches 10 px right of its centre.
        assertEquals(510f, GameBoards.fingerAxis(500f, 30f, 40f, 1f), 0.01f)
        // Zoomed 2x the same touch is 20 px right of the centre on screen.
        assertEquals(520f, GameBoards.fingerAxis(500f, 30f, 40f, 2f), 0.01f)
        // And the tile that is lifted above that finger lands in the square under the lifted tile, not three rows up.
        val cell = 40f * 2f
        val lift = GameBoards.lift(cell, 30f, 56f)
        val finger = GameBoards.fingerAxis(300f, 25f, 40f, 2f)
        assertEquals(2, ((finger - 100f) / cell).toInt())
        assertEquals(1, ((finger - lift - 100f) / cell).toInt())
    }

    @Test
    fun dragAndDropHelpers() {
        // A 300 x 300 board at (10, 20), 13 squares: each is 23.07 px.
        assertEquals(0, GameBoards.squareAt(11f, 21f, 10f, 20f, 300f, 300f, 1f, 0f, 0f, 13))
        assertEquals(12 * 13 + 12, GameBoards.squareAt(309f, 319f, 10f, 20f, 300f, 300f, 1f, 0f, 0f, 13))
        assertNull(GameBoards.squareAt(9f, 100f, 10f, 20f, 300f, 300f, 1f, 0f, 0f, 13))
        assertNull(GameBoards.squareAt(100f, 320f, 10f, 20f, 300f, 300f, 1f, 0f, 0f, 13))
        // Zoomed 2x and moved left and up by 150: the point (160, 170) lies at content (0 + (160-10+150)/2, (170-20+150)/2) = (150, 150): the middle square.
        assertEquals(6 * 13 + 6, GameBoards.squareAt(160f, 170f, 10f, 20f, 300f, 300f, 2f, -150f, -150f, 13))
        assertEquals(listOf("A", "B", "C"), GameBoards.rackArrange(emptyList(), listOf("A", "B", "C")))
        assertEquals(listOf("C", "A", "B"), GameBoards.rackArrange(listOf("C", "A"), listOf("A", "B", "C")))
        assertEquals(listOf("C", "B", "D"), GameBoards.rackArrange(listOf("C", "A", "B"), listOf("B", "C", "D")))
        assertEquals(listOf("A", "B", "A"), GameBoards.rackArrange(listOf("A"), listOf("B", "A", "A")))
        assertEquals(listOf("B", "C", "A"), GameBoards.rackReorder(listOf("A", "B", "C"), 0, 2))
        assertEquals(listOf("C", "A", "B"), GameBoards.rackReorder(listOf("A", "B", "C"), 2, 0))
        assertEquals(listOf("B", "C", "A"), GameBoards.rackReorder(listOf("A", "B", "C"), 0, 9))
        assertEquals(1, GameBoards.slotAt(listOf(10f, 50f, 90f), 40f))
        assertEquals(listOf("6.7.A", "6.8.B*"), GameBoards.wordsMovePart(listOf("6.6.A", "6.8.B*"), 6 * 13 + 6, 6 * 13 + 7, 13))
        assertEquals(listOf("6.6.A", "7.0.B*"), GameBoards.wordsMovePart(listOf("6.6.A", "6.8.B*"), 6 * 13 + 8, 7 * 13, 13))
        assertNull(GameBoards.wordsMovePart(listOf("6.6.A"), 5, 6, 13))
        assertNull(GameBoards.wordsMovePart(listOf("6.6.A"), 84, 84, 13))
    }

    @Test
    fun backgammonPointsAndPlurals() {
        // A 128 x 200 board at (10, 20): one point is 10 wide, the bar 8.
        fun at(x: Float, y: Float) = GameBoards.pointAt(x, y, 10f, 20f, 128f, 200f)
        assertEquals(13, at(15f, 30f))
        assertEquals(18, at(65f, 30f))
        assertEquals(0, at(72f, 30f))
        assertEquals(19, at(79f, 30f))
        assertEquals(24, at(130f, 30f))
        assertEquals(12, at(15f, 200f))
        assertEquals(7, at(65f, 200f))
        assertEquals(25, at(72f, 200f))
        assertEquals(6, at(79f, 200f))
        assertEquals(1, at(130f, 200f))
        assertNull(at(9f, 100f))
        assertNull(at(50f, 221f))
        assertEquals("1 tile", GameBoards.plural(1, "1 tile", "{0} tiles"))
        assertEquals("{0} tiles", GameBoards.plural(2, "1 tile", "{0} tiles"))
        assertEquals("{0} tiles", GameBoards.plural(0, "1 tile", "{0} tiles"))
    }
}
