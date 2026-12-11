package dk.maarse.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.window.Dialog
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Surface
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.window.DialogProperties
import androidx.compose.material3.Checkbox
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.key
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.fillMaxSize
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
import dk.maarse.app.GameBoards
import dk.maarse.app.ChessTap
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
                        if (kind.choices != null) {
                            Text(
                                if (kind.choices.isEmpty()) "No word list is installed yet. Put a list for a language in the words folder of the app's files (for example da.txt, one word per line)."
                                else "Choose the language of the words.",
                            )
                            kind.choices.forEach { (key, name) -> OutlinedButton(onClick = { start(kind, key) }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { RawText(name) } }
                            Text("Word lists: Danish from Stavekontrolden (Mozilla Public License 1.1, modified), English from SCOWL (Copyright 2000-2026 Kevin Atkinson). The full licence texts are in the third-party/wordlists folder of the source code.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        } else if (kind.firstChoice) {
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


// Chess and Backgammon: what is picked but not yet sent. The shared rules say what is allowed
// ("preview"); this only remembers the taps, and starts again when the game moves on.
private class PickUi {
    var sel by mutableStateOf<Int?>(null)
    var parts by mutableStateOf<List<String>>(emptyList())
    var pre by mutableStateOf<JSONObject?>(null)
    var promo by mutableStateOf<List<String>?>(null)
    var draw by mutableStateOf(false)

    /** Shows the board with these parts of a move made. */
    fun preview(g: Game, next: List<String>, onError: (String?) -> Unit) {
        val error = if (next.isEmpty()) null else Games.call("preview", g.peer, id = g.id, choice = GameBoards.join(next))
        val board = Games.preview
        if (next.isNotEmpty() && board == null) { onError(error); return }
        onError(null)
        parts = next; pre = if (next.isEmpty()) null else board; sel = null; promo = null
    }
}

private val PIECE_PATHS = mapOf(
    'p' to "M22.5 9a6.5 6.5 0 0 1 3.8 11.8c2.7 1.4 4.2 4 4.2 6.7h-3c.5 4 2.5 6.3 5.5 7.8V40H12v-4.700c3-1.5 5-3.8 5.5-7.8h-3c0-2.7 1.5-5.3 4.2-6.7A6.5 6.5 0 0 1 22.5 9z",
    'r' to "M10 7h6v4h3.5V7h6v4H29V7h6v11l-4 3v11l4 3v5H10v-5l4-3V21l-4-3z",
    'n' to "M13 40v-4c0-7 8-9 9-15l-6 4c-3 2-8 0-8-3.5 0-4 6-7 8-11.5l1-6 5 4.500c8 1 13 9 13 19V40z",
    'b' to "M22.5 4a3.2 3.2 0 0 1 1.8 5.8c4.4 3 7.700 7.700 7.700 12.700 0 3.5-1.800 6-4.200 7.500l1 4 5.700 2V40H10.500v-4l5.700-2 1-4c-2.400-1.500-4.200-4-4.200-7.500 0-5 3.300-9.700 7.700-12.700A3.200 3.200 0 0 1 22.500 4z",
    'q' to "M6 13l8 9 2-14 6.5 13L29 8l2 14 8-9-5 19 1.5 3v5h-26v-5l1.5-3z",
    'k' to "M20.5 3h4v4h4v4h-4v4c4-3 13-3 13 5 0 5-4.500 8-6 12l1.500 3v5h-21v-5l1.500-3c-1.500-4-6-7-6-12 0-8 9-8 13-5v-4h-4V7h4z",
)
private val piecePaths: Map<Char, Path> by lazy { PIECE_PATHS.mapValues { PathParser().parsePathString(it.value).toPath() } }

@Composable
private fun Piece(c: Char, modifier: Modifier) {
    val white = c.isUpperCase()
    val path = piecePaths.getValue(c.lowercaseChar())
    Canvas(modifier) {
        scale(size.minDimension / 45f, Offset.Zero) {
            drawPath(path, if (white) Color.White else Color(0xFF222222))
            drawPath(path, if (white) Color(0xFF222222) else Color(0xFFDDDDDD), style = Stroke(1.6f))
        }
    }
}

@Composable
private fun ColumnScope.ChessBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val ui = remember(g.peer, g.id, board.toString()) { PickUi() }
    val b = ui.pre ?: board
    val moves = GameBoards.chessMoves(board)
    val white = board.getBoolean("white")
    val cells = b.getString("cells")
    val last = b.optJSONArray("last")?.let { a -> (0 until a.length()).map { a.getInt(it) } } ?: emptyList()
    val check = if (b.isNull("check")) -1 else b.getInt("check")
    val end = if (b.isNull("end")) null else b.getString("end")
    val sel = ui.sel
    val light = Color(0xFFEEE2C8)
    val dark = Color(0xFFA9835A)
    Text(if (white) "You play white." else "You play black.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Column(Modifier.widthIn(max = 640.dp).fillMaxWidth().border(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
        for (row in 0 until 8) Row(Modifier.fillMaxWidth()) {
            for (col in 0 until 8) {
                val i = row * 8 + col
                val c = cells[i]
                val to = sel != null && moves.any { it.from == sel && it.to == i }
                val from = can && ui.parts.isEmpty() && moves.any { it.from == i }
                val bg = when {
                    i == check -> Color(0xFFE05050)
                    sel == i -> Color(0xFFF2D14B)
                    i in last -> if ((col + row) % 2 == 1) Color(0xFFC8B548) else Color(0xFFE4DC7C)
                    (col + row) % 2 == 1 -> dark
                    else -> light
                }
                val name = GameBoards.squareName(i, white)
                Box(
                    Modifier.weight(1f).aspectRatio(1f).background(bg)
                        .clickable(enabled = to || from) {
                            if (to) when (val t = GameBoards.chessTap(moves, sel, i)) {
                                is ChessTap.Promotion -> ui.promo = t.moves
                                is ChessTap.Preview -> ui.preview(g, listOf(t.move), error)
                                is ChessTap.Select -> ui.sel = t.square
                            } else { ui.sel = if (sel == i) null else i; ui.promo = null }
                        }
                        .semantics { contentDescription = name },
                    contentAlignment = Alignment.Center,
                ) {
                    if (c != '.') Piece(c, Modifier.fillMaxWidth(0.9f).aspectRatio(1f))
                    if (to) Box(Modifier.fillMaxWidth(if (c != '.') 0.96f else 0.3f).aspectRatio(1f).clip(CircleShape).let {
                        if (c != '.') it.border(3.dp, Color(0xFF2E9E4F), CircleShape) else it.background(Color(0xCC2E9E4F))
                    })
                }
            }
        }
    }
    if (end != null) Text(GameBoards.CHESS_END.getValue(end))
    else if (check >= 0) Text("Check!", color = MaterialTheme.colorScheme.error)
    ui.promo?.let { promo ->
        Text("Which piece should the pawn become?")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            promo.forEach { m ->
                val piece = m.last()
                OutlinedButton(onClick = { ui.preview(g, listOf(m), error) }, Modifier.size(56.dp).semantics {
                    contentDescription = tr(mapOf('q' to "Queen", 'r' to "Rook", 'b' to "Bishop", 'n' to "Knight").getValue(piece))
                }, contentPadding = androidx.compose.foundation.layout.PaddingValues(4.dp)) {
                    Piece(if (white) piece.uppercaseChar() else piece, Modifier.fillMaxWidth().aspectRatio(1f))
                }
            }
        }
    }
    if (ui.parts.isNotEmpty() && end == null) Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { ui.draw = !ui.draw }.padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Checkbox(ui.draw, { ui.draw = it })
        Text("Offer a draw with this move")
    }
    if (ui.parts.isEmpty() && can) {
        Text(if (sel == null) "Tap a piece to see where it can go." else "Tap a marked square.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    } else if (ui.parts.isEmpty() && board.optBoolean("offered")) Text("You offered a draw.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (ui.parts.isEmpty() && can && board.optBoolean("offer")) Text(tr("{0} offers a draw. Accept it, or just move.", Node.label(g.peer)), Modifier.padding(horizontal = 10.dp))
    Spacer(Modifier.weight(1f))
    if (ui.parts.isNotEmpty()) ActionRow {
        Action("Undo", Modifier.weight(1f)) { ui.preview(g, emptyList(), error) }
        Action("Send move", Modifier.weight(2f), primary = true) { move(GameBoards.chessSend(ui.parts[0], ui.draw)) }
    } else if (can && board.optBoolean("offer")) ActionRow {
        Action("Accept draw", Modifier.weight(1f), primary = true) { move("draw") }
    }
}

@Composable
private fun Die(n: Int, used: Boolean) {
    val on = listOf(listOf(), listOf(4), listOf(0, 8), listOf(0, 4, 8), listOf(0, 2, 6, 8), listOf(0, 2, 4, 6, 8), listOf(0, 2, 3, 5, 6, 8))[n]
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(Modifier.size(30.dp).semantics { contentDescription = n.toString() }) {
        val s = size.minDimension
        drawRoundRect(if (used) Color(0x33808080) else Color.White, cornerRadius = androidx.compose.ui.geometry.CornerRadius(s * 0.18f))
        drawRoundRect(Color(0xFF555555), cornerRadius = androidx.compose.ui.geometry.CornerRadius(s * 0.18f), style = Stroke(2f))
        for (i in on) drawCircle(if (used) Color(0x66555555) else Color(0xFF222222), s * 0.09f, Offset(s * (0.25f + 0.25f * (i % 3)), s * (0.25f + 0.25f * (i / 3))))
    }
}

@Composable
private fun ColumnScope.BackgammonBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val ui = remember(g.peer, g.id, board.toString()) { PickUi() }
    val b = ui.pre ?: board
    val accept = board.optBoolean("accept")
    val playing = can && !accept
    val steps = if (playing) GameBoards.steps(b) else emptyList()
    val sel = ui.sel
    val points = b.getJSONArray("points").let { a -> (0 until a.length()).map { a.getInt(it) } }
    val bar = b.getJSONArray("bar").let { listOf(it.getInt(0), it.getInt(1)) }
    val off = b.getJSONArray("off").let { listOf(it.getInt(0), it.getInt(1)) }
    val lastObj = b.optJSONObject("last")
    val moved = if (ui.parts.isEmpty() && lastObj != null) lastObj.getJSONArray("moved").let { a -> (0 until a.length()).map { a.getJSONArray(it).getInt(1) }.toSet() } else emptySet()
    val mineC = Color.White
    val theirsC = Color(0xFF3A2A22)
    val toColor = Color(0xFF2E9E4F)
    val canColor = Color(0xFFF2D14B)

    @Composable
    fun Spot(point: Int, mine: Int, theirs: Int, low: Boolean, modifier: Modifier) {
        val to = sel != null && GameBoards.stepTo(steps, sel, point) != null && point in 1..24
        val from = steps.any { it.from == point }
        val base = if (point == 0 || point == 25) Color(0xFF6B4A32) else if (point % 2 == 1) Color(0xFFB07A4F) else Color(0xFFD9B98C)
        val name = if (point == 25) tr("The bar") else tr("Point {0}", point)
        Column(
            modifier.fillMaxHeight().background(base.copy(alpha = 0.55f))
                .then(if (to) Modifier.border(3.dp, toColor) else if (sel == point) Modifier.border(3.dp, MaterialTheme.colorScheme.primary) else if (from) Modifier.border(2.dp, canColor) else if (point in moved) Modifier.border(2.dp, Color(0xFF6C8EBF)) else Modifier)
                .clickable(enabled = to || from) { if (to) {
                    val s = GameBoards.stepTo(steps, sel, point)!!
                    ui.preview(g, ui.parts + GameBoards.stepPart(s), error)
                } else ui.sel = if (sel == point) null else point }
                .semantics { contentDescription = name },
            verticalArrangement = if (low) Arrangement.Bottom else Arrangement.Top,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            val men = buildList { repeat(minOf(mine, 5)) { add(true to mine) }; repeat(minOf(theirs, 5)) { add(false to theirs) } }
            val ordered = if (low) men.reversed() else men
            ordered.forEachIndexed { idx, (m, n) ->
                val top = if (low) idx == 0 else idx == men.size - 1
                Box(Modifier.fillMaxWidth(0.92f).aspectRatio(1f).clip(CircleShape).background(if (m) mineC else theirsC).border(1.dp, Color(0xFF222222), CircleShape), contentAlignment = Alignment.Center) {
                    if (top && n > 5) RawText(n.toString(), fontSize = 11.sp, color = if (m) Color.Black else Color.White)
                }
            }
        }
    }

    @Composable
    fun Half(range: IntProgression, low: Boolean, barMine: Int, barTheirs: Int, barPoint: Int) {
        Row(Modifier.fillMaxWidth().height(180.dp)) {
            val firstHalf = range.toList().take(6)
            val secondHalf = range.toList().drop(6)
            firstHalf.forEach { p -> Spot(p, maxOf(points[p - 1], 0), maxOf(-points[p - 1], 0), low, Modifier.weight(1f)) }
            Spot(barPoint, barMine, barTheirs, low, Modifier.weight(0.8f))
            secondHalf.forEach { p -> Spot(p, maxOf(points[p - 1], 0), maxOf(-points[p - 1], 0), low, Modifier.weight(1f)) }
        }
    }
    // Top row 13-24, bottom row 12-1, the bar between the quarters.
    Column(Modifier.widthIn(max = 640.dp).fillMaxWidth().border(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
        Half((13..24), false, 0, bar[1], 0)
        Half((12 downTo 1), true, bar[0], 0, 25)
    }
    val bearing = sel != null && GameBoards.stepTo(steps, sel, 0) != null
    RawText(tr("Taken off: you {0}, {1} {2}", off[0], Node.label(g.peer), off[1]), style = MaterialTheme.typography.bodySmall)
    if (lastObj != null && ui.parts.isEmpty()) {
        val d = lastObj.getJSONArray("dice")
        GameBoards.lastTurn(lastObj.getBoolean("mine"), lastObj.getJSONArray("moved").length(), d.getInt(0), d.getInt(1), Node.label(g.peer)) { t, a -> tr(t, *a) }
            ?.let { RawText(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
    if (b.optBoolean("gammon")) Text("A gammon: the loser had not taken any checker off.")
    if (playing) {
        val dice = board.getJSONArray("dice").let { a -> (0 until a.length()).map { a.getInt(it) } }
        val left = b.optJSONArray("left")?.let { a -> (0 until a.length()).map { a.getInt(it) } } ?: emptyList()
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Your dice:")
            GameBoards.usedDice(dice, left).forEach { (n, used) -> Die(n, used) }
        }
    }
    val done = b.optBoolean("done")
    if (playing) Text(if (done) "Press Send move." else if (sel == null) "Tap a checker with a yellow ring." else "Tap a green point.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Text("Your checkers are white. Move them round to the bottom right, then take them off.", Modifier.padding(horizontal = 10.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    Spacer(Modifier.weight(1f))
    if (accept) ActionRow { Action("Accept", Modifier.weight(1f), primary = true) { move("accept") } }
    else if (playing) ActionRow {
        Action("Undo", Modifier.weight(1f), enabled = ui.parts.isNotEmpty()) { ui.preview(g, ui.parts.dropLast(1), error) }
        if (bearing) Action("Take it off", Modifier.weight(1.4f)) { ui.preview(g, ui.parts + GameBoards.stepPart(GameBoards.stepTo(steps, sel, 0)!!), error) }
        Action("Send move", Modifier.weight(2f), primary = true, enabled = done) { move(GameBoards.backgammonSend(ui.parts)) }
    }
}

/** Pinch or double-tap to zoom a board and drag to move it; taps on the content still land where they are made. */
@Composable
private fun ZoomBox(modifier: Modifier, content: @Composable () -> Unit) {
    var zoom by remember { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    var box by remember { mutableStateOf(androidx.compose.ui.unit.IntSize.Zero) }
    fun clamp(o: Offset, z: Float) = Offset(
        o.x.coerceIn(box.width * (1f - z), 0f),
        o.y.coerceIn(box.height * (1f - z), 0f),
    )
    // Keeps the content point under [at] fixed while the zoom changes.
    fun zoomTo(z: Float, at: Offset) {
        val nz = z.coerceIn(1f, 4f)
        pan = clamp((pan - at) * (nz / zoom) + at, nz)
        zoom = nz
    }
    Box(
        modifier.clipToBounds().onSizeChanged { box = it }
            .pointerInput(Unit) {
                // Watches without consuming; the second tap of a double tap is consumed so it does not reach the squares.
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    val up = waitForUpOrCancellation(PointerEventPass.Initial) ?: return@awaitEachGesture
                    val t0 = up.uptimeMillis
                    val second = withTimeoutOrNull(280) { awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial) } ?: return@awaitEachGesture
                    if (second.position.minus(down.position).getDistance() > viewConfiguration.touchSlop * 4) return@awaitEachGesture
                    second.consume()
                    waitForUpOrCancellation(PointerEventPass.Initial)?.consume()
                    if (zoom > 1.05f) { pan = Offset.Zero; zoom = 1f } else zoomTo(1.9f, second.position)
                }
            }
            .pointerInput(Unit) {
                detectTransformGestures { centroid, dragged, scale, _ ->
                    val nz = (zoom * scale).coerceIn(1f, 4f)
                    pan = clamp((pan - centroid) * (nz / zoom) + centroid + dragged, nz)
                    zoom = nz
                }
            },
    ) {
        Box(Modifier.fillMaxSize().graphicsLayer {
            scaleX = zoom; scaleY = zoom; translationX = pan.x; translationY = pan.y
            transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0f)
        }) { content() }
    }
}

@Composable
private fun ActionRow(content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), content = content)
}

/** A bottom bar button with a large touch target (at least 52 dp high). */
@Composable
private fun Action(label: String, modifier: Modifier, primary: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val pad = androidx.compose.foundation.layout.PaddingValues(horizontal = 2.dp)
    val m = modifier.heightIn(min = 52.dp)
    if (primary) Button(onClick, m, enabled = enabled, contentPadding = pad) { Text(label, maxLines = 1, fontWeight = FontWeight.Bold) }
    else OutlinedButton(onClick, m, enabled = enabled, contentPadding = pad) { Text(label, maxLines = 1, fontSize = 13.sp) }
}

// The word tile game: what is picked but not yet sent (the shared rules answer "preview").
private class WordsUi {
    var sel by mutableStateOf<Int?>(null)
    var letter by mutableStateOf<String?>(null)
    var parts by mutableStateOf<List<String>>(emptyList())
    var pre by mutableStateOf<JSONObject?>(null)
    var swapping by mutableStateOf(false)
    var swap by mutableStateOf<List<Int>>(emptyList())

    fun preview(g: Game, next: List<String>, onError: (String?) -> Unit) {
        val error = if (next.isEmpty()) null else Games.call("preview", g.peer, id = g.id, choice = GameBoards.join(next))
        val board = Games.preview
        if (next.isNotEmpty() && board == null) { onError(error); return }
        onError(null)
        parts = next; pre = if (next.isEmpty()) null else board; sel = null; letter = null
    }
}

private val WORD_TILE = Color(0xFFF6D98A)
private val WORD_TILE_EDGE = Color(0xFFC49A3C)
private val WORD_INK = Color(0xFF2B2118)

@Composable
private fun ColumnScope.WordsBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val ui = remember(g.peer, g.id, board.toString()) { WordsUi() }
    val b = ui.pre ?: board
    val who = Node.label(g.peer)
    val mine = g.yourTurn && !board.optBoolean("ending") && !board.optBoolean("accept")
    val size = board.getInt("size")
    val cells = b.getJSONArray("cells").let { a -> (0 until a.length()).map { a.getString(it) } }
    val premium = board.getString("premium")
    val values = board.getJSONObject("values")
    fun value(letter: String) = if (values.has(letter)) values.get(letter).toString() else ""
    val rack = board.getJSONArray("rack").let { a -> (0 until a.length()).map { a.getString(it) } }
    val left = GameBoards.wordsLeft(rack, ui.parts)
    val placed = GameBoards.wordsPlaced(b, ui.parts.isNotEmpty())
    val lastCells = if (ui.parts.isEmpty()) board.optJSONObject("last")?.optJSONArray("cells")?.let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() } ?: emptySet() else emptySet()
    val sel = ui.sel

    fun tap(pos: Int) {
        if (pos in placed) { ui.preview(g, GameBoards.wordsWithout(ui.parts, pos, size), error); return }
        val tile = left.getOrNull(sel ?: return) ?: return
        val part = GameBoards.wordsPart(pos, size, tile, ui.letter) ?: return
        ui.letter = null
        ui.preview(g, ui.parts + part, error)
    }

    val score = board.getJSONArray("score")
    val bag = board.getJSONArray("bag")
    Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        RawText(tr("You {0} : {1} {2}", score.getInt(0), score.getInt(1), who), fontSize = 18.sp, fontWeight = FontWeight.Bold)
        RawText(tr("Bags: {0} / {1}", bag.getInt(0), bag.getInt(1)), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    ZoomBox(Modifier.fillMaxWidth().aspectRatio(1f).background(Color(0xFF5D4B3A))) {
    Column(Modifier.fillMaxSize().padding(1.dp), verticalArrangement = Arrangement.spacedBy(1.dp)) {
        for (r in 0 until size) Row(Modifier.fillMaxWidth().weight(1f), horizontalArrangement = Arrangement.spacedBy(1.dp)) {
            for (c in 0 until size) {
                val pos = r * size + c
                val v = cells[pos]
                val prem = premium[pos]
                val label = GameBoards.wordsPremium(prem)
                val blank = GameBoards.wordsIsBlank(v)
                val bg = when {
                    v.isNotEmpty() -> if (pos in placed) Color(0xFFFFF0B8) else WORD_TILE
                    label == "2W" -> Color(0xFFE9A898)
                    label == "3W" -> Color(0xFFCC5A43)
                    label == "2L" -> Color(0xFFB7D6E6)
                    label == "3L" -> Color(0xFF4B86ad)
                    else -> Color(0xFFEFE6D2)
                }
                val ink = if (v.isEmpty() && (label == "3W" || label == "3L")) Color.White else WORD_INK
                val ring = if (pos in placed) Modifier.border(2.dp, MaterialTheme.colorScheme.primary) else if (pos in lastCells) Modifier.border(2.dp, Color(0xFF8A3A2A)) else Modifier
                Box(
                    Modifier.weight(1f).fillMaxHeight().background(bg).then(ring)
                        .clickable(enabled = mine && (v.isEmpty() || pos in placed)) { tap(pos) }
                        .semantics { contentDescription = if (v.isNotEmpty()) v else label ?: "" },
                    contentAlignment = Alignment.Center,
                ) {
                    if (v.isNotEmpty()) {
                        RawText(v.uppercase(), fontSize = 19.sp, fontWeight = FontWeight.Bold, color = if (blank) Color(0xFF8A5A00) else ink)
                        if (!blank) RawText(value(v.uppercase()), fontSize = 9.sp, color = ink, modifier = Modifier.align(Alignment.BottomEnd).padding(end = 1.dp))
                    } else if (pos == size * size / 2) RawText("\u2605", fontSize = 18.sp, color = Color(0xFF8A3A2A))
                    else if (label != null) RawText(label, fontSize = 11.sp, fontWeight = FontWeight.Bold, color = ink)
                }
            }
        }
    }
    }
    val lp = board.optJSONObject("last")
    if (lp != null && ui.parts.isEmpty()) {
        val name = if (lp.getBoolean("mine")) tr("You") else who
        val text = when (lp.getString("kind")) {
            "play" -> tr("{0} played {1} for {2} points.", name, lp.getJSONArray("words").let { a -> (0 until a.length()).joinToString(", ") { a.getJSONArray(it).getString(0) } }, lp.getInt("points"))
            "swap" -> tr("{0} swapped {1} tiles.", name, lp.getInt("count"))
            else -> tr("{0} passed.", name)
        }
        RawText(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (board.optBoolean("mismatch")) Text("Your word list is not the same as your friend's, so you cannot play this game. Both of you need the same list.", color = MaterialTheme.colorScheme.error)
    if (board.optBoolean("waiting_tiles")) Text("Your tiles come after the first move.", style = MaterialTheme.typography.bodySmall)
    if (board.optBoolean("ending") && !g.finished) Text("The game is over. The tiles are being counted.")
    if (g.finished && board.has("left")) board.getJSONArray("left").let { RawText(tr("Tiles left over: you {0} points, {1} {2} points.", it.getInt(0), who, it.getInt(1))) }
    if (board.optBoolean("accept")) Button(onClick = { move("accept") }) { Text("Accept") }
    if (!mine) return

    var confirmPass by remember { mutableStateOf(false) }
    val swapping = ui.swapping
    val blankPicked = !swapping && sel != null && left.getOrNull(sel) == "?"
    if (blankPicked) {
        val letters = values.keys().asSequence().toList()
        Column(Modifier.padding(horizontal = 6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            letters.chunked(9).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterHorizontally), modifier = Modifier.fillMaxWidth()) {
                    row.forEach { l ->
                        val on = ui.letter == l
                        Box(
                            Modifier.size(40.dp).clip(RoundedCornerShape(6.dp))
                                .background(if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh)
                                .clickable { ui.letter = l },
                            contentAlignment = Alignment.Center,
                        ) { RawText(l, fontWeight = FontWeight.Bold, color = if (on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface) }
                    }
                }
            }
        }
    }
    val ok = b.optBoolean("valid")
    val words = b.optJSONArray("words")
    val infoColor = MaterialTheme.colorScheme.onSurfaceVariant
    if (swapping) RawText(tr("Tap the tiles to swap. They go back into your bag and you draw new ones."), Modifier.padding(horizontal = 10.dp), style = MaterialTheme.typography.bodySmall, color = infoColor)
    else if (ui.parts.isNotEmpty()) RawText(
        if (ok) tr("{0} = {1} points", (0 until (words?.length() ?: 0)).joinToString(" + ") { words!!.getJSONObject(it).let { w -> w.getString("word") + " " + w.getInt("points") } }, b.getInt("points"))
        else b.optString("problem", ""),
        Modifier.padding(horizontal = 10.dp), color = if (ok) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.error,
    ) else RawText(
        GameBoards.wordsHint(blankPicked, ui.letter, sel != null) + if (board.optBoolean("can_swap")) "" else " " + tr("Too few tiles are left in your bag to swap"),
        Modifier.padding(horizontal = 10.dp), style = MaterialTheme.typography.bodySmall, color = infoColor,
    )
    Spacer(Modifier.weight(1f))
    // The rack: seven equal slots across the full width.
    Row(Modifier.fillMaxWidth().padding(horizontal = 3.dp), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        for (i in 0 until maxOf(7, left.size)) {
            val tile = left.getOrNull(i)
            if (tile == null) { Spacer(Modifier.weight(1f)); continue }
            val on = if (swapping) i in ui.swap else sel == i
            Box(
                Modifier.weight(1f).aspectRatio(0.88f)
                    .padding(top = if (on && !swapping) 0.dp else 6.dp)
                    .clip(RoundedCornerShape(8.dp)).background(WORD_TILE)
                    .border(if (on) 4.dp else 2.dp, if (on) MaterialTheme.colorScheme.primary else WORD_TILE_EDGE, RoundedCornerShape(8.dp))
                    .clickable {
                        if (swapping) ui.swap = if (i in ui.swap) ui.swap - i else ui.swap + i
                        else { ui.sel = if (sel == i) null else i; ui.letter = null }
                    }
                    .semantics { contentDescription = if (tile == "?") tr("Blank tile") else tile },
                contentAlignment = Alignment.Center,
            ) {
                if (tile != "?") {
                    RawText(tile, fontSize = 32.sp, fontWeight = FontWeight.Bold, color = WORD_INK)
                    RawText(value(tile), fontSize = 12.sp, color = WORD_INK, modifier = Modifier.align(Alignment.BottomEnd).padding(end = 4.dp, bottom = 2.dp))
                }
            }
        }
    }
    if (swapping) ActionRow {
        Action("Cancel", Modifier.weight(2f)) { ui.swapping = false; ui.swap = emptyList() }
        Action(tr("Swap {0} tiles", ui.swap.size), Modifier.weight(3f), primary = true, enabled = ui.swap.isNotEmpty()) { move(GameBoards.wordsSwap(left, ui.swap)) }
    } else ActionRow {
        val has = ui.parts.isNotEmpty()
        Action("Send move", Modifier.weight(2.2f), primary = true, enabled = has && ok) { move(GameBoards.join(ui.parts)) }
        Action("Undo", Modifier.weight(1f), enabled = has) { ui.preview(g, ui.parts.dropLast(1), error) }
        Action("Clear", Modifier.weight(1f), enabled = has) { ui.preview(g, emptyList(), error) }
        Action("Swap", Modifier.weight(1f), enabled = !has && board.optBoolean("can_swap")) { ui.swapping = true; ui.sel = null }
        Action("Pass", Modifier.weight(1f), enabled = !has) { confirmPass = true }
    }
    if (confirmPass) AlertDialog(
        onDismissRequest = { confirmPass = false },
        title = { Text("Pass this turn?") },
        confirmButton = { TextButton(onClick = { confirmPass = false; move("pass") }) { Text("Pass") } },
        dismissButton = { TextButton(onClick = { confirmPass = false }) { Text("Cancel") } },
    )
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
    val wide = g.game == "chess" || g.game == "backgammon" || g.game == "words"
    var info by remember(id) { mutableStateOf(false) }
    var menu by remember(id) { mutableStateOf(false) }
    if (wide) Dialog(onDismissRequest = onDone, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        // A screen of its own: slim top bar, the board edge to edge, the actions at the bottom.
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize()) {
                Row(Modifier.fillMaxWidth().padding(start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = onDone) { Icon(Icons.Default.Close, "Close") }
                    Column(Modifier.weight(1f)) {
                        Text(g.name, fontWeight = FontWeight.SemiBold, maxLines = 1)
                        RawText(status(g), style = MaterialTheme.typography.bodySmall, maxLines = 2, fontWeight = FontWeight.Bold, color = if (can) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                    }
                    IconButton(onClick = { info = true }) { Icon(Icons.Default.Info, "How to play") }
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, "More") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            if (!g.finished && g.status != "invited" && g.status != "offered") DropdownMenuItem(text = { Text("Give up") }, onClick = { menu = false; sure = true })
                            if (g.status == "invited") DropdownMenuItem(text = { Text("No thanks") }, onClick = { menu = false; act("decline", "") })
                            if (g.status == "offered") DropdownMenuItem(text = { Text("Take it back") }, onClick = { menu = false; act("resign", "") })
                            if (g.sendAgain && g.status != "elsewhere") DropdownMenuItem(text = { Text("Send again") }, onClick = { menu = false; act("again", "") })
                            DropdownMenuItem(text = { Text("How to play") }, onClick = { menu = false; info = true })
                        }
                    }
                }
                Column(Modifier.weight(1f).fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    when (g.game) {
                        "chess" -> ChessBoard(g, g.board, can, { act("move", it) }) { error = it }
                        "backgammon" -> BackgammonBoard(g, g.board, can, { act("move", it) }) { error = it }
                        "words" -> WordsBoard(g, g.board, can, { act("move", it) }) { error = it }
                    }
                }
                Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    if (g.status == "invited" && g.game == "chess") Text("Moving a piece accepts the game.")
                    g.warning?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    if (g.finished) Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(onClick = { onAgain(g.game) }, Modifier.weight(1f).heightIn(min = 52.dp)) { Text("Play again") }
                        OutlinedButton(onClick = { act("remove", ""); onDone() }, Modifier.weight(1f).heightIn(min = 52.dp)) { Text("Remove from the list") }
                    }
                }
            }
        }
    } else AlertDialog(
        onDismissRequest = onDone,
        title = { Text(g.name) },
        text = {
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(g.rules, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                RawText(status(g), fontWeight = FontWeight.Bold, style = MaterialTheme.typography.titleMedium, color = if (can) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                when (g.game) {
                    "four" -> FourBoard(g, g.board, can) { act("move", it) }
                    "rps" -> RpsBoard(g, g.board, can) { act("move", it) }
                    "chess" -> ChessBoard(g, g.board, can, { act("move", it) }) { error = it }
                    "backgammon" -> BackgammonBoard(g, g.board, can, { act("move", it) }) { error = it }
                    "words" -> WordsBoard(g, g.board, can, { act("move", it) }) { error = it }
                }
                if (g.status == "invited" && g.game == "four") Text("Tap a column to accept and make the first move.")
                if (g.status == "invited" && g.game == "chess") Text("Moving a piece accepts the game.")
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
    if (info) AlertDialog(
        onDismissRequest = { info = false },
        title = { Text(g.name) },
        text = { Text(g.rules) },
        confirmButton = { TextButton(onClick = { info = false }) { Text("Close") } },
    )
    if (sure) AlertDialog(
        onDismissRequest = { sure = false },
        title = { Text("Give up this game?") },
        confirmButton = { TextButton(onClick = { sure = false; act("resign", "") }) { Text("Give up") } },
        dismissButton = { TextButton(onClick = { sure = false }) { Text("Cancel") } },
    )
}
