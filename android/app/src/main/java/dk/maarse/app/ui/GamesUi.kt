package dk.maarse.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text as RawText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dk.maarse.app.Game
import dk.maarse.app.GameKind
import dk.maarse.app.Games
import dk.maarse.app.Node
import dk.maarse.app.tr
import org.json.JSONObject

// The screens of the games; the same texts and steps as the web client's <games> section.

private fun status(g: Game) = g.statusWords(Node.label(g.peer)) { text, who -> tr(text, who) }

/** The games with this contact, above the messages: running ones first. */
@Composable
fun GameStrip(peer: String, onOpen: (String) -> Unit) {
    val all by Games.games.collectAsState()
    val games = all.filter { it.peer == peer }.sortedBy { it.finished }
    if (games.isEmpty()) return
    Column(
        Modifier.fillMaxWidth().heightIn(max = 132.dp).verticalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        games.forEach { g ->
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
                    .background(if (g.mine) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer)
                    .clickable { onOpen(g.id) }.padding(start = 12.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f).padding(vertical = 4.dp)) {
                    Text(g.name, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)
                    RawText(status(g), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                TextButton(onClick = { onOpen(g.id) }) { Text("Open") }
                if (g.finished) IconButton(onClick = { Games.call("remove", g.peer, id = g.id) }) { Icon(Icons.Default.Close, "Remove from the list") }
            }
        }
    }
}

private val RPS = listOf("r" to "Rock", "p" to "Paper", "s" to "Scissors")
private fun rpsName(c: String) = tr(RPS.firstOrNull { it.first == c }?.second ?: "")

@Composable
private fun RpsChoices(onPick: (String) -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        RPS.forEach { (c, name) -> OutlinedButton(onClick = { onPick(c) }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(name) } }
    }
}

/** Choose a game for this contact; [only] shows one of them (play again). */
@Composable
fun GamePicker(peer: String, only: String? = null, onDone: () -> Unit, onStarted: (String) -> Unit) {
    val catalog by Games.catalog.collectAsState()
    var error by remember { mutableStateOf(if (catalog.isEmpty()) Games.call("list") else null) }
    val start = { kind: GameKind, choice: String ->
        error = Games.call("challenge", peer, game = kind.game, choice = choice)
        if (error == null) Games.games.value.firstOrNull { it.peer == peer && it.game == kind.game }?.let { onStarted(it.id) } ?: onDone()
    }
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(tr("Play with {0}", Node.label(peer))) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                catalog.filter { only == null || it.game == only }.forEach { kind ->
                    Column(
                        Modifier.fillMaxWidth().border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(12.dp)).padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(kind.name, fontWeight = FontWeight.SemiBold)
                        Text(kind.rules, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (kind.firstChoice) {
                            Text("Choose your first one. It stays hidden until they have chosen.", style = MaterialTheme.typography.bodySmall)
                            RpsChoices { start(kind, it) }
                        } else Button(onClick = { start(kind, "") }) { Text("Challenge") }
                    }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Close") } },
    )
}

@Composable
private fun Disc(color: Color, modifier: Modifier, ring: Boolean = false) {
    Box(
        modifier.aspectRatio(1f).clip(CircleShape).background(color)
            .border(if (ring) 3.dp else 1.dp, if (ring) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.outlineVariant, CircleShape),
    )
}

@Composable
private fun FourBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val mine = MaterialTheme.colorScheme.primary
    val theirs = Color(0xFFD98A12)
    val empty = MaterialTheme.colorScheme.surface
    val cells = board.getString("cells")
    val open = board.getJSONArray("open").let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() }
    val line = board.optJSONArray("line")?.let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() } ?: emptySet()
    val last = if (board.isNull("last")) -1 else board.getInt("last")
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Disc(mine, Modifier.size(14.dp))
        Text("You", style = MaterialTheme.typography.bodySmall)
        Disc(theirs, Modifier.size(14.dp))
        RawText(Node.label(g.peer), style = MaterialTheme.typography.bodySmall)
    }
    Row(Modifier.widthIn(max = 420.dp).fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest).padding(2.dp)) {
        for (c in 0 until 7) {
            val label = tr("Column {0}", c + 1)
            Column(
                Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).clickable(enabled = can && c in open) { move(c.toString()) }
                    .semantics { contentDescription = label }.padding(1.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                for (r in 0 until 6) {
                    val i = r * 7 + c
                    Disc(when (cells[i]) { 'm' -> mine; 't' -> theirs; else -> empty }, Modifier.fillMaxWidth(), ring = i in line || i == last)
                }
            }
        }
    }
}

@Composable
private fun RpsBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val who = Node.label(g.peer)
    RawText(tr("You {0} : {1} {2}", board.getInt("mine"), board.getInt("theirs"), who), fontSize = 22.sp, fontWeight = FontWeight.Bold)
    val rounds = board.getJSONArray("rounds")
    for (i in 0 until rounds.length()) {
        val r = rounds.getJSONObject(i)
        val won = r.getInt("won")
        RawText(
            "${i + 1}. " + tr("You: {0}, {1}: {2}", rpsName(r.getString("mine")), who, rpsName(r.getString("theirs"))) +
                " · " + tr(if (won > 0) "your round" else if (won < 0) "their round" else "a draw"),
            style = MaterialTheme.typography.bodySmall,
        )
    }
    if (!board.isNull("chosen") && !g.finished) RawText(tr("Your choice: {0}", rpsName(board.getString("chosen"))))
    if (can) {
        Text("Choose. The other side cannot see it before choosing too.", style = MaterialTheme.typography.bodySmall)
        RpsChoices(move)
    }
}

/** One game: its board, whose turn it is and what can be done. */
@Composable
fun GameDialog(peer: String, id: String, onDone: () -> Unit, onAgain: (String) -> Unit) {
    val all by Games.games.collectAsState()
    val g = all.firstOrNull { it.peer == peer && it.id == id } ?: return
    var error by remember(id) { mutableStateOf<String?>(null) }
    var sure by remember(id) { mutableStateOf(false) }
    val act = { op: String, choice: String -> error = Games.call(op, peer, id = id, choice = choice) }
    val can = g.mine
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text(g.name) },
        text = {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(g.rules, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                RawText(status(g), fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium, color = if (can) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                when (g.game) {
                    "four" -> FourBoard(g, g.board, can) { act("move", it) }
                    "rps" -> RpsBoard(g, g.board, can) { act("move", it) }
                }
                if (g.status == "invited" && g.game == "four") Text("Tap a column to accept and make the first move.")
                g.warning?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (g.status == "invited") OutlinedButton(onClick = { act("decline", "") }) { Text("No thanks") }
                else if (g.status == "offered") OutlinedButton(onClick = { act("resign", "") }) { Text("Take it back") }
                else if (!g.finished) OutlinedButton(onClick = { sure = true }) { Text("Give up") }
                if (g.sendAgain && g.status != "elsewhere") {
                    OutlinedButton(onClick = { act("again", "") }) { Text("Send again") }
                    if (!g.finished) Text("No answer for a long time? Send again, in case the message was lost.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (g.finished) {
                    Button(onClick = { onAgain(g.game) }) { Text("Play again") }
                    OutlinedButton(onClick = { act("remove", ""); onDone() }) { Text("Remove from the list") }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Close") } },
    )
    if (sure) AlertDialog(
        onDismissRequest = { sure = false },
        title = { Text("Give up this game?") },
        confirmButton = { TextButton(onClick = { sure = false; act("resign", "") }) { Text("Give up") } },
        dismissButton = { TextButton(onClick = { sure = false }) { Text("Cancel") } },
    )
}
