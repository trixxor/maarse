package dk.maarse.app.ui

import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dk.maarse.app.ToneRules
import dk.maarse.app.Tones
import dk.maarse.app.tr
import java.util.Locale

private fun secs(ms: Int) = String.format(Locale.US, "%.1f", ms / 1000.0)

/** How far the tune `key` has come in milliseconds, or -1. */
@Composable
private fun elapsed(key: String): Int {
    val playing by Tones.playing.collectAsState()
    var ms by remember { mutableIntStateOf(-1) }
    val now = playing?.takeIf { it.key == key }
    LaunchedEffect(now) {
        while (now != null) {
            val e = (SystemClock.elapsedRealtime() - now.start).toInt()
            if (e >= now.ms) break
            ms = e
            withFrameMillis { }
        }
        ms = -1
    }
    return if (now == null) -1 else ms
}

/** A moving bar with elapsed / total seconds; [idle] is shown when the tune is not playing. */
@Composable
private fun Progress(key: String, total: Int, idle: String, modifier: Modifier = Modifier) {
    val at = elapsed(key)
    Column(modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
        LinearProgressIndicator(progress = { if (at < 0 || total <= 0) 0f else at.toFloat() / total }, modifier = Modifier.fillMaxWidth())
        Text(if (at < 0) idle else "${secs(at)} / ${secs(total)} s", style = MaterialTheme.typography.bodySmall)
    }
}

/** The tune being edited: [cells] is null for one the simple grid cannot show. */
private data class Draft(val id: Int?, val name: String, val cells: List<Int>?, val step: Int, val imported: List<ToneRules.Note>) {
    fun notes() = if (cells != null) ToneRules.fromCells(cells, step) else imported
}

private fun draft(id: Int?, name: String, notes: List<ToneRules.Note>): Draft {
    val grid = ToneRules.toGrid(notes)
    return Draft(id, name, grid?.cells, grid?.step ?: 160, notes)
}

/** The name as shown: built-in names and the default names are translated, the person's own are left as typed. */
private fun shown(tone: Tones.Tone) = if (tone.id < ToneRules.OWN || tone.name == "My tone" || tone.name == "My tune") tr(tone.name) else tone.name

/** A thin bar under a row while its tune plays. */
@Composable
private fun RowProgress(key: String, total: Int) {
    val at = elapsed(key)
    if (at >= 0 && total > 0) LinearProgressIndicator(progress = { at.toFloat() / total }, modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp))
}

/** One row of the list: a name, a line under it and one play button. */
@Composable
private fun ToneRow(label: String, sub: String, key: String, notes: List<ToneRules.Note>, last: Boolean, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
            Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        TextButton(onClick = { Tones.play(notes, key) }, Modifier.heightIn(min = 48.dp).semantics { contentDescription = tr("Play") }) { Text("▶") }
    }
    RowProgress(key, ToneRules.total(notes))
    if (!last) HorizontalDivider(Modifier.padding(start = 14.dp), color = MaterialTheme.colorScheme.outlineVariant)
}

/** Where every play button sounds. The choice is kept on this phone. */
@Composable
private fun PlayOn() {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("maarse-ui", android.content.Context.MODE_PRIVATE) }
    var radio by remember { mutableStateOf(prefs.getBoolean("tn-on-radio", false).also { Tones.onRadio = it }) }
    GroupTitle("Play on")
    SegmentedTabs(listOf(tr("This phone"), tr("The radio")), if (radio) 1 else 0, {
        Tones.hush()
        radio = it == 1
        Tones.onRadio = radio
        prefs.edit().putBoolean("tn-on-radio", radio).apply()
    })
}

/** Settings > My radio > Radio tones: which tone plays when, and the tunes themselves. */
@Composable
internal fun TonesSection() {
    val state by Tones.state.collectAsState()
    var edit by remember { mutableStateOf<Draft?>(null) }
    var bring by remember { mutableStateOf(false) }
    var choosing by remember { mutableStateOf<Int?>(null) }
    LaunchedEffect(Unit) { Tones.ask(force = true) }
    val kinds = state.kinds
    if (kinds == null) {
        Hint("Connect a radio with a beeper (RAK WisMesh Tag) to choose its tones.")
        return
    }
    val open = edit
    if (open != null) {
        val close = { Tones.hush(); edit = null }
        BackHandler { close() }
        TextButton(onClick = close, Modifier.padding(horizontal = 8.dp)) { Text("‹ All tones") }
        PlayOn()
        ToneEditor(open, onChange = { edit = it }, onDelete = { Tones.delete(it); close() })
    } else {
        PlayOn()
        GroupTitle("Which tone plays when")
        Group {
            ToneRules.KINDS.forEachIndexed { kind, (label, _) ->
                val tone = state.tones[kinds.getOrElse(kind) { 0 }]
                ToneRow(label, tone?.let { shown(it) } ?: tr("Silent"), "ev:$kind", tone?.notes.orEmpty(), kind == ToneRules.KINDS.lastIndex) { choosing = kind }
            }
        }
        GroupTitle("Tones")
        val all = state.tones.values.toList()
        Group {
            all.forEachIndexed { i, tone ->
                val sub = tr(if (tone.id < ToneRules.OWN) "Built in" else "Own") + " · " + secs(ToneRules.total(tone.notes)) + " s"
                ToneRow(shown(tone), sub, "t:${tone.id}", tone.notes, i == all.lastIndex) { edit = draft(tone.id, ToneRules.name(shown(tone)), tone.notes) }
            }
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { edit = draft(null, ToneRules.name(tr("My tone")), emptyList()) }, Modifier.heightIn(min = 48.dp)) { Text("+ New tone") }
            OutlinedButton(onClick = { bring = true }, Modifier.heightIn(min = 48.dp)) { Text("Bring in a tune") }
        }
        Hint(tr("{0} of {1} own places used. Tones are kept on the radio, so phone and computer show the same list. A double click on the radio's button mutes it; one press stops a tone.",
            all.count { it.id >= ToneRules.OWN }, ToneRules.SLOTS))
    }
    choosing?.let { kind ->
        AlertDialog(
            onDismissRequest = { choosing = null },
            title = { Text(ToneRules.KINDS[kind].first) },
            confirmButton = { TextButton(onClick = { choosing = null }) { Text("Close") } },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    for ((id, name) in listOf(0 to tr("Silent")) + state.tones.values.map { it.id to shown(it) }) {
                        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { Tones.choose(kind, id) }, verticalAlignment = Alignment.CenterVertically) {
                            RadioButton(selected = kinds[kind] == id, onClick = { Tones.choose(kind, id) })
                            Text(name)
                        }
                    }
                }
            },
        )
    }
    if (bring) BringTune(onDone = { bring = false }) { tune ->
        bring = false
        edit = draft(null, ToneRules.name(tr(tune.name)), tune.notes)
        Tones.play(tune.notes, "draft")
    }
}

/** One tone, opened from the list: its name, the squares and one row of buttons. */
@Composable
private fun ToneEditor(d: Draft, onChange: (Draft) -> Unit, onDelete: (Int) -> Unit) {
    var page by remember(d.id) { mutableIntStateOf(0) }
    var clearArmed by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf("") }
    val notes = d.notes()
    val total = ToneRules.total(notes)
    val side = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 3.dp)
    val tall = Modifier.heightIn(min = 48.dp)
    val own = d.id != null && d.id >= ToneRules.OWN
    val cells = d.cells

    fun save() {
        if (notes.isEmpty()) { message = "Tap at least one square first"; return }
        val id = Tones.save(d.id, d.name, notes)
        if (id == null) message = "All 8 places are full. Delete one first."
        else {
            message = "Tone saved on the radio"
            onChange(d.copy(id = id))
        }
    }

    GroupTitle(if (own) "Change tone" else if (d.id != null) "Built in" else "New tone")
    Group {
        if (d.id != null && !own) Hint("A built-in tone cannot be changed. Save makes your own copy.")
        OutlinedTextField(d.name, { onChange(d.copy(name = it.take(ToneRules.MAX_NAME_BYTES))) }, side, label = { Text("Name") }, singleLine = true)
        if (cells == null) {
            Hint("This tune has notes the simple squares cannot show. You can listen to it and save it.")
            Progress("draft", total, "${secs(total)} s", side)
        } else {
            val steps = ToneRules.MAX_MS / d.step
            val pages = (steps + ToneRules.PAGE - 1) / ToneRules.PAGE
            val at = elapsed("draft")
            val column = if (at < 0) -1 else at / d.step
            // The page turns along with the tune.
            LaunchedEffect(column / ToneRules.PAGE, column >= 0) { if (column >= 0) page = column / ToneRules.PAGE }
            page = page.coerceIn(0, pages - 1)

            SegmentedTabs(ToneRules.SPEEDS.map { tr(it.first) }, ToneRules.SPEEDS.indexOfFirst { it.second == d.step }, { i ->
                val step = ToneRules.SPEEDS[i].second
                val used = cells.dropLastWhile { it == 0 }
                if (used.size * step > ToneRules.MAX_MS) message = "Too long for this speed: a tune can be 5 seconds"
                else {
                    message = ""
                    onChange(d.copy(cells = used, step = step))
                    Tones.play(ToneRules.fromCells(used, step), "draft")
                }
            })
            Text("High", Modifier.fillMaxWidth(), textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
            ToneGrid(cells, steps, page, column, onTurn = { page = (page + it).coerceIn(0, pages - 1) }) { step, pitch ->
                val next = cells.toMutableList()
                while (next.size <= step) next.add(0)
                // One square in each column: the radio plays one note at a time.
                next[step] = if (next[step] == pitch) 0 else pitch
                if (next[step] != 0) Tones.play(listOf(ToneRules.Note(pitch, d.step)))
                clearArmed = false
                message = ""
                onChange(d.copy(cells = next))
            }
            Text("Low", Modifier.fillMaxWidth(), textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
            Row(side, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { page-- }, tall.semantics { contentDescription = tr("Earlier") }, enabled = page > 0) { Text("◀") }
                Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(tr("Page {0} of {1}", page + 1, pages), style = MaterialTheme.typography.bodySmall)
                    Progress("draft", total, tr("{0} of 5.0 s", secs(total)))
                }
                OutlinedButton(onClick = { page++ }, tall.semantics { contentDescription = tr("Later") }, enabled = page < pages - 1) { Text("▶") }
            }
        }
        if (message.isNotEmpty()) Hint(message)
        Row(side, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = { Tones.play(notes, "draft") }, tall.weight(1f)) { Text("▶ Play") }
            Button(onClick = { save() }, tall.weight(1f)) { Text("Save") }
        }
        Row(side, horizontalArrangement = Arrangement.End) {
            if (cells != null) TextButton(onClick = {
                if (clearArmed) { onChange(d.copy(cells = emptyList())); page = 0 }
                clearArmed = !clearArmed
            }, tall) { Text(if (clearArmed) "Tap again to clear" else "Clear") }
            if (own) TextButton(onClick = { onDelete(d.id!!) }, tall) { Text("Delete") }
        }
        Hint("The radio sounds thinner than this phone, and some notes are louder than others. Play it on the radio before you save.")
    }
}

/** Eight columns of the tune across the whole width; swipe for the others. */
@Composable
private fun ToneGrid(cells: List<Int>, steps: Int, page: Int, playing: Int, onTurn: (Int) -> Unit, onTap: (Int, Int) -> Unit) {
    val colours = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().pointerInput(Unit) {
        var drag = 0f
        detectHorizontalDragGestures(onDragStart = { drag = 0f }, onDragEnd = { if (drag < -120) onTurn(1) else if (drag > 120) onTurn(-1) }) { _, d -> drag += d }
    }) {
        for ((row, pitch) in ToneRules.ROWS.withIndex()) Row(Modifier.fillMaxWidth()) {
            for (i in page * ToneRules.PAGE until (page + 1) * ToneRules.PAGE) {
                val on = cells.getOrNull(i) == pitch
                val left = on && cells.getOrNull(i - 1) == pitch
                val right = on && cells.getOrNull(i + 1) == pitch
                val label = tr("Step {0}", i + 1) + ", " + (ToneRules.ROWS.size - row)
                Box(
                    Modifier.weight(1f).height(46.dp)
                        .background(if (i == playing) colours.tertiaryContainer else Color.Transparent)
                        .clickable(enabled = i < steps) { onTap(i, pitch) }
                        .semantics { contentDescription = label }
                        .padding(start = if (left) 0.dp else 3.dp, end = if (right) 0.dp else 3.dp, top = 3.dp, bottom = 3.dp),
                ) {
                    if (i < steps) Box(
                        Modifier.fillMaxSize()
                            .clip(RoundedCornerShape(topStart = if (left) 0.dp else 8.dp, bottomStart = if (left) 0.dp else 8.dp, topEnd = if (right) 0.dp else 8.dp, bottomEnd = if (right) 0.dp else 8.dp))
                            .background(if (!on) colours.surfaceContainerHigh else if (i == playing) colours.tertiary else colours.primary),
                    )
                }
            }
        }
    }
}

/** Ringtone text pasted in, or a ringtone or MIDI file. */
@Composable
private fun BringTune(onDone: () -> Unit, onTune: (ToneRules.Tune) -> Unit) {
    val context = LocalContext.current
    var text by remember { mutableStateOf("") }
    var message by remember { mutableStateOf("") }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val data = runCatching {
            context.contentResolver.openInputStream(uri)?.use { it.readNBytesCompat(1 shl 20) }
        }.getOrNull()
        val tune = data?.let { ToneRules.midi(it) ?: ToneRules.rtttl(String(it)) }
        if (tune == null) message = "This is not ringtone text or a MIDI file" else onTune(tune)
    }
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text("Bring in a tune") },
        confirmButton = {
            TextButton(onClick = {
                val tune = ToneRules.rtttl(text)
                if (tune == null) message = "This is not ringtone text or a MIDI file" else onTune(tune)
            }) { Text("Use this text") }
        },
        dismissButton = { TextButton(onClick = onDone) { Text("Close") } },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), label = { Text("Paste ringtone text here") }, minLines = 3, maxLines = 6)
                OutlinedButton(onClick = { pick.launch(arrayOf("*/*")) }, Modifier.heightIn(min = 48.dp)) { Text("Open a file") }
                if (message.isNotEmpty()) Text(message, color = MaterialTheme.colorScheme.error)
                Text("Ringtone text or a MIDI file. MP3 and WAV cannot be used: the radio's beeper plays one note at a time.", style = MaterialTheme.typography.bodySmall)
            }
        },
    )
}

/** At most [max] bytes of a file (InputStream.readNBytes needs a newer Android). */
private fun java.io.InputStream.readNBytesCompat(max: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(8192)
    while (out.size() < max) {
        val n = read(buf, 0, minOf(buf.size, max - out.size()))
        if (n < 0) break
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}
