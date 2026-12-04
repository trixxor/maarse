package dk.maarse.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.clickable
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dk.maarse.app.Node
import dk.maarse.app.RemoteBatch

/**
 * Change the regions on up to ten repeaters, one at a time. Each repeater shows its own status;
 * one that does not answer is marked, not queued.
 */
@Composable
fun RepeaterBatchPage() {
    val nodes by Node.nodes.collectAsState()
    val rows by RemoteBatch.rows.collectAsState()
    val running by RemoteBatch.running.collectAsState()
    var query by remember { mutableStateOf("") }
    var strict by remember { mutableStateOf(false) }
    var names by remember { mutableStateOf("") }
    val picked = remember { mutableStateListOf<String>() }
    val repeaters = nodes.values.filter { kindOf(it) == NodeKind.REPEATER }
        .filter { query.isBlank() || (it.name ?: it.addr).contains(query, ignoreCase = true) }
        .sortedBy { (it.name ?: it.addr).lowercase() }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Hint("Change the regions on several repeaters. Up to ${RemoteBatch.MAX}, one at a time. You must be an administrator of each one. A repeater that does not answer is marked and nothing is queued for it.")
        OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Search repeaters") })
        GroupTitle("Repeaters (${picked.size} of ${RemoteBatch.MAX} chosen)")
        if (repeaters.isEmpty()) Hint("No repeater has been heard yet.")
        Group {
            for (n in repeaters) {
                val on = n.addr in picked
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(enabled = !running) {
                    if (on) picked.remove(n.addr) else if (picked.size < RemoteBatch.MAX) picked.add(n.addr)
                }.padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(on, null)
                    Text(n.name ?: n.addr, Modifier.padding(start = 8.dp))
                }
            }
        }
        GroupTitle("New regions")
        Card2 {
            OutlinedTextField(names, { names = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Regions, e.g. dk, nordjylland") })
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { strict = !strict }, verticalAlignment = Alignment.CenterVertically) {
                Checkbox(strict, null); Text("Only carry traffic for these regions", Modifier.padding(start = 8.dp))
            }
        }
        Button(
            onClick = { RemoteBatch.setRegions(picked.map { a -> a to (nodes[a]?.name ?: a) }, strict, names) },
            enabled = !running && picked.isNotEmpty(), modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        ) { Text(if (running) "Sending, one at a time…" else "Change ${picked.size} repeater" + if (picked.size == 1) "" else "s") }
        if (rows.isNotEmpty()) {
            GroupTitle("Status")
            Group {
                for (r in rows) GroupRow(r.name, when (r.status) {
                    RemoteBatch.Status.WAITING -> "Waiting"
                    RemoteBatch.Status.SENDING -> "Sending…"
                    RemoteBatch.Status.DONE -> r.note
                    RemoteBatch.Status.NO_ANSWER -> r.note
                    RemoteBatch.Status.REFUSED -> r.note
                }, last = r === rows.last()) {}
            }
        }
    }
}
