package dk.maarse.app

import dk.maarse.app.ui.friendlyName

/** What Android Auto is given to show and read aloud: plain data, so it can be tested without a car. */
object CarInbox {
    /** Google recommends at most this many messages per conversation. */
    const val MESSAGES = 5

    /** The key of the person using the app, as Android Auto knows them. */
    const val SELF = "self"

    data class Line(val senderKey: String, val senderName: String, val mine: Boolean, val text: String, val ts: Long, val read: Boolean)

    data class Conversation(val id: String, val title: String, val group: Boolean, val unread: Int, val lines: List<Line>)

    /** A name to read aloud: no bare address, and no "~" (it marks a name taken from an announce). */
    fun spokenName(label: String): String = friendlyName(label).replace("~", "")

    /**
     * One conversation for the car: the newest messages of [messages] (oldest first), where the newest [unread]
     * incoming ones are unread. Null when there is nothing to show. [name] gives the name of a sender's address.
     */
    fun conversation(conv: String, title: String, messages: List<Msg>, unread: Int, name: (String) -> String): Conversation? {
        if (messages.isEmpty()) return null
        var left = unread
        val lines = messages.takeLast(MESSAGES).asReversed().map { m ->
            val read = m.mine || left <= 0
            if (!read) left--
            Line(if (m.mine) SELF else m.from, if (m.mine) "" else spokenName(name(m.from)), m.mine, PrivateGroups.display(GameText.display(m.text)), m.ts, read)
        }.asReversed()
        return Conversation(conv, spokenName(title), conv.startsWith("ch:"), unread, lines)
    }

    /** The conversations to list, from the newest message of each: unread ones first, then the newest. */
    fun order(last: List<Msg>, unread: Map<String, Int>, limit: Int): List<String> =
        last.sortedWith(compareByDescending<Msg> { (unread[it.conv] ?: 0) > 0 }.thenByDescending { it.ts })
            .take(limit).map { it.conv }

    /**
     * A dictated reply can be longer than one message may be: it is cut between words into parts of at most
     * [maxBytes] bytes (UTF-8). A single word that is too long is cut between characters.
     */
    fun splitReply(text: String, maxBytes: Int): List<String> {
        val parts = mutableListOf<String>()
        var part = ""
        for (word in text.split(Regex("\\s+")).filter { it.isNotEmpty() }) {
            val joined = if (part.isEmpty()) word else "$part $word"
            if (bytes(joined) <= maxBytes) { part = joined; continue }
            if (part.isNotEmpty()) parts += part
            var rest = word
            while (bytes(rest) > maxBytes) {
                var end = 0
                while (end < rest.length) {
                    val next = end + Character.charCount(rest.codePointAt(end))
                    if (bytes(rest.substring(0, next)) > maxBytes) break
                    end = next
                }
                if (end == 0) break // not even one character fits
                parts += rest.substring(0, end)
                rest = rest.substring(end)
            }
            part = rest
        }
        if (part.isNotEmpty()) parts += part
        return parts
    }

    /** Is the person looking at this conversation? Only then does a new message need no notification. */
    fun inView(openConv: String?, conv: String, appVisible: Boolean): Boolean = appVisible && openConv == conv

    private fun bytes(s: String) = s.toByteArray(Charsets.UTF_8).size
}
