package dk.maarse.app

import org.json.JSONObject
import java.io.File

/** The saved war driving points, one line of JSON each. They stay until they are deleted. */
class TripStore(private val file: File) {
    private val points: MutableList<WarDrive.Point> =
        if (!file.exists()) mutableListOf()
        else file.readLines().mapNotNull { line -> runCatching { WarDrive.parse(JSONObject(line)) }.getOrNull() }.toMutableList()

    init {
        // A line cut short by a crash would swallow the next one: write the file clean.
        if (file.length() > 0) rewrite()
    }

    @Synchronized fun add(p: WarDrive.Point) {
        points += p
        runCatching { file.appendText(line(p)) }
    }

    @Synchronized fun all(): List<WarDrive.Point> = points.toList()

    @Synchronized fun trip(id: String): List<WarDrive.Point> = points.filter { it.trip == id }

    @Synchronized fun remove(ids: Set<String>) {
        if (points.removeAll { it.id in ids }) rewrite()
    }

    @Synchronized fun deleteTrip(id: String) {
        if (points.removeAll { it.trip == id }) rewrite()
    }

    private fun line(p: WarDrive.Point) = WarDrive.json(p).toString() + "\n"

    /** Written beside the file and moved over it, so a crash leaves either the old or the new points. */
    private fun rewrite() {
        runCatching {
            val next = File(file.path + ".new")
            next.writeText(points.joinToString("", transform = ::line))
            if (!next.renameTo(file)) {
                file.delete()
                next.renameTo(file)
            }
        }
    }
}
