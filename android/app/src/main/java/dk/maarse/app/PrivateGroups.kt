package dk.maarse.app

import java.security.MessageDigest

/**
 * Private groups. A simple one is a channel with a random key, shared by invitation. One with members has an owner:
 * its invitation holds no key, only who to ask (see maarse-host/src/group.rs). Links and addresses are the ones the
 * web client makes (maarse-client inviteLink, groupLink, channelAddrOf).
 */
object PrivateGroups {
    class Invite(val name: String, val key: ByteArray)

    /** An invitation to a group with members: ask `by` to be let into the group `id`. */
    class Ask(val id: String, val by: String, val name: String)

    private const val B32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
    private const val NAME_MAX = 24
    private val LINK = Regex("maarse:channel\\?\\S+", RegexOption.IGNORE_CASE)
    private val ASK_LINK = Regex("maarse:group\\?\\S+", RegexOption.IGNORE_CASE)
    private val HEX32 = Regex("[0-9a-f]{32}")

    fun address(key: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(key).take(16).joinToString("") { "%02x".format(it) }

    fun link(name: String, key: ByteArray): String = "maarse:channel?name=${encode(name)}&key=${base32(key)}"

    /** The first invitation in [text], or null. */
    fun parse(text: String): Invite? {
        val values = query(LINK, text) ?: return null
        val key = unbase32(values["key"] ?: return null)?.takeIf { it.size == 32 } ?: return null
        return Invite(name(values, "private") ?: return null, key)
    }

    /** The first invitation to a group with members in [text], or null. */
    fun parseAsk(text: String): Ask? {
        val values = query(ASK_LINK, text) ?: return null
        val id = values["id"]?.lowercase()?.takeIf { HEX32.matches(it) } ?: return null
        val by = values["by"]?.lowercase()?.takeIf { HEX32.matches(it) } ?: return null
        return Ask(id, by, name(values, "group") ?: return null)
    }

    fun askLink(id: String, by: String, name: String): String = "maarse:group?id=$id&by=$by&name=${encode(name)}"

    private fun query(link: Regex, text: String): Map<String, String>? =
        link.find(text)?.value?.substringAfter('?')?.split('&')?.mapNotNull { part ->
            val i = part.indexOf('=')
            if (i < 0) null else part.substring(0, i).lowercase() to part.substring(i + 1)
        }?.toMap()

    private fun name(values: Map<String, String>, otherwise: String): String? {
        val name = runCatching { java.net.URLDecoder.decode((values["name"] ?: "").replace("+", "%2B"), "UTF-8") }.getOrNull() ?: return null
        return name.filter { !it.isISOControl() }.trim().take(NAME_MAX).ifEmpty { otherwise }
    }

    /** A message as shown in lists, notifications and the car: an invitation without its link and key. */
    fun display(text: String): String {
        val name = parse(text)?.name ?: parseAsk(text)?.name ?: return text
        return tr("Private group invitation") + ": " + name
    }

    // As encodeURIComponent: a space is %20, not +.
    private fun encode(s: String): String = java.net.URLEncoder.encode(s, "UTF-8").replace("+", "%20")

    private fun base32(bytes: ByteArray): String {
        val s = StringBuilder()
        var acc = 0
        var n = 0
        for (b in bytes) {
            acc = (acc shl 8) or (b.toInt() and 0xff)
            n += 8
            while (n >= 5) { s.append(B32[(acc ushr (n - 5)) and 31]); n -= 5 }
            acc = acc and 0xff
        }
        if (n > 0) s.append(B32[(acc shl (5 - n)) and 31])
        return s.toString()
    }

    private fun unbase32(s: String): ByteArray? {
        val out = java.io.ByteArrayOutputStream()
        var acc = 0
        var n = 0
        for (c in s.uppercase()) {
            if (c == '=') continue
            val v = B32.indexOf(c)
            if (v < 0) return null
            acc = ((acc shl 5) or v) and 0xffff
            n += 5
            if (n >= 8) { out.write((acc ushr (n - 8)) and 0xff); n -= 8 }
        }
        return out.toByteArray()
    }
}
