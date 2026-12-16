package dk.maarse.app

/**
 * The translation engine of [I18n], without anything from Android so it can be tested.
 * [texts] maps English text to its translation. An entry may hold `{0}`, `{1}` … or Java
 * format codes (`%d`, `%.1f`, `%s`) for the variable parts; those parts are translated too.
 */
class Translator(texts: Map<String, String>) {
    private class Pat(val re: Regex, val pre: String, val suf: String, val min: Int, val out: String, val generic: Boolean)

    private val lock = Any()
    private val dict = HashMap<String, String>()
    private val pats: List<Pat>
    private val cache = HashMap<String, String>()

    init {
        val p = ArrayList<Pat>()
        for ((key, value) in texts) {
            if (value.isEmpty()) continue
            val k = norm(key)
            if (WILD.containsMatchIn(k)) p += compile(k, value) else dict[k] = value
        }
        p.sortByDescending { it.min }
        pats = p
    }

    /** Translates [text], keeping the white space around it. */
    fun translate(text: String): String {
        if (text.none { it in 'A'..'Z' || it in 'a'..'z' }) return text
        val lead = text.takeWhile { it.isWhitespace() }
        val tail = text.takeLastWhile { it.isWhitespace() }
        val body = text.trim()
        if (body.isEmpty()) return text
        val n = norm(body)
        val r = core(n)
        return if (r != n) lead + r + tail else text
    }

    private fun core(c: String): String {
        synchronized(lock) { cache[c]?.let { return it } }
        var r: String? = dict[c]
        if (r == null) {
            for (p in pats) {
                if (c.length < p.min || (p.pre.isNotEmpty() && !c.startsWith(p.pre)) || (p.suf.isNotEmpty() && !c.endsWith(p.suf))) continue
                val m = p.re.matchEntire(c) ?: continue
                if (p.generic && !m.groupValues.drop(1).all { isValue(it) }) continue
                r = INDEX.replace(p.out) { mm ->
                    val i = mm.groupValues[1].toInt()
                    if (i + 1 < m.groupValues.size) core(m.groupValues[i + 1]) else ""
                }
                break
            }
        }
        if (r == null && SENTENCE.containsMatchIn(c)) {
            // A paragraph made of several known sentences: translate each one.
            val parts = c.split(SENTENCE_SPLIT)
            if (parts.size > 1) {
                var any = false
                val out = parts.map { val y = core(it); if (y != it) any = true; y }
                if (any) r = out.joinToString(" ")
            }
        }
        val result = r ?: c
        synchronized(lock) {
            if (cache.size > 6000) cache.clear()
            cache[c] = result
        }
        return result
    }

    /**
     * Whether [part] can be the variable part of a generic pattern such as "{0} of {1}": a known
     * text, or a short value (number, name), never a piece of an English sentence.
     */
    private fun isValue(part: String): Boolean {
        if (core(part) != part) return true
        if (SENTENCE.containsMatchIn(part)) return false
        val words = part.split(' ')
        return words.size <= 4 && words.none { w -> w.trim { !it.isLetter() }.lowercase() in ENGLISH_WORDS }
    }

    /** Turns "Sent {0} messages" or "%d KB" into a pattern that finds the variable parts. */
    private fun compile(key: String, value: String): Pat {
        val sb = StringBuilder("^")
        var last = 0
        var fixed = 0
        var pre = ""
        var first = true
        var positional = false
        for (m in WILD.findAll(key)) {
            val lit = key.substring(last, m.range.first).replace("%%", "%")
            if (first) { pre = lit; first = false }
            sb.append(Regex.escape(lit)).append("(.+?)")
            fixed += lit.length
            last = m.range.last + 1
            if (m.value.startsWith("{")) positional = true
        }
        val suf = key.substring(last).replace("%%", "%")
        sb.append(Regex.escape(suf)).append("$")
        fixed += suf.length
        // The translation refers to the variable parts by {n}, or by format codes in order.
        var out = value
        if (!positional) {
            var n = 0
            out = FORMAT.replace(value) { "{" + (n++) + "}" }.replace("%%", "%")
        }
        // One fixed word or hardly any, and no punctuation to hold on to: such a pattern fits any sentence.
        val literal = WILD.replace(key, " ")
        val words = literal.split(' ').count { w -> w.any { it.isLetter() } }
        val generic = (words <= 1 || literal.count { it.isLetter() } <= 6) && literal.none { it in LABEL_MARKS }
        return Pat(Regex(sb.toString()), pre, suf, fixed, out, generic)
    }

    companion object {
        private val WILD = Regex("""\{\d+\}|%(?:\.\d+)?[dsf]|%\d*d""")
        private val FORMAT = Regex("""%(?:\.\d+)?[dsf]|%\d*d""")
        private val INDEX = Regex("""\{(\d+)\}""")
        private val SPACES = Regex("\\s+")
        private val SENTENCE = Regex("""[.!?] \S""")
        private val SENTENCE_SPLIT = Regex("""(?<=[.!?]) (?=\S)""")

        private const val LABEL_MARKS = ":(#=·“”\""
        private val ENGLISH_WORDS = (
            "a an the of to is are was were be been it its this that these those you your we our they " +
                "their them he she his her every each any some all no not or and but if for with about " +
                "from into out up down by at in on as than then so can could would must should does did " +
                "have has had when which who what how why there here"
            ).split(' ').toSet()

        private fun norm(s: String) = s.replace(SPACES, " ").trim()

        /** Replaces `{0}`, `{1}` … in [text] by [args]. */
        fun fill(text: String, args: Array<out Any?>): String =
            INDEX.replace(text) { m -> args.getOrNull(m.groupValues[1].toInt())?.toString() ?: "" }
    }
}
