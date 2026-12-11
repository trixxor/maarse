package dk.maarse.app.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.role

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

// ---- the shared look: small pieces used by the shell, the picker and the strip ----

/** Animations are skipped when the person turned them off in the system settings. */
@Composable
private fun rememberReducedMotion(): Boolean {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    return remember { android.provider.Settings.Global.getFloat(ctx.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
}

/** Things the screens remember between redraws: the rack order a person chose, and the discs that already fell. */
private object GameFx {
    val orders = HashMap<String, List<String>>()
    val dropSeen = HashMap<String, Int>()
}

private enum class Chip { MINE, WAIT, WON, DONE }

private fun chipKind(g: Game) = when {
    g.mine && !g.finished -> Chip.MINE
    g.status == "won" -> Chip.WON
    g.finished -> Chip.DONE
    g.status == "waiting" || g.status == "offered" -> Chip.WAIT
    else -> Chip.DONE
}

/** The turn as a coloured state: green is yours, amber is waiting, calm otherwise. */
@Composable
private fun TurnChip(g: Game, modifier: Modifier = Modifier, small: Boolean = false) {
    val cs = MaterialTheme.colorScheme
    val kind = chipKind(g)
    val (bg, fg, dot) = when (kind) {
        Chip.MINE -> Triple(cs.primary, cs.onPrimary, cs.onPrimary)
        Chip.WAIT -> Triple(cs.tertiaryContainer, cs.onTertiaryContainer, Amber)
        Chip.WON -> Triple(cs.primaryContainer, cs.onPrimaryContainer, cs.primary)
        Chip.DONE -> Triple(cs.surfaceContainerHigh, cs.onSurface, cs.outline)
    }
    Row(
        modifier.clip(RoundedCornerShape(99.dp)).background(bg).padding(horizontal = if (small) 10.dp else 14.dp, vertical = if (small) 3.dp else 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Box(Modifier.size(9.dp).clip(CircleShape).background(dot))
        RawText(status(g), color = fg, fontWeight = FontWeight.SemiBold, fontSize = if (small) 12.sp else 14.sp, lineHeight = if (small) 15.sp else 18.sp, maxLines = 2)
    }
}

private val RPS_PATHS = mapOf(
    "r" to listOf("M5 14c0-4 2-8 7-8s7 3 7 7-2 6-7 6-7-1-7-5z", "M9 10c1-1 2-1 3 0M13 9c1-1 2-1 3 1"),
    "p" to listOf("M7 3h7l4 4v14H7z", "M14 3v4h4M10 12h5M10 16h5"),
    "s" to listOf("M3 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0M15 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0", "M8 16 18 4M16 16 6 4"),
)
private val rpsPaths: Map<String, List<Path>> by lazy { RPS_PATHS.mapValues { e -> e.value.map { PathParser().parsePathString(it).toPath() } } }

/** The drawn hand of rock, paper or scissors (24 x 24 outline, like the PC client's). */
@Composable
private fun RpsIcon(c: String, size: androidx.compose.ui.unit.Dp, color: Color) {
    val paths = rpsPaths[c] ?: return
    Canvas(Modifier.size(size)) {
        scale(this.size.minDimension / 24f, Offset.Zero) {
            paths.forEach { drawPath(it, color, style = Stroke(1.8f, cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round)) }
        }
    }
}

/** A small icon for each game on a soft tile. */
@Composable
private fun GameIcon(game: String, size: androidx.compose.ui.unit.Dp = 44.dp) {
    val cs = MaterialTheme.colorScheme
    Box(Modifier.size(size).clip(RoundedCornerShape(12.dp)).background(cs.surface), contentAlignment = Alignment.Center) {
        val ink = cs.primary
        val inner = Modifier.size(size * 0.62f)
        when (game) {
            "chess" -> Canvas(inner) { scale(this.size.minDimension / 45f, Offset.Zero) { drawPath(piecePaths.getValue('p'), ink) } }
            "four" -> Canvas(inner) {
                val r = this.size.minDimension / 4.2f
                listOf(0.25f to 0.25f, 0.75f to 0.25f, 0.25f to 0.75f, 0.75f to 0.75f).forEachIndexed { i, (x, y) ->
                    drawCircle(ink, r, Offset(this.size.width * x, this.size.height * y), alpha = if (i == 1 || i == 2) 0.4f else 1f)
                }
            }
            "backgammon" -> Canvas(inner) {
                val w = this.size.width; val h = this.size.height
                val p = Path().apply { moveTo(0f, h); lineTo(w * .25f, 0f); lineTo(w * .5f, h); moveTo(w * .5f, h); lineTo(w * .75f, 0f); lineTo(w, h) }
                drawPath(p, ink, style = Stroke(w * 0.09f, cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round))
            }
            "rps" -> RpsIcon("s", size * 0.7f, ink)
            else -> RawText("A", color = ink, fontWeight = FontWeight.Bold, fontSize = (size.value * 0.5f).sp)
        }
    }
}

/** One player: avatar, name and score; lit when it is that player's turn. */
@Composable
private fun PlayerSide(name: String, key: String, score: Int?, on: Boolean, me: Boolean, modifier: Modifier) {
    val cs = MaterialTheme.colorScheme
    val border by androidx.compose.animation.animateColorAsState(if (on) cs.primary else Color.Transparent, label = "side")
    val rtl = !me
    Row(
        modifier.clip(RoundedCornerShape(99.dp)).background(if (on) cs.primaryContainer else cs.surfaceContainer).border(2.dp, border, RoundedCornerShape(99.dp)).padding(4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (me) Box(Modifier.size(32.dp).clip(CircleShape).background(cs.primary), contentAlignment = Alignment.Center) { RawText(initials(name), color = cs.onPrimary, fontWeight = FontWeight.SemiBold, fontSize = 13.sp) }
        else Avatar(name, key, 32.dp)
        val nameText: @Composable (Modifier) -> Unit = { m -> RawText(name, m, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, textAlign = if (rtl) TextAlign.End else TextAlign.Start) }
        val scoreText: @Composable () -> Unit = { if (score != null) RawText("$score", fontWeight = FontWeight.Bold, fontSize = 22.sp, modifier = Modifier.padding(horizontal = 6.dp)) }
        if (me) { nameText(Modifier.weight(1f)); scoreText() } else { scoreText(); nameText(Modifier.weight(1f)) }
    }
}

private fun scores(g: Game): Pair<Int, Int>? = when (g.game) {
    "words" -> g.board.optJSONArray("score")?.let { it.getInt(0) to it.getInt(1) }
    "rps" -> if (g.board.has("mine")) g.board.getInt("mine") to g.board.getInt("theirs") else null
    else -> null
}

/** Both players with the score, and whose turn it is as a chip. */
@Composable
private fun Versus(g: Game, can: Boolean) {
    val who = Node.label(g.peer)
    val sc = scores(g)
    val waiting = !g.finished && !can && (g.status == "waiting" || g.status == "offered")
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            PlayerSide(tr("You"), "me", sc?.first, can && !g.finished, true, Modifier.weight(1f))
            RawText("vs", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            PlayerSide(who, g.peer, sc?.second, waiting, false, Modifier.weight(1f))
        }
        TurnChip(g)
    }
}

/** The games with this contact, above the messages: running ones first. */
@Composable
fun GameStrip(peer: String, onOpen: (String) -> Unit) {
    val all by Games.games.collectAsState()
    val games = all.filter { it.peer == peer }.sortedBy { it.finished }
    if (games.isEmpty()) return
    Column(
        Modifier.fillMaxWidth().heightIn(max = 150.dp).verticalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        games.forEach { g ->
            val mine = g.mine && !g.finished
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp))
                    .background(if (mine) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer)
                    .clickable { onOpen(g.id) }.padding(start = 8.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                GameIcon(g.game, 40.dp)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(g.name, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                    TurnChip(g, small = true)
                }
                TextButton(onClick = { onOpen(g.id) }, Modifier.heightIn(min = 48.dp)) { Text("Open", fontWeight = if (mine) FontWeight.Bold else FontWeight.Normal) }
                if (g.finished) IconButton(onClick = { Games.call("remove", g.peer, id = g.id) }) { Icon(Icons.Default.Close, "Remove from the list") }
            }
        }
    }
}

private val RPS = listOf("r" to "Rock", "p" to "Paper", "s" to "Scissors")
private fun rpsName(c: String) = tr(RPS.firstOrNull { it.first == c }?.second ?: "")

/** Three big cards, one hand drawn on each. */
@Composable
private fun RpsChoices(onPick: (String) -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        RPS.forEach { (c, name) ->
            Column(
                Modifier.weight(1f).heightIn(min = 112.dp).clip(RoundedCornerShape(18.dp)).background(MaterialTheme.colorScheme.surfaceContainer)
                    .clickable { onPick(c) }.semantics { contentDescription = tr(name) }.padding(vertical = 14.dp),
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
            ) {
                RpsIcon(c, 44.dp, MaterialTheme.colorScheme.primary)
                Text(name, fontWeight = FontWeight.SemiBold)
            }
        }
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
        shape = RoundedCornerShape(24.dp),
        title = { Text(tr("Play with {0}", Node.label(peer))) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                catalog.filter { only == null || it.game == only }.forEach { kind ->
                    Column(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                            GameIcon(kind.game)
                            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(kind.name, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.titleMedium)
                                Text(kind.rules, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (kind.choices != null) {
                            Text(
                                if (kind.choices.isEmpty()) "No word list is installed yet. Put a list for a language in the words folder of the app's files (for example da.txt, one word per line)."
                                else "Choose the language of the words.",
                            )
                            kind.choices.forEach { (key, name) -> Button(onClick = { start(kind, key) }, Modifier.fillMaxWidth().heightIn(min = 52.dp), shape = RoundedCornerShape(14.dp)) { RawText(name) } }
                            Text("Word lists: Danish from Stavekontrolden (Mozilla Public License 1.1, modified), English from SCOWL (Copyright 2000-2026 Kevin Atkinson). The full licence texts are in the third-party/wordlists folder of the source code.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        } else if (kind.firstChoice) {
                            Text("Choose your first one. It stays hidden until they have chosen.", style = MaterialTheme.typography.bodySmall)
                            RpsChoices { start(kind, it) }
                        } else Button(onClick = { start(kind, "") }, Modifier.heightIn(min = 48.dp), shape = RoundedCornerShape(14.dp)) { Text("Challenge") }
                    }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Close") } },
    )
}

/** The fall of a disc: gravity, then two small bounces. */
private val BounceEasing = androidx.compose.animation.core.Easing { x ->
    val n = 7.5625f; val d = 2.75f
    when {
        x < 1f / d -> n * x * x
        x < 2f / d -> { val t = x - 1.5f / d; n * t * t + 0.75f }
        x < 2.5f / d -> { val t = x - 2.25f / d; n * t * t + 0.9375f }
        else -> { val t = x - 2.625f / d; n * t * t + 0.984375f }
    }
}

@Composable
private fun Disc(kind: Char, modifier: Modifier, ring: Boolean = false, win: Boolean = false, fall: Int = 0, label: String) {
    val cs = MaterialTheme.colorScheme
    val still = rememberReducedMotion()
    val progress = remember { androidx.compose.animation.core.Animatable(if (fall > 0 && !still) 0f else 1f) }
    androidx.compose.runtime.LaunchedEffect(fall) { if (fall > 0 && !still) progress.animateTo(1f, androidx.compose.animation.core.tween(150 + 90 * fall, easing = BounceEasing)) }
    val base = when (kind) { 'm' -> cs.primary; 't' -> cs.onSurface; else -> cs.background }
    val brush = if (kind == 'm' || kind == 't') Brush.radialGradient(listOf(lerp(base, Color.White, 0.45f), base, lerp(base, Color.Black, 0.25f)), Offset(0.35f, 0.3f) * 60f, 90f) else Brush.linearGradient(listOf(cs.background, cs.background))
    Box(
        modifier.aspectRatio(1f)
            .graphicsLayer { translationY = -(1f - progress.value) * fall * size.height * 1.1f }
            .then(if (kind == '.') Modifier else Modifier.shadow(3.dp, CircleShape))
            .clip(CircleShape).background(brush)
            .then(if (win) Modifier.border(4.dp, if (kind == 'm') cs.primaryContainer else cs.background, CircleShape) else Modifier)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        if (ring) Box(Modifier.fillMaxSize(0.62f).border(3.dp, if (kind == 'm') cs.onPrimary else cs.background, CircleShape))
    }
}

@Composable
private fun FourBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val cs = MaterialTheme.colorScheme
    val who = Node.label(g.peer)
    val cells = board.getString("cells")
    val open = board.getJSONArray("open").let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() }
    val line = board.optJSONArray("line")?.let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() } ?: emptySet()
    val last = if (board.isNull("last")) -1 else board.getInt("last")
    val key = g.peer + g.id
    val fresh = last >= 0 && GameFx.dropSeen[key] != last
    GameFx.dropSeen[key] = last
    Column(Modifier.widthIn(max = 440.dp).fillMaxWidth().padding(horizontal = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        // The tap target: an arrow over every column that takes a disc.
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            for (c in 0 until 7) Box(Modifier.weight(1f).height(22.dp), contentAlignment = Alignment.Center) {
                if (can && c in open) Icon(Icons.Default.ArrowDropDown, null, Modifier.size(40.dp).requiredHeight(40.dp), tint = cs.primary.copy(alpha = 0.8f))
            }
        }
        Row(
            Modifier.fillMaxWidth().shadow(3.dp, RoundedCornerShape(18.dp)).background(lerp(cs.surfaceContainer, cs.primary, 0.22f), RoundedCornerShape(18.dp)).padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            for (c in 0 until 7) {
                val free = (0 until 6).count { cells[it * 7 + c] == '.' }
                val label = tr("Column {0}, {1} free", c + 1, free)
                Column(
                    Modifier.weight(1f).clickable(enabled = can && c in open) { move(c.toString()) }
                        .semantics { contentDescription = label; role = androidx.compose.ui.semantics.Role.Button }.padding(2.dp),
                    verticalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    for (r in 0 until 6) {
                        val i = r * 7 + c
                        val v = cells[i]
                        val cell = tr("Row {0}, column {1}", r + 1, c + 1) + ": " + (if (v == 'm') tr("you") else if (v == 't') who else tr("empty"))
                        Disc(v, Modifier.fillMaxWidth(), ring = i == last, win = i in line, fall = if (i == last && fresh) r + 1 else 0, label = cell)
                    }
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(14.dp).clip(CircleShape).background(cs.primary))
            Text("You", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
            Box(Modifier.size(14.dp).clip(CircleShape).background(cs.onSurface))
            RawText(who, style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
        }
    }
}

@Composable
private fun RpsBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val who = Node.label(g.peer)
    val cs = MaterialTheme.colorScheme
    val rounds = board.getJSONArray("rounds")
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (i in 0 until rounds.length()) {
            val r = rounds.getJSONObject(i)
            val won = r.getInt("won")
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(cs.surfaceContainer).padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                RpsIcon(r.getString("mine"), 26.dp, cs.onSurface)
                RawText(tr("You: {0}, {1}: {2}", rpsName(r.getString("mine")), who, rpsName(r.getString("theirs"))), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                RpsIcon(r.getString("theirs"), 26.dp, cs.onSurface)
                RawText(tr(if (won > 0) "your round" else if (won < 0) "their round" else "a draw"), fontWeight = FontWeight.SemiBold, color = if (won > 0) cs.primary else cs.onSurface)
            }
        }
        if (!board.isNull("chosen") && !g.finished) RawText(tr("Your choice: {0}", rpsName(board.getString("chosen"))), Modifier.fillMaxWidth(), textAlign = TextAlign.Center, color = cs.onSurfaceVariant)
        if (can) {
            Text("Choose. The other side cannot see it before choosing too.", Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, color = cs.onSurfaceVariant)
            RpsChoices(move)
        }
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

/** Zoom and pan of a board, readable by whoever needs the screen position of a square. */
private class ZoomState {
    var zoom by mutableFloatStateOf(1f)
    var pan by mutableStateOf(Offset.Zero)
}

/** Pinch or double-tap to zoom a board and drag to move it; taps on the content still land where they are made. */
@Composable
private fun ZoomBox(modifier: Modifier, state: ZoomState = remember { ZoomState() }, content: @Composable () -> Unit) {
    var zoom by state::zoom
    var pan by state::pan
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
    val shape = RoundedCornerShape(14.dp)
    if (primary) Button(onClick, m, enabled = enabled, contentPadding = pad, shape = shape) { Text(label, maxLines = 1, fontWeight = FontWeight.Bold) }
    else OutlinedButton(onClick, m, enabled = enabled, contentPadding = pad, shape = shape) { Text(label, maxLines = 1, fontSize = 13.sp) }
}

// The word tile game: what is picked but not yet sent (the shared rules answer "preview"), and a tile being dragged.
private class WordsUi(key: String) {
    var sel by mutableStateOf<Int?>(null)
    var letter by mutableStateOf<String?>(null)
    var pendingPos by mutableStateOf<Int?>(null)
    var parts by mutableStateOf<List<String>>(emptyList())
    var pre by mutableStateOf<JSONObject?>(null)
    var swapping by mutableStateOf(false)
    var swap by mutableStateOf<List<Int>>(emptyList())
    var order by mutableStateOf(GameFx.orders[key] ?: emptyList())

    // Dragging: where the finger is (root coordinates), which tile, from where, and what it would land on.
    var dragging by mutableStateOf(false)
    var pointer by mutableStateOf(Offset.Zero)
    var dragTile by mutableStateOf("")
    var dragValue by mutableStateOf("")
    var fromSlot by mutableStateOf<Int?>(null)
    var fromPos by mutableStateOf<Int?>(null)
    var hoverPos by mutableStateOf<Int?>(null)
    var hoverSlot by mutableStateOf<Int?>(null)
    val zoom = ZoomState()
    var boardRect = androidx.compose.ui.geometry.Rect.Zero
    var rackRect = androidx.compose.ui.geometry.Rect.Zero
    val slotRects = HashMap<Int, androidx.compose.ui.geometry.Rect>()

    fun preview(g: Game, next: List<String>, onError: (String?) -> Unit) {
        val error = if (next.isEmpty()) null else Games.call("preview", g.peer, id = g.id, choice = GameBoards.join(next))
        val board = Games.preview
        if (next.isNotEmpty() && board == null) { onError(error); return }
        onError(null)
        parts = next; pre = if (next.isEmpty()) null else board; sel = null; letter = null; pendingPos = null
    }
}

@Composable
private fun WordColors() = if (isSystemInDarkTheme())
    listOf(Color(0xFFE3EBE7), Color(0xFF7F948B), Color(0xFF0F1513), Color(0xFF1F2B27), Color(0xFF2C3B35))
else listOf(Color(0xFFFBFCFB), Color(0xFFAEBCB5), Color(0xFF14201B), Color(0xFFE6EDE9), Color(0xFFC9D5CF))

@Composable
private fun WordsBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val key = g.peer + g.id
    val ui = remember(g.peer, g.id, board.toString()) { WordsUi(key) }
    val cs = MaterialTheme.colorScheme
    val (tileBg, tileEdge, tileInk, squareBg, gridLine) = WordColors()
    val still = rememberReducedMotion()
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
    val shown = GameBoards.rackArrange(ui.order, left)
    if (shown != ui.order) { ui.order = shown; GameFx.orders[key] = shown }
    val placed = GameBoards.wordsPlaced(b, ui.parts.isNotEmpty())
    val lastCells = if (ui.parts.isEmpty()) board.optJSONObject("last")?.optJSONArray("cells")?.let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() } ?: emptySet() else emptySet()
    val sel = ui.sel
    val density = androidx.compose.ui.platform.LocalDensity.current
    val lift = with(density) { 54.dp.toPx() }
    var origin by remember { mutableStateOf(Offset.Zero) }

    fun place(pos: Int, idx: Int) {
        val tile = shown.getOrNull(idx) ?: return
        val part = GameBoards.wordsPart(pos, size, tile, ui.letter)
        if (part == null) { ui.sel = idx; ui.pendingPos = pos; return }
        ui.letter = null
        ui.preview(g, ui.parts + part, error)
    }
    fun tap(pos: Int) {
        if (pos in placed) { ui.preview(g, GameBoards.wordsWithout(ui.parts, pos, size), error); return }
        place(pos, sel ?: return)
    }
    fun setOrder(next: List<String>) { ui.order = next; GameFx.orders[key] = next; ui.sel = null }

    // Where a dragged tile would land: a square (centre of the lifted tile) or a rack slot (finger or tile over the rack).
    fun find(p: Offset): Pair<Int?, Int?> {
        val c = Offset(p.x, p.y - lift)
        val r = ui.boardRect
        val pos = GameBoards.squareAt(c.x, c.y, r.left, r.top, r.width, r.height, ui.zoom.zoom, ui.zoom.pan.x, ui.zoom.pan.y, size)
        if (pos != null) return (if ((cells[pos].isEmpty() || pos == ui.fromPos)) pos else null) to null
        val rr = ui.rackRect.inflate(with(density) { 14.dp.toPx() })
        if (rr.contains(p) || rr.contains(c)) return null to GameBoards.slotAt((0 until 7).map { (ui.slotRects[it] ?: androidx.compose.ui.geometry.Rect.Zero).center.x }, p.x)
        return null to null
    }
    fun begin(tile: String, valueText: String, slot: Int?, pos: Int?, at: Offset) {
        ui.dragTile = tile; ui.dragValue = valueText; ui.fromSlot = slot; ui.fromPos = pos; ui.pointer = at; ui.dragging = true
        val (p, s) = find(at); ui.hoverPos = p; ui.hoverSlot = s
    }
    fun moveTo(at: Offset) { ui.pointer = at; val (p, s) = find(at); if (p != ui.hoverPos) ui.hoverPos = p; if (s != ui.hoverSlot) ui.hoverSlot = s }
    fun finish(cancelled: Boolean) {
        val p = ui.hoverPos; val s = ui.hoverSlot; val slot = ui.fromSlot; val from = ui.fromPos
        ui.dragging = false; ui.hoverPos = null; ui.hoverSlot = null; ui.fromSlot = null; ui.fromPos = null
        if (cancelled) return
        if (slot != null) {
            if (p != null) place(p, slot)
            else if (s != null) setOrder(GameBoards.rackReorder(shown, slot, minOf(s, shown.size - 1)))
        } else if (from != null) {
            if (p != null) GameBoards.wordsMovePart(ui.parts, from, p, size)?.let { ui.preview(g, it, error) }
            else if (s != null) ui.preview(g, GameBoards.wordsWithout(ui.parts, from, size), error)
        }
    }

    Box(Modifier.fillMaxWidth().onGloballyPositioned { origin = it.positionInRoot() }) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    ZoomBox(Modifier.padding(horizontal = 8.dp).fillMaxWidth().aspectRatio(1f).shadow(3.dp, RoundedCornerShape(12.dp)).clip(RoundedCornerShape(12.dp)).background(gridLine)
        .onGloballyPositioned { ui.boardRect = it.boundsInRoot() }.semantics { contentDescription = tr("Tilewords board") }, ui.zoom) {
    Column(Modifier.fillMaxSize().padding(1.dp), verticalArrangement = Arrangement.spacedBy(1.dp)) {
        for (r in 0 until size) Row(Modifier.fillMaxWidth().weight(1f), horizontalArrangement = Arrangement.spacedBy(1.dp)) {
            for (c in 0 until size) {
                val pos = r * size + c
                val v = cells[pos]
                val prem = premium[pos]
                val label = GameBoards.wordsPremium(prem)
                val blank = GameBoards.wordsIsBlank(v)
                val isNew = pos in placed
                val bg = when {
                    v.isNotEmpty() -> tileBg
                    label == "2L" -> androidx.compose.ui.graphics.lerp(squareBg, cs.primary, 0.22f)
                    label == "3L" -> androidx.compose.ui.graphics.lerp(squareBg, cs.primary, 0.6f)
                    label == "2W" -> androidx.compose.ui.graphics.lerp(squareBg, cs.onSurface, 0.2f)
                    label == "3W" -> androidx.compose.ui.graphics.lerp(squareBg, cs.onSurface, 0.58f)
                    else -> squareBg
                }
                val ink = when {
                    v.isNotEmpty() -> tileInk
                    label == "2L" -> cs.primary
                    label == "3L" -> cs.onPrimary
                    label == "2W" -> cs.onSurface
                    label == "3W" -> cs.background
                    else -> cs.onSurfaceVariant
                }
                val hover = ui.hoverPos == pos && ui.dragging
                val where = tr("Row {0}, column {1}", r + 1, c + 1)
                val what = when {
                    v.isNotEmpty() -> tr("letter {0}, {1} points", v.uppercase(), if (blank) 0 else value(v.uppercase())) + (if (isNew) ", " + tr("not sent yet") else if (pos in lastCells) ", " + tr("last move") else "")
                    pos == size * size / 2 -> tr("start square")
                    label != null -> tr(when (label) { "2W" -> "double word"; "3W" -> "triple word"; "2L" -> "double letter"; else -> "triple letter" })
                    else -> tr("empty")
                }
                val dragSource = ui.dragging && ui.fromPos == pos
                val dragMod = if (mine && isNew) Modifier.pointerInput(pos, ui.parts) {
                    detectDragGestures(
                        onDragStart = { _ -> begin(v.uppercase(), if (blank) "" else value(v.uppercase()), null, pos, cellCentre(pos, size, ui.boardRect, ui.zoom)) },
                        onDrag = { change, amount -> change.consume(); moveTo(ui.pointer + amount * ui.zoom.zoom) },
                        onDragEnd = { finish(false) }, onDragCancel = { finish(true) },
                    )
                } else Modifier
                Box(
                    Modifier.weight(1f).fillMaxHeight().graphicsLayer { alpha = if (dragSource) 0.25f else 1f }
                        .then(if (isNew) Modifier.shadow(4.dp, RoundedCornerShape(3.dp)) else Modifier)
                        .background(if (hover) cs.primaryContainer else bg, if (v.isNotEmpty()) RoundedCornerShape(3.dp) else RoundedCornerShape(0.dp))
                        .then(if (v.isNotEmpty() && !isNew) Modifier.drawBehind { drawRect(tileEdge, Offset(0f, this.size.height - 3.dp.toPx()), androidx.compose.ui.geometry.Size(this.size.width, 3.dp.toPx())) } else Modifier)
                        .then(if (isNew) Modifier.drawBehind { drawRoundRect(cs.primary, style = Stroke(2.dp.toPx(), pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(9f, 6f))), cornerRadius = androidx.compose.ui.geometry.CornerRadius(3.dp.toPx())) } else if (pos in lastCells) Modifier.border(2.dp, cs.primary, RoundedCornerShape(3.dp)) else Modifier)
                        .then(if (hover) Modifier.border(3.dp, cs.primary) else Modifier)
                        .clickable(enabled = mine && (v.isEmpty() || isNew)) { tap(pos) }
                        .then(dragMod)
                        .semantics { contentDescription = "$where, $what" },
                    contentAlignment = Alignment.Center,
                ) {
                    if (v.isNotEmpty()) {
                        RawText(v.uppercase(), fontSize = 19.sp, fontWeight = FontWeight.Bold, color = if (blank) cs.primary else ink)
                        if (!blank) RawText(value(v.uppercase()), fontSize = 9.sp, color = ink, modifier = Modifier.align(Alignment.BottomEnd).padding(end = 1.dp))
                    } else if (pos == size * size / 2) RawText("★", fontSize = 18.sp, color = cs.primary)
                    else if (label != null) RawText(label, fontSize = 10.sp, fontWeight = FontWeight.Bold, color = ink)
                }
            }
        }
    }
    }
    RawText(tr("Bags: {0} / {1}", board.getJSONArray("bag").getInt(0), board.getJSONArray("bag").getInt(1)), style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
    val lp = board.optJSONObject("last")
    if (lp != null && ui.parts.isEmpty()) {
        val name = if (lp.getBoolean("mine")) tr("You") else who
        val text = when (lp.getString("kind")) {
            "play" -> tr("{0} played {1} for {2} points.", name, lp.getJSONArray("words").let { a -> (0 until a.length()).joinToString(", ") { a.getJSONArray(it).getString(0) } }, lp.getInt("points"))
            "swap" -> tr("{0} swapped {1} tiles.", name, lp.getInt("count"))
            else -> tr("{0} passed.", name)
        }
        RawText(text, style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
    }
    if (board.optBoolean("mismatch")) Text("Your word list is not the same as your friend's, so you cannot play this game. Both of you need the same list.", color = cs.error)
    if (board.optBoolean("waiting_tiles")) Text("Your tiles come after the first move.", style = MaterialTheme.typography.bodySmall)
    if (board.optBoolean("ending") && !g.finished) Text("The game is over. The tiles are being counted.")
    if (g.finished && board.has("left")) board.getJSONArray("left").let { RawText(tr("Tiles left over: you {0} points, {1} {2} points.", it.getInt(0), who, it.getInt(1))) }
    if (board.optBoolean("accept")) Button(onClick = { move("accept") }, Modifier.heightIn(min = 52.dp), shape = RoundedCornerShape(14.dp)) { Text("Accept") }
    if (mine) {
        var confirmPass by remember { mutableStateOf(false) }
        val swapping = ui.swapping
        val blankPicked = !swapping && sel != null && shown.getOrNull(sel) == "?"
        val ok = b.optBoolean("valid")
        val words = b.optJSONArray("words")
        // Preview line and Shuffle, then the rack: right under the board.
        Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp).heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val line = when {
                swapping -> tr("Tap the tiles to swap. They go back into your bag and you draw new ones.")
                ui.parts.isNotEmpty() -> if (ok) tr("{0} = {1} points", (0 until (words?.length() ?: 0)).joinToString(" + ") { words!!.getJSONObject(it).let { w -> w.getString("word") + " " + w.getInt("points") } }, b.getInt("points")) else b.optString("problem", "")
                else -> tr(GameBoards.wordsHint(blankPicked, ui.letter, sel != null)) + if (board.optBoolean("can_swap")) "" else " " + tr("Too few tiles are left in your bag to swap")
            }
            RawText(line, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, fontWeight = if (ui.parts.isNotEmpty() && ok) FontWeight.SemiBold else FontWeight.Normal,
                color = if (ui.parts.isNotEmpty() && !ok) cs.error else if (ui.parts.isNotEmpty()) cs.onSurface else cs.onSurfaceVariant)
            if (!swapping && shown.size > 1) OutlinedButton(onClick = { setOrder(shown.shuffled()) }, Modifier.heightIn(min = 48.dp), shape = RoundedCornerShape(12.dp)) { Text("Shuffle", fontSize = 13.sp) }
        }
        if (blankPicked) {
            val letters = values.keys().asSequence().toList()
            Column(Modifier.padding(horizontal = 6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                letters.chunked(9).forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterHorizontally), modifier = Modifier.fillMaxWidth()) {
                        row.forEach { l ->
                            val on = ui.letter == l
                            Box(
                                Modifier.size(40.dp).clip(RoundedCornerShape(8.dp)).background(if (on) cs.primary else cs.surfaceContainerHigh)
                                    .clickable { ui.letter = l; ui.pendingPos?.let { p -> place(p, sel ?: 0) } },
                                contentAlignment = Alignment.Center,
                            ) { RawText(l, fontWeight = FontWeight.Bold, color = if (on) cs.onPrimary else cs.onSurface) }
                        }
                    }
                }
            }
        }
        Row(
            Modifier.padding(horizontal = 8.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(lerp(cs.surfaceContainer, cs.primary, 0.14f)).padding(8.dp)
                .onGloballyPositioned { ui.rackRect = it.boundsInRoot() }.semantics { contentDescription = tr("Your tiles") },
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            for (i in 0 until maxOf(7, shown.size)) {
                val tile = shown.getOrNull(i)
                val litSlot = ui.dragging && ui.hoverSlot == i
                Box(
                    Modifier.weight(1f).aspectRatio(0.9f).clip(RoundedCornerShape(9.dp))
                        .background(if (litSlot) cs.primaryContainer else cs.primary.copy(alpha = 0.10f))
                        .then(if (litSlot) Modifier.border(3.dp, cs.primary, RoundedCornerShape(9.dp)) else Modifier)
                        .onGloballyPositioned { ui.slotRects[i] = it.boundsInRoot() },
                ) {
                    if (tile == null) return@Box
                    val on = if (swapping) i in ui.swap else sel == i
                    val v = if (tile == "?") "" else value(tile)
                    val dragSource = ui.dragging && ui.fromSlot == i
                    val dm = if (!swapping) Modifier.pointerInput(i, tile, ui.parts) {
                        detectDragGestures(
                            onDragStart = { off -> begin(tile, v, i, null, (ui.slotRects[i]?.topLeft ?: Offset.Zero) + off) },
                            onDrag = { change, amount -> change.consume(); moveTo(ui.pointer + amount) },
                            onDragEnd = { finish(false) }, onDragCancel = { finish(true) },
                        )
                    } else Modifier
                    val rise by androidx.compose.animation.core.animateDpAsState(if (on && !swapping) (-5).dp else 0.dp, androidx.compose.animation.core.tween(if (still) 0 else 150), label = "rise")
                    Box(
                        Modifier.fillMaxSize().offset(y = rise).graphicsLayer { alpha = if (dragSource) 0.25f else 1f }
                            .shadow(4.dp, RoundedCornerShape(9.dp)).clip(RoundedCornerShape(9.dp)).background(tileBg)
                            .drawBehind { drawRect(tileEdge, Offset(0f, this.size.height - 3.dp.toPx()), androidx.compose.ui.geometry.Size(this.size.width, 3.dp.toPx())) }
                            .then(if (on) Modifier.border(3.dp, cs.primary, RoundedCornerShape(9.dp)) else Modifier)
                            .clickable {
                                if (swapping) ui.swap = if (i in ui.swap) ui.swap - i else ui.swap + i
                                else { ui.sel = if (sel == i) null else i; ui.letter = null; ui.pendingPos = null }
                            }
                            .then(dm)
                            .semantics { contentDescription = if (tile == "?") tr("Blank tile") else tr("Tile {0}, {1} points", tile, v); selected = on },
                        contentAlignment = Alignment.Center,
                    ) {
                        if (tile != "?") {
                            RawText(tile, fontSize = 30.sp, fontWeight = FontWeight.Bold, color = tileInk)
                            RawText(v, fontSize = 11.sp, color = tileInk, modifier = Modifier.align(Alignment.BottomEnd).padding(end = 4.dp, bottom = 3.dp))
                        }
                    }
                }
            }
        }
        if (swapping) ActionRow {
            Action("Cancel", Modifier.weight(2f)) { ui.swapping = false; ui.swap = emptyList() }
            Action(tr("Swap {0} tiles", ui.swap.size), Modifier.weight(3f), primary = true, enabled = ui.swap.isNotEmpty()) { move(GameBoards.wordsSwap(shown, ui.swap)) }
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
    }
    // The lifted tile, above the finger so it stays visible; over a square it snaps to it.
    if (ui.dragging) {
        val r = ui.boardRect
        val snap = ui.hoverPos
        val cell = cellHalf(r, size, ui.zoom) * 2f
        val slot = ui.slotRects[0]
        val w = if (snap != null) cell else slot?.width ?: cell
        val h = if (snap != null) cell else slot?.height ?: cell
        val centre = if (snap != null) cellCentre(snap, size, r, ui.zoom) else Offset(ui.pointer.x, ui.pointer.y - lift)
        Box(
            Modifier.offset { androidx.compose.ui.unit.IntOffset((centre.x - origin.x - w / 2).toInt(), (centre.y - origin.y - h / 2).toInt()) }
                .size(with(density) { w.toDp() }, with(density) { h.toDp() })
                .shadow(12.dp, RoundedCornerShape(9.dp)).clip(RoundedCornerShape(9.dp)).background(tileBg).border(2.dp, cs.primary, RoundedCornerShape(9.dp)),
            contentAlignment = Alignment.Center,
        ) {
            if (ui.dragTile != "?") {
                RawText(ui.dragTile, fontSize = with(density) { (h * 0.5f).toSp() }, fontWeight = FontWeight.Bold, color = tileInk)
                RawText(ui.dragValue, fontSize = 11.sp, color = tileInk, modifier = Modifier.align(Alignment.BottomEnd).padding(end = 3.dp, bottom = 2.dp))
            }
        }
    }
    }
}

/** Half the width of one square on screen (zoom included). */
private fun cellHalf(r: androidx.compose.ui.geometry.Rect, n: Int, zoom: ZoomState) = r.width / n * zoom.zoom / 2f

/** Where the centre of a square is on screen (root coordinates), zoom and pan included. */
private fun cellCentre(pos: Int, n: Int, r: androidx.compose.ui.geometry.Rect, zoom: ZoomState): Offset {
    val w = r.width / n; val h = r.height / n
    return Offset(r.left + zoom.pan.x + ((pos % n) + 0.5f) * w * zoom.zoom, r.top + zoom.pan.y + ((pos / n) + 0.5f) * h * zoom.zoom)
}

/** One game: a screen of its own with a top bar, both players, the board and the actions. */
@Composable
fun GameDialog(peer: String, id: String, onDone: () -> Unit, onAgain: (String) -> Unit) {
    val all by Games.games.collectAsState()
    val g = all.firstOrNull { it.peer == peer && it.id == id } ?: return
    var error by remember(id) { mutableStateOf<String?>(null) }
    var sure by remember(id) { mutableStateOf(false) }
    val act = { op: String, choice: String -> error = Games.call(op, peer, id = id, choice = choice) }
    val can = g.mine
    var info by remember(id) { mutableStateOf(false) }
    var menu by remember(id) { mutableStateOf(false) }
    val cs = MaterialTheme.colorScheme
    Dialog(onDismissRequest = onDone, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = cs.background) {
            Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth().padding(start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = onDone) { Icon(Icons.Default.Close, "Close") }
                    Column(Modifier.weight(1f)) {
                        Text(g.name, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.titleMedium, maxLines = 1)
                        RawText(tr("with {0}", Node.label(g.peer)), style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant, maxLines = 1)
                    }
                    IconButton(onClick = { info = !info }) { Icon(Icons.Default.Info, "How to play") }
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, "More") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            if (!g.finished && g.status != "invited" && g.status != "offered") DropdownMenuItem(text = { Text("Give up", color = cs.error) }, onClick = { menu = false; sure = true })
                            if (g.status == "offered") DropdownMenuItem(text = { Text("Take it back") }, onClick = { menu = false; act("resign", "") })
                            if (g.sendAgain && g.status != "elsewhere") DropdownMenuItem(text = { Text("Send again") }, onClick = { menu = false; act("again", "") })
                            DropdownMenuItem(text = { Text("How to play") }, onClick = { menu = false; info = true })
                        }
                    }
                }
                Versus(g, can)
                if (info) Text(g.rules, Modifier.padding(horizontal = 8.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(cs.primaryContainer).padding(12.dp), style = MaterialTheme.typography.bodyMedium, color = cs.onPrimaryContainer)
                val scroll = g.game == "four" || g.game == "rps"
                Column(
                    Modifier.weight(1f).fillMaxWidth().then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    when (g.game) {
                        "four" -> FourBoard(g, g.board, can) { act("move", it) }
                        "rps" -> RpsBoard(g, g.board, can) { act("move", it) }
                        "chess" -> ChessBoard(g, g.board, can, { act("move", it) }) { error = it }
                        "backgammon" -> BackgammonBoard(g, g.board, can, { act("move", it) }) { error = it }
                        "words" -> WordsBoard(g, g.board, can, { act("move", it) }) { error = it }
                    }
                    if (g.status == "invited" && g.game == "four") Text("Tap a column to accept and make the first move.", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
                    if (g.status == "invited" && g.game == "chess") Text("Moving a piece accepts the game.", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
                    if (g.sendAgain && !g.finished) Text("No answer for a long time? Send again, in case the message was lost.", Modifier.padding(horizontal = 12.dp), style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
                }
                Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    g.warning?.let { Text(it, color = cs.error) }
                    error?.let { Text(it, color = cs.error) }
                    if (g.status == "invited") Row(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        OutlinedButton(onClick = { act("decline", "") }, Modifier.weight(1f).heightIn(min = 52.dp), shape = RoundedCornerShape(14.dp)) { Text("No thanks") }
                    }
                    if (g.finished) Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(onClick = { onAgain(g.game) }, Modifier.weight(1f).heightIn(min = 52.dp), shape = RoundedCornerShape(14.dp)) { Text("Play again") }
                        OutlinedButton(onClick = { act("remove", ""); onDone() }, Modifier.weight(1f).heightIn(min = 52.dp), shape = RoundedCornerShape(14.dp)) { Text("Remove from the list") }
                    }
                }
            }
        }
    }
    if (sure) AlertDialog(
        onDismissRequest = { sure = false },
        title = { Text("Give up this game?") },
        confirmButton = { TextButton(onClick = { sure = false; act("resign", "") }) { Text("Give up") } },
        dismissButton = { TextButton(onClick = { sure = false }) { Text("Cancel") } },
    )
}
