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
}
