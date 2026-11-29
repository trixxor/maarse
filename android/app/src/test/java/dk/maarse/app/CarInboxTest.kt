package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What Android Auto is given to show and read aloud, and how a spoken reply is sent. */
class CarInboxTest {
    private val anna = "a".repeat(32)
    private val me = "f".repeat(32)

    private fun msg(id: Long, conv: String, text: String, mine: Boolean = false, from: String = anna, ts: Long = id * 1000) =
        Msg(id, conv, mine, if (mine) me else from, text, ts, "", 0, 1)

    private val names: (String) -> String = { if (it == anna) "~Anna" else "?" }

    @Test fun theNewestUnreadIncomingMessagesAreMarkedUnread() {
        val c = CarInbox.conversation(
            "dm:$anna", "~Anna",
            listOf(msg(1, "dm:$anna", "old"), msg(2, "dm:$anna", "mine", mine = true), msg(3, "dm:$anna", "new")),
            unread = 1, name = names,
        )!!
        assertEquals(listOf(true, true, false), c.lines.map { it.read })
        assertEquals(1, c.unread)
    }

    @Test fun namesAreReadWithoutTheTilde() {
        val c = CarInbox.conversation("dm:$anna", "~Anna", listOf(msg(1, "dm:$anna", "hi")), 0, names)!!
        assertEquals("Anna", c.title)
        assertEquals("Anna", c.lines.single().senderName)
        assertFalse(c.group)
    }

    @Test fun anUnnamedNodeIsNotReadAsItsAddress() {
        val c = CarInbox.conversation("dm:$anna", "42629ea0", listOf(msg(1, "dm:$anna", "hi")), 0) { "42629ea0" }!!
        assertEquals("Unnamed · 4262", c.title)
        assertEquals("Unnamed · 4262", c.lines.single().senderName)
    }

    @Test fun onlyTheFiveNewestMessagesAreGiven() {
        val c = CarInbox.conversation("ch:x", "#local", (1L..8L).map { msg(it, "ch:x", "m$it") }, 0, names)!!
        assertEquals(listOf("m4", "m5", "m6", "m7", "m8"), c.lines.map { it.text })
        assertTrue(c.group)
    }

    @Test fun aConversationWithoutMessagesIsLeftOut() {
        assertNull(CarInbox.conversation("dm:$anna", "~Anna", emptyList(), 0, names))
    }

    @Test fun unreadConversationsComeFirstThenTheNewest() {
        val last = listOf(msg(1, "dm:a", "a", ts = 100), msg(2, "dm:b", "b", ts = 300), msg(3, "ch:c", "c", ts = 200))
        assertEquals(listOf("dm:a", "dm:b"), CarInbox.order(last, mapOf("dm:a" to 2), limit = 2))
        assertEquals(listOf("dm:b", "ch:c", "dm:a"), CarInbox.order(last, emptyMap(), limit = 6))
    }

    @Test fun aShortReplyIsOneMessage() {
        assertEquals(listOf("On my way"), CarInbox.splitReply("  On my way ", 148))
        assertEquals(emptyList<String>(), CarInbox.splitReply("   ", 148))
    }

    @Test fun aLongReplyIsSplitBetweenWords() {
        assertEquals(listOf("one two", "three", "four"), CarInbox.splitReply("one two three four", 8))
    }

    @Test fun theLimitCountsBytesNotLetters() {
        // "rødgrød" is 7 letters but 9 bytes.
        assertEquals(listOf("rødgrød", "med"), CarInbox.splitReply("rødgrød med", 9))
    }

    @Test fun aWordLongerThanOneMessageIsCutWithoutBreakingACharacter() {
        val parts = CarInbox.splitReply("ab😀cd", 4)
        assertEquals(listOf("ab", "😀", "cd"), parts)
    }

    @Test fun theOpenChatOnlySilencesNotificationsWhileTheAppIsOnScreen() {
        assertTrue(CarInbox.inView("dm:a", "dm:a", appVisible = true))
        // The phone was put away with the chat open: the car must still be told.
        assertFalse(CarInbox.inView("dm:a", "dm:a", appVisible = false))
        assertFalse(CarInbox.inView("dm:a", "dm:b", appVisible = true))
        assertFalse(CarInbox.inView(null, "dm:a", appVisible = true))
    }
}
