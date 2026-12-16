package dk.maarse.app

/**
 * Channel areas (called regions on the air). One set of names for Må:rse and MeshCore; the IDs differ per system.
 * A "scope string" is used everywhere in the UI: "" = no area, "?" = an area we do not know, else the area name.
 */
object Areas {
    /** The six built-in Danish areas, in the order the sheet shows them (names as in regions-dk.json). */
    val DANISH = listOf("dk", "nordjylland", "midtjylland", "syddanmark", "sjaelland", "hovedstaden")

    /** English display names; any other name is shown as typed. */
    private val TITLES = mapOf(
        "dk" to "Denmark", "nordjylland" to "North Jutland", "midtjylland" to "Central Jutland",
        "syddanmark" to "Southern Denmark", "sjaelland" to "Zealand", "hovedstaden" to "Capital Region",
    )

    /** English key of an area name for translation; a name without a translation is returned unchanged. */
    fun titleKey(name: String): String = TITLES[name.trim().lowercase()] ?: name

    private val VALID = Regex("[a-z0-9-]{1,24}")
    fun valid(name: String) = VALID.matches(name)

    /**
     * 16-bit area ID of the Må:rse protocol: FNV-1a 32 over "maarse-region:" + lowercase trimmed name, high 16 bits
     * XOR low 16 bits (0 becomes 1). Empty name = 0. Same as `region_id` in maarse-core/src/region.rs.
     */
    fun regionId(name: String): Int {
        val n = name.trim()
        if (n.isEmpty()) return 0
        var h = 0x811c9dc5L
        for (b in ("maarse-region:" + n.lowercase()).toByteArray(Charsets.UTF_8)) {
            h = ((h xor (b.toLong() and 0xff)) * 0x01000193L) and 0xffffffffL
        }
        val x = (((h shr 16) xor h) and 0xffffL).toInt()
        return if (x == 0) 1 else x
    }

    /** The scope string of a received Må:rse message: "" for no area, the known name, or "?" when no known name matches. */
    fun scopeOf(id: Int, known: Collection<String>): String {
        if (id == 0) return ""
        return (DANISH + known).firstOrNull { regionId(it) == id }?.trim()?.lowercase() ?: "?"
    }

    /** The area part of a joined channel name ("hike@nordjylland" gives "nordjylland"), "" when none. */
    fun ofChannel(joinedName: String) = joinedName.substringAfter('@', "").trim().lowercase()

    /** The channel name without its area. */
    fun baseName(joinedName: String) = joinedName.substringBefore('@')

    /** Filter chip values for the open chat: the distinct scope strings of the loaded messages, only when there are at least two. */
    fun filterOptions(scopes: Collection<String>): List<String> {
        val distinct = scopes.toSet()
        if (distinct.size < 2) return emptyList()
        // Areas by name, then "No area" (""), then "Other area" ("?").
        return distinct.filter { it.isNotEmpty() && it != "?" }.sorted() + listOfNotNull("".takeIf { it in distinct }, "?".takeIf { it in distinct })
    }
}
