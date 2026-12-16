package dk.maarse.app

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import java.io.File

/**
 * Puts page files into this phone's `pages/` folder, with the same rules as the host's file manager
 * (maarse-host `pagefiles.rs`): names of letters, digits, `-`, `_` and `.` (never starting with `.`), only page files and
 * pictures, at most 2 MB. Works in both modes (phone node and server) because it only copies files.
 *
 * Three ways in: files chosen from the phone, a whole folder chosen from the phone, and the **inbox**: a folder that a
 * computer can reach over a USB cable (`Android/data/com.nullkit.dk.maarse/files/pages`). Whatever is put there is copied into
 * the live folder when the app starts and when the pages screen opens.
 */
object PagesImport {
    private val EXT = setOf("mu", "png", "jpg", "jpeg", "webp", "gif", "txt")
    const val MAX_BYTES = 2 * 1024 * 1024
    private val SEGMENT = Regex("[A-Za-z0-9_-][A-Za-z0-9._-]*")

    data class Result(val copied: Int = 0, val skipped: List<String> = emptyList()) {
        operator fun plus(o: Result) = Result(copied + o.copied, skipped + o.skipped)
    }

    /** Is [rel] (a path under `pages/`, with `/`) a name the host accepts? */
    fun valid(rel: String): Boolean {
        val parts = rel.split('/')
        if (parts.isEmpty() || parts.any { !SEGMENT.matches(it) || it == ".." }) return false
        return parts.last().substringAfterLast('.', "").lowercase() in EXT
    }

    fun pagesDir(ctx: Context) = File(HostFiles.dataDir(ctx, Node.prefs.mode == Mode.SERVER), "pages")

    /** The folder a computer can fill over USB. Null if the phone has no such storage. */
    fun inbox(ctx: Context): File? = ctx.getExternalFilesDir("pages")?.also { it.mkdirs() }

    private fun put(ctx: Context, rel: String, bytes: ByteArray): String? {
        if (!valid(rel)) return "$rel: name or type not allowed"
        if (bytes.size > MAX_BYTES) return "$rel: larger than 2 MB"
        val target = File(pagesDir(ctx), rel)
        return runCatching { target.parentFile?.mkdirs(); target.writeBytes(bytes); null }.getOrElse { "$rel: ${it.message}" }
    }

    /** Copies new and changed files from the inbox into the live folder. */
    fun syncInbox(ctx: Context): Result {
        val root = inbox(ctx) ?: return Result()
        var result = Result()
        root.walkTopDown().filter { it.isFile }.forEach { f ->
            val rel = f.relativeTo(root).invariantSeparatorsPath
            val live = File(pagesDir(ctx), rel)
            if (live.isFile && live.length() == f.length() && live.lastModified() >= f.lastModified()) return@forEach
            val why = put(ctx, rel, f.readBytes())
            result += if (why == null) Result(1) else Result(0, listOf(why))
        }
        return result
    }

    /** Files chosen from the phone: each lands in the top of the pages folder under its own name. */
    fun importFiles(ctx: Context, uris: List<Uri>): Result {
        var result = Result()
        for (u in uris) {
            val name = displayName(ctx.contentResolver, u) ?: continue
            val bytes = runCatching { ctx.contentResolver.openInputStream(u)?.use { it.readBytes() } }.getOrNull()
            result += if (bytes == null) Result(0, listOf("$name: could not be read")) else put(ctx, name, bytes)?.let { Result(0, listOf(it)) } ?: Result(1)
        }
        return result
    }

    /** A folder chosen from the phone: its files and subfolders (for pictures) are copied in. */
    fun importTree(ctx: Context, tree: Uri): Result {
        val cr = ctx.contentResolver
        var result = Result()
        fun walk(docId: String, prefix: String, depth: Int) {
            if (depth > 4) return
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, docId)
            cr.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE), null, null, null)?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getString(0)
                    val name = c.getString(1) ?: continue
                    val rel = if (prefix.isEmpty()) name else "$prefix/$name"
                    if (c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) walk(id, rel, depth + 1)
                    else {
                        val bytes = runCatching { cr.openInputStream(DocumentsContract.buildDocumentUriUsingTree(tree, id))?.use { it.readBytes() } }.getOrNull()
                        result += if (bytes == null) Result(0, listOf("$rel: could not be read")) else put(ctx, rel, bytes)?.let { Result(0, listOf(it)) } ?: Result(1)
                    }
                }
            }
        }
        walk(DocumentsContract.getTreeDocumentId(tree), "", 0)
        return result
    }

    private fun displayName(cr: ContentResolver, u: Uri): String? =
        cr.query(u, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }

    /** What is in the live folder: path and size, for the screen when the host cannot be asked (server mode). */
    fun listFiles(ctx: Context): List<Pair<String, Long>> {
        val root = pagesDir(ctx)
        return root.walkTopDown().filter { it.isFile }.map { it.relativeTo(root).invariantSeparatorsPath to it.length() }.sortedBy { it.first }.toList()
    }
}
