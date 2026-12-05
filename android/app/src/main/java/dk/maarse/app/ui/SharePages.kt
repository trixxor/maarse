package dk.maarse.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dk.maarse.app.Node
import dk.maarse.app.tr
import org.json.JSONObject
import java.net.URLEncoder

/**
 * Your pages: the page files of this phone's own host. Only a node that passes traffic on for others
 * (repeater, relay or anchor) shares them; a client does not. Same page as Settings > Your pages on the PC client.
 */
@Composable
fun SharePagesPage() {
    var status by remember { mutableStateOf<String?>(null) }
    var index by remember { mutableStateOf(false) }
    var files by remember { mutableStateOf<List<Pair<String, Long>>>(emptyList()) }
    var err by remember { mutableStateOf("") }
    var reload by remember { mutableIntStateOf(0) }
    var editing by remember { mutableStateOf<String?>(null) }
    var newName by remember { mutableStateOf("") }
    val ctx = androidx.compose.ui.platform.LocalContext.current
    var note by remember { mutableStateOf("") }
    fun report(r: dk.maarse.app.PagesImport.Result) {
        note = (if (r.copied > 0) tr("{0} files added.", r.copied) + " " else "") + r.skipped.take(3).joinToString("; ") { tr(it) }
        reload++
    }
    val pickFiles = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) Thread { val r = dk.maarse.app.PagesImport.importFiles(ctx, uris); Node.post { report(r) } }.start()
    }
    val pickFolder = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree()) { tree ->
        if (tree != null) Thread { val r = dk.maarse.app.PagesImport.importTree(ctx, tree); Node.post { report(r) } }.start()
    }
    LaunchedEffect(reload) {
        // Files a computer put in the USB folder come in first.
        Thread { val r = dk.maarse.app.PagesImport.syncInbox(ctx); if (r.copied > 0) Node.post { note = tr("{0} files added.", r.copied) } }.start()
        Node.hostCall("GET", "/api/pages/status") { code, body ->
            if (code == 200) runCatching { JSONObject(body).let { status = it.optString("state"); index = it.optBoolean("index") } }
            else { err = ""; files = dk.maarse.app.PagesImport.listFiles(ctx) }
        }
        Node.hostCall("GET", "/api/pages/files") { code, body ->
            if (code == 200) runCatching {
                val a = JSONObject(body).getJSONArray("files")
                files = (0 until a.length()).map { a.getJSONObject(it) }.filter { !it.optBoolean("dir") }.map { it.getString("path") to it.optLong("size") }
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Hint("Pages are Må:rse markup files (.mu) that others can open as maarse:// pages. Only a node that passes traffic on for others shares them: a repeater, relay or anchor. A client, such as a phone that comes and goes, does not.")
        if (err.isNotEmpty()) Hint(err)
        status?.let { s ->
            Card2 {
                Text(when (s) {
                    "sharing" -> if (index) "Sharing pages. The front page is index.mu." else "Ready to share, but there is no front page yet: create index.mu."
                    "needs_role" -> "Not sharing: this node is a client. Give it the role Repeater or Anchor (Role, frequency and regions) and pages are shared."
                    "off" -> "Switched off with --no-pages."
                    else -> "Not known yet."
                }, fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold)
            }
        }
        GroupTitle("Add files")
        Group {
            GroupRow("Import files", "Pages (.mu) and pictures from this phone") { pickFiles.launch(arrayOf("*/*")) }
            GroupRow("Import a folder", "A whole folder, with its picture folders", last = true) { pickFolder.launch(null) }
        }
        dk.maarse.app.PagesImport.inbox(ctx)?.let { Hint(tr("From a computer: connect the phone with a USB cable and put files in the folder {0}. They are added when you open this page and when the app starts.", "Android/data/dk.maarse.app/files/pages")) }
        if (note.isNotEmpty()) Hint(note)
        GroupTitle("New page")
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(newName, { newName = it }, Modifier.weight(1f), singleLine = true, label = { Text("e.g. index.mu") })
            Button(onClick = { val n = newName.trim().trimStart('/'); if (n.isNotEmpty()) { editing = if (Regex(".*\\.[A-Za-z0-9]+$").matches(n)) n else "$n.mu"; newName = "" } },
                Modifier.heightIn(min = 56.dp)) { Text("New page") }
        }
        GroupTitle("Files")
        if (files.isEmpty()) Hint("No page files yet.")
        Group {
            files.forEachIndexed { i, (path, size) ->
                GroupRow(path, "%.1f KB".format(size / 1024.0), last = i == files.lastIndex) { if (path.endsWith(".mu", true)) editing = path }
            }
        }
    }
    editing?.let { path ->
        var text by remember(path) { mutableStateOf("") }
        var msg by remember(path) { mutableStateOf("") }
        val q = URLEncoder.encode(path, "UTF-8")
        LaunchedEffect(path) { Node.hostCall("GET", "/api/pages/file?path=$q") { code, body -> if (code == 200) text = body } }
        EditSheet(path, { editing = null }) {
            OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().heightIn(min = 240.dp), label = { Text("Page (.mu)") })
            if (msg.isNotEmpty()) Hint(msg)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = {
                    Node.hostCall("PUT", "/api/pages/file?path=$q", text) { code, body -> if (code == 200) { editing = null; reload++ } else msg = "Not saved: $body" }
                }, Modifier.heightIn(min = 48.dp)) { Text("Save") }
                TextButton(onClick = {
                    Node.hostCall("DELETE", "/api/pages/file?path=$q") { code, body -> if (code == 200) { editing = null; reload++ } else msg = "Not deleted: $body" }
                }, Modifier.heightIn(min = 48.dp)) { Text("Delete") }
            }
        }
    }
}
