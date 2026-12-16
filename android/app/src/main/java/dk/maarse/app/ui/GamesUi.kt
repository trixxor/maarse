package dk.maarse.app.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.ui.platform.LocalConfiguration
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
import androidx.compose.ui.layout.layout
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
import androidx.compose.ui.graphics.drawscope.translate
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
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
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
import dk.maarse.app.GameText
import dk.maarse.app.event
import dk.maarse.app.Games
import dk.maarse.app.Node
import dk.maarse.app.tr
import org.json.JSONObject

// The screens of the games; the same texts and steps as the web client's <games> section.

/** What the chat calls the other player: the name, or "Unnamed · b9aa" for a bare address. */
private fun peerName(peer: String) = friendlyName(Node.label(peer))

/** The one line a game message is shown as, in the chat and in the chat list: "You played in Tilewords". */
fun gameEventLine(text: String, mine: Boolean, who: String): String {
    val ev = GameText.event(text) ?: return GameText.display(text)
    val game = tr(ev.game)
    return when (ev.kind) {
        "challenge" -> if (mine) tr("You asked {0} to play {1}", who, game) else tr("{0} asks you to play {1}", who, game)
        "play" -> if (mine) tr("You played in {0}", game) else tr("{0} played in {1}", who, game)
        "decline" -> if (mine) tr("You said no to {0}", game) else tr("{0} said no to {1}", who, game)
        "withdraw" -> if (mine) tr("You took back your offer of {0}", game) else tr("{0} took back the offer of {1}", who, game)
        else -> if (mine) tr("You gave up in {0}", game) else tr("{0} gave up in {1}", who, game)
    }
}

private fun status(g: Game) = g.statusWords(peerName(g.peer)) { text, who -> tr(text, who) }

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
    val rolled = HashMap<String, String>()
    /** Back leaves a sub-mode of the open game (tile swap, promotion choice, blank letter) first; null when there is none. */
    var back: (() -> Unit)? = null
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
    "r" to listOf("M5.500 14V9.500a1.750 1.750 0 0 1 3.500 0a1.750 1.750 0 0 1 3.500 0a1.750 1.750 0 0 1 3.500 0a1.750 1.750 0 0 1 3.500 0V14a6 6 0 0 1-6 6h-2a6 6 0 0 1-6-6z", "M9 9.500v2.500M12.500 9.500v2.500M16 9.500v2.500M7 15.500c1.800 1.200 4.200 1.200 6 0"),
    "p" to listOf("M7 3h7l4 4v14H7z", "M14 3v4h4M10 12h5M10 16h5"),
    "s" to listOf("M3 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0M15 18a3 3 0 1 0 6 0a3 3 0 1 0-6 0", "M8 16 18 4M16 16 6 4"),
)

/** The game icons, 24 x 24 line drawings with one stroke weight (a "!" in front of a path fills it). The web client draws the same. */
private val GAME_ICON_PATHS = mapOf(
    "chess" to listOf("M12 4a2.800 2.800 0 1 0 0 5.600a2.800 2.800 0 1 0 0-5.600z", "M9.500 11.500h5", "M10.500 11.500c0 3-1.600 4-2.500 7.500h8c-.9-3.500-2.500-4.500-2.500-7.500", "M6.500 20h11"),
    "four" to listOf("M3.800 7a3.200 3.200 0 1 0 6.400 0a3.200 3.200 0 1 0-6.400 0", "M13.800 7a3.200 3.200 0 1 0 6.400 0a3.200 3.200 0 1 0-6.400 0", "M3.800 17a3.200 3.200 0 1 0 6.400 0a3.200 3.200 0 1 0-6.400 0", "M13.800 17a3.200 3.200 0 1 0 6.400 0a3.200 3.200 0 1 0-6.400 0",
        "!M7 5.600a1.400 1.400 0 1 0 0 2.800a1.400 1.400 0 1 0 0-2.800z", "!M17 15.600a1.400 1.400 0 1 0 0 2.800a1.400 1.400 0 1 0 0-2.800z"),
    "backgammon" to listOf("M6.500 4h11a2.500 2.500 0 0 1 2.500 2.500v11a2.500 2.500 0 0 1-2.500 2.500h-11A2.500 2.500 0 0 1 4 17.500v-11A2.500 2.500 0 0 1 6.500 4z",
        "!M8.500 7.300a1.200 1.200 0 1 0 0 2.400a1.200 1.200 0 1 0 0-2.400z", "!M15.500 7.300a1.200 1.200 0 1 0 0 2.400a1.200 1.200 0 1 0 0-2.400z", "!M12 10.800a1.200 1.200 0 1 0 0 2.400a1.200 1.200 0 1 0 0-2.400z",
        "!M8.500 14.300a1.200 1.200 0 1 0 0 2.400a1.200 1.200 0 1 0 0-2.400z", "!M15.500 14.300a1.200 1.200 0 1 0 0 2.400a1.200 1.200 0 1 0 0-2.400z"),
    "rps" to RPS_PATHS.getValue("s"),
    "words" to listOf("M6.500 4h11a2.500 2.500 0 0 1 2.500 2.500v11a2.500 2.500 0 0 1-2.500 2.500h-11A2.500 2.500 0 0 1 4 17.500v-11A2.500 2.500 0 0 1 6.500 4z", "M8.500 17l3.500-9.500 3.500 9.500", "M9.800 14h4.400"),
)
private fun parseIcon(d: String) = PathParser().parsePathString(d.removePrefix("!")).toPath() to d.startsWith("!")
private val rpsPaths: Map<String, List<Path>> by lazy { RPS_PATHS.mapValues { e -> e.value.map { PathParser().parsePathString(it).toPath() } } }
private val gameIconPaths: Map<String, List<Pair<Path, Boolean>>> by lazy { GAME_ICON_PATHS.mapValues { e -> e.value.map(::parseIcon) } }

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

/** A line icon for each game on a soft tile. */
@Composable
private fun GameIcon(game: String, size: androidx.compose.ui.unit.Dp = 44.dp) {
    val cs = MaterialTheme.colorScheme
    Box(Modifier.size(size).clip(RoundedCornerShape(12.dp)).background(cs.primaryContainer), contentAlignment = Alignment.Center) {
        val ink = cs.onPrimaryContainer
        val paths = gameIconPaths[game] ?: gameIconPaths.getValue("words")
        Canvas(Modifier.size(size * 0.62f)) {
            scale(this.size.minDimension / 24f, Offset.Zero) {
                paths.forEach { (path, fill) ->
                    if (fill) drawPath(path, ink) else drawPath(path, ink, style = Stroke(1.8f, cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round))
                }
            }
        }
    }
}

/** One player: the app's own avatar, the name and the score; lit when it is that player's turn. */
@Composable
private fun PlayerSide(name: String, avatarTitle: String, key: String, score: Int?, on: Boolean, modifier: Modifier) {
    val cs = MaterialTheme.colorScheme
    val border by androidx.compose.animation.animateColorAsState(if (on) cs.primary else Color.Transparent, label = "side")
    Row(
        modifier.clip(RoundedCornerShape(99.dp)).background(if (on) cs.primaryContainer else cs.surfaceContainer).border(2.dp, border, RoundedCornerShape(99.dp)).padding(4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Avatar(avatarTitle, key, 32.dp)
        // Both sides read the same way: avatar, name (cut with an ellipsis when long), score.
        RawText(name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, fontSize = 13.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        if (score != null) RawText("$score", fontWeight = FontWeight.Bold, fontSize = 22.sp, maxLines = 1, modifier = Modifier.padding(start = 2.dp, end = 8.dp))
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
    val who = peerName(g.peer)
    val me by Node.me.collectAsState()
    val sc = scores(g)
    val waiting = !g.finished && !can && (g.status == "waiting" || g.status == "offered")
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            PlayerSide(if (g.game == "chess") tr(if (g.board.optBoolean("white")) "You · white" else "You · black") else tr("You"), me?.name?.takeIf { it.isNotBlank() } ?: "?", me?.addr ?: "me", sc?.first, can && !g.finished, Modifier.weight(1f))
            RawText("vs", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            PlayerSide(who, avatarTitle(who), g.peer, sc?.second, waiting, Modifier.weight(1f))
        }
        TurnChip(g)
    }
}

/** Running games where it is the person's turn come first, finished ones last. */
private fun orderedGames(all: List<Game>, peer: String) = all.filter { it.peer == peer }.sortedWith(compareByDescending<Game> { it.mine && !it.finished }.thenBy { it.finished })

/** What a game's name says in the one-line strip: "Four in a row · your turn". */
private fun stripEntry(g: Game): String = tr(g.name) + if (g.mine && !g.finished) " · " + tr(if (g.status == "invited") "invited" else "your turn") else ""

/**
 * The games with this contact: one compact line above the messages that opens the list of games.
 * [failed]: the last game message could not be sent; the line says so in red.
 */
@Composable
fun GameStrip(peer: String, failed: Boolean = false, onOpen: (String) -> Unit) {
    val all by Games.games.collectAsState()
    val games = orderedGames(all, peer)
    if (games.isEmpty()) return
    var list by remember { mutableStateOf(false) }
    val cs = MaterialTheme.colorScheme
    val urgent = games.any { it.mine && !it.finished }
    // Two entries when they are short, else one; the rest is counted so the line never cuts a name.
    val entries = games.map { stripEntry(it) }
    val two = entries.size > 1 && entries[0].length + entries[1].length <= 34
    val take = if (two) 2 else 1
    val shown = entries.take(take).joinToString(", ") + if (games.size > take) ", +" + (games.size - take) else ""
    Row(
        Modifier.padding(horizontal = 10.dp, vertical = 6.dp).fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(16.dp))
            .background(if (urgent) cs.primaryContainer else cs.surfaceContainer).clickable { list = true }.padding(start = 8.dp, end = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        GameIcon(games.first().game, 32.dp)
        RawText(tr("Games") + ": " + shown, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, fontWeight = if (urgent) FontWeight.SemiBold else FontWeight.Normal,
            color = if (urgent) cs.onPrimaryContainer else cs.onSurface, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
        if (failed) Icon(Icons.Default.Warning, tr("The last move could not be sent"), tint = cs.error, modifier = Modifier.size(20.dp))
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = if (urgent) cs.onPrimaryContainer else cs.outline)
    }
    if (list) EditSheet(tr("Games with {0}", peerName(peer)), { list = false }) {
        if (failed) Text("The last move could not be sent. Open the game and use Send again.", color = cs.error, style = MaterialTheme.typography.bodyMedium)
        Group {
            games.forEachIndexed { i, g ->
                GroupRow(g.name, status(g), last = i == games.lastIndex, leading = { GameIcon(g.game, 40.dp) }) { list = false; onOpen(g.id) }
            }
        }
        if (games.any { it.finished }) TextButton(onClick = { games.filter { it.finished }.forEach { Games.call("remove", it.peer, id = it.id) }; list = false }, Modifier.heightIn(min = 48.dp)) { Text("Remove finished games") }
    }
}

/** A game move in the conversation: one small centred line ("You played in Tilewords"); red when it could not be sent. */
@Composable
fun GameEventLine(text: String, mine: Boolean, status: String, peer: String, onOpen: () -> Unit) {
    val cs = MaterialTheme.colorScheme
    val who = peerName(peer)
    val line = gameEventLine(text, mine, who)
    val failed = mine && (status.startsWith("error") || status.startsWith("cancelled"))
    Box(Modifier.fillMaxWidth().padding(vertical = 4.dp), contentAlignment = Alignment.Center) {
        RawText(line + if (failed) " · " + tr("not sent") else "", style = MaterialTheme.typography.labelMedium, color = if (failed) cs.error else cs.onSurfaceVariant,
            modifier = Modifier.clip(RoundedCornerShape(10.dp)).background(cs.surfaceContainer).clickable(onClick = onOpen).padding(horizontal = 10.dp, vertical = 6.dp))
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

/**
 * The languages a person can pick for Tilewords. The tiny test list is only there for tests: it is shown
 * when no real word list is installed (so the game can still be tried), never next to real ones.
 */
internal fun pickableLanguages(choices: List<Pair<String, String>>): List<Pair<String, String>> =
    choices.filter { it.first != "test" }.ifEmpty { choices }

/** Choose a game for this contact in a sheet: one row per game; RPS and Tilewords open a small second step. [only] shows one of them (play again). */
@Composable
fun GamePicker(peer: String, only: String? = null, onDone: () -> Unit, onStarted: (String) -> Unit) {
    val catalog by Games.catalog.collectAsState()
    var error by remember { mutableStateOf(if (catalog.isEmpty()) Games.call("list") else null) }
    var step by remember { mutableStateOf<GameKind?>(null) }
    var language by remember { mutableStateOf(0) }
    var licence by remember { mutableStateOf(false) }
    val start = { kind: GameKind, choice: String ->
        error = Games.call("challenge", peer, game = kind.game, choice = choice)
        if (error == null) Games.games.value.firstOrNull { it.peer == peer && it.game == kind.game }?.let { onStarted(it.id) } ?: onDone()
    }
    EditSheet(tr("Play with {0}", peerName(peer)), onDone) {
        val kind = step
        if (kind == null) {
            val kinds = catalog.filter { only == null || it.game == only }
            Group {
                kinds.forEachIndexed { i, k ->
                    GroupRow(k.name, k.rules, last = i == kinds.lastIndex, leading = { GameIcon(k.game, 44.dp) }) {
                        if (k.firstChoice || k.choices != null) step = k else start(k, "")
                    }
                }
            }
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { step = null }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                GameIcon(kind.game, 36.dp)
                Text(kind.name, Modifier.padding(start = 10.dp), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            }
            if (kind.choices != null) {
                val langs = pickableLanguages(kind.choices)
                if (langs.isEmpty()) Text("No word list is installed yet. Put a list for a language in the words folder of the app's files (for example da.txt, one word per line).")
                else {
                    Text("Choose the language of the words.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    // The control brings its own 16 dp margin; the sheet has one already.
                    SegmentedTabs(langs.map { it.second }, language.coerceIn(0, langs.size - 1), { language = it }, Modifier.layout { m, c ->
                        val extra = 32.dp.roundToPx(); val p = m.measure(c.copy(maxWidth = c.maxWidth + extra, minWidth = c.maxWidth + extra))
                        layout(c.maxWidth, p.height) { p.place(-extra / 2, 0) }
                    })
                    Button(onClick = { start(kind, langs[language.coerceIn(0, langs.size - 1)].first) }, Modifier.fillMaxWidth().heightIn(min = 52.dp)) { Text("Challenge") }
                }
                TextButton(onClick = { licence = true }, Modifier.heightIn(min = 48.dp)) { Text("Word lists: Stavekontrolden and SCOWL", style = MaterialTheme.typography.labelMedium) }
            } else if (kind.firstChoice) {
                Text("Choose your first one. It stays hidden until they have chosen.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                RpsChoices { start(kind, it) }
            }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    }
    if (licence) EditSheet(tr("Word lists"), { licence = false }) {
        Text("Danish from Stavekontrolden (Mozilla Public License 1.1, modified), English from SCOWL (Copyright 2000-2026 Kevin Atkinson). The full licence texts are in the third-party/wordlists folder of the source code.", style = MaterialTheme.typography.bodyMedium)
    }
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

/** The height left for a board on the game screen, so all of it is visible, also lying down. */
private val LocalBoardHeight = androidx.compose.runtime.compositionLocalOf { 640.dp }

/** The widest a square board may be. */
@Composable
private fun boardMax() = (LocalBoardHeight.current - 8.dp).coerceAtLeast(200.dp)

/** The height of one half of the backgammon board. */
@Composable
private fun halfHeight() = ((LocalBoardHeight.current - 30.dp) / 2).coerceIn(96.dp, 184.dp)

@Composable
private fun FourBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val cs = MaterialTheme.colorScheme
    val who = peerName(g.peer)
    val cells = board.getString("cells")
    val open = board.getJSONArray("open").let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() }
    val line = board.optJSONArray("line")?.let { a -> (0 until a.length()).map { a.getInt(it) }.toSet() } ?: emptySet()
    val last = if (board.isNull("last")) -1 else board.getInt("last")
    val key = g.peer + g.id
    val fresh = last >= 0 && GameFx.dropSeen[key] != last
    GameFx.dropSeen[key] = last
    Column(Modifier.widthIn(max = minOf(560.dp, boardMax())).fillMaxWidth().padding(horizontal = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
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
        if (can) Text("Tap a column to drop your disc.", Modifier.fillMaxWidth().padding(top = 2.dp), style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant, textAlign = TextAlign.Center)
    }
}

@Composable
private fun RpsBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit) {
    val who = peerName(g.peer)
    val short = who.substringBefore(" · ")
    val cs = MaterialTheme.colorScheme
    val rounds = board.getJSONArray("rounds")
    val chosen = if (board.isNull("chosen")) null else board.getString("chosen")
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (rounds.length() > 0) {
            // The rounds so far as a small table: round, your hand, their hand; the winner's hand is ringed.
            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(cs.surfaceContainer).padding(horizontal = 10.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("Round", Modifier.weight(0.8f), style = MaterialTheme.typography.labelMedium, color = cs.onSurfaceVariant)
                    Text("You", Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, color = cs.onSurfaceVariant, textAlign = TextAlign.Center)
                    RawText(short, Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, color = cs.onSurfaceVariant, textAlign = TextAlign.Center, maxLines = 1)
                    Text("Winner", Modifier.weight(1.2f), style = MaterialTheme.typography.labelMedium, color = cs.onSurfaceVariant, textAlign = TextAlign.End)
                }
                for (i in 0 until rounds.length()) {
                    val r = rounds.getJSONObject(i)
                    val won = r.getInt("won")
                    Row(
                        Modifier.fillMaxWidth().semantics(mergeDescendants = true) {
                            contentDescription = tr("Round {0}", i + 1) + ". " + tr("You: {0}, {1}: {2}", rpsName(r.getString("mine")), who, rpsName(r.getString("theirs"))) + ". " + tr(if (won > 0) "your round" else if (won < 0) "their round" else "a draw")
                        },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RawText((i + 1).toString(), Modifier.weight(0.8f), color = cs.onSurfaceVariant)
                        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { RpsHand(r.getString("mine"), won > 0) }
                        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { RpsHand(r.getString("theirs"), won < 0) }
                        if (won == 0) Text("Draw", Modifier.weight(1.2f), color = cs.onSurfaceVariant, textAlign = TextAlign.End)
                        else RawText(if (won > 0) tr("You") else short, Modifier.weight(1.2f), fontWeight = FontWeight.Bold, color = if (won > 0) cs.primary else cs.onSurface, textAlign = TextAlign.End, maxLines = 1)
                    }
                }
            }
        }
        if (chosen != null && !g.finished && !can) {
            // Our hand is in; only the answer of the other side is missing.
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(cs.primaryContainer).padding(16.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Box(Modifier.size(72.dp).clip(CircleShape).background(cs.background), contentAlignment = Alignment.Center) { RpsIcon(chosen, 44.dp, cs.primary) }
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    RawText(tr("Waiting for {0}", who), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, color = cs.onPrimaryContainer)
                    RawText(tr("You chose {0}. {1} cannot see it before choosing too.", rpsName(chosen), who), style = MaterialTheme.typography.bodySmall, color = cs.onPrimaryContainer)
                }
            }
        } else if (chosen != null && !g.finished) RawText(tr("Your choice: {0}", rpsName(chosen)), Modifier.fillMaxWidth(), textAlign = TextAlign.Center, color = cs.onSurfaceVariant)
        if (can) {
            Text("Choose. The other side cannot see it before choosing too.", Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center, color = cs.onSurfaceVariant)
            RpsChoices(move)
        }
    }
}

/** One hand in the round table; the winning hand sits in a ring of the app colour. */
@Composable
private fun RpsHand(c: String, winner: Boolean) {
    val cs = MaterialTheme.colorScheme
    Box(
        Modifier.size(38.dp).clip(CircleShape).then(if (winner) Modifier.background(cs.primaryContainer).border(2.dp, cs.primary, CircleShape) else Modifier),
        contentAlignment = Alignment.Center,
    ) { RpsIcon(c, 26.dp, if (winner) cs.primary else cs.onSurface) }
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

/** Colours of the games that are not in the Material scheme: premiums, chess squares and pieces. Same values as the web client's --gm-* tokens. */
private class GameTokens(
    val w3: Color, val w3t: Color, val w2: Color, val w2t: Color, val l3: Color, val l3t: Color, val l2: Color, val l2t: Color,
    val squareLight: Color, val squareDark: Color, val whiteEdge: Color, val blackEdge: Color,
)

@Composable
private fun gameTokens() = if (isSystemInDarkTheme()) GameTokens(
    Color(0xFF5CC0A0), Color(0xFF08130F), Color(0xFF2F6B58), Color(0xFFDFF3EA), Color(0xFF7D9389), Color(0xFF0A100E), Color(0xFF3A4D45), Color(0xFFD3E0DA),
    // The chess board stays light in the dark theme too: black pieces vanish on dark squares.
    Color(0xFFDBE5E0), Color(0xFF8FAE9F), Color(0xFF2E3B35), Color(0xFF0F1513),
) else GameTokens(
    Color(0xFF1F6F5C), Color.White, Color(0xFFA4D0C1), Color(0xFF0D3B2F), Color(0xFF8FA198), Color(0xFF0F1513), Color(0xFFD3DDD8), Color(0xFF3A4A43),
    Color(0xFFE6EEE9), Color(0xFF9DBCAE), Color(0xFF2E3B35), Color(0xFF0F1513),
)

// The chess pieces are drawn for Må:rse (the web client draws the same shapes): a base, a body and a head per piece.
private const val PIECE_BASE = "M10 35h25a2.500 2.500 0 0 1 0 5H10a2.500 2.500 0 0 1 0-5z"
private val PIECE_PARTS = mapOf(
    'p' to listOf(PIECE_BASE, "M17.500 22c0 6-2.500 9-4.500 13h19c-2-4-4.500-7-4.500-13z", "M15.250 19h14.500a1.750 1.750 0 0 1 0 3.500h-14.500a1.750 1.750 0 0 1 0-3.500z", "M22.500 8a5.500 5.500 0 1 1 0 11 5.500 5.500 0 0 1 0-11z"),
    'r' to listOf(PIECE_BASE, "M15 35l1-14h13l1 14z", "M12.500 9h5v3.500h3V9h4v3.500h3V9h5v10.500a2 2 0 0 1-2 2h-16a2 2 0 0 1-2-2z"),
    'b' to listOf(PIECE_BASE, "M16 35l1.500-5h10l1.500 5z", "M22.500 11c5.500 3.500 8.500 8 8.500 12.500 0 3-1.500 5.500-3 7h-11c-1.500-1.500-3-4-3-7 0-4.500 3-9 8.500-12.500z", "M22.500 6.500a2.800 2.800 0 1 1 0 5.600 2.800 2.800 0 0 1 0-5.600z"),
    'q' to listOf(PIECE_BASE, "M14.500 35l-1.500-13h19l-1.500 13z", "M12 23L9.500 11l6 6.500 1-9.500 4 8.500 1.500-10.500 1.500 10.500 4-8.500 1 9.500 6-6.500L33 23z", "M9.500 8.800a1.800 1.800 0 1 1 0 3.600 1.800 1.800 0 0 1 0-3.600z", "M35.500 8.800a1.800 1.800 0 1 1 0 3.600 1.800 1.800 0 0 1 0-3.600z", "M22.500 3.500a1.800 1.800 0 1 1 0 3.600 1.800 1.800 0 0 1 0-3.600z"),
    'k' to listOf(PIECE_BASE, "M14.500 35l-1.500-13c0-4 3.500-7 9.500-7s9.500 3 9.500 7l-1.500 13z", "M20.500 3.500h4v3.500H28v4h-3.500v4h-4v-4H17V7h3.500z"),
    'n' to listOf(PIECE_BASE, "M14 35c0-9 2-14 7-17.500-2 0-4 1.200-5.500 3.500l-5-2.500c.500-4 5-8 9.500-10.500l.500-4 4 3c8-.500 14 6 14 15.500 0 5-.500 9-1 12.500z"),
)
private val PIECE_DETAIL = mapOf('b' to "M21 20.500l3.500-5.500", 'n' to "M24 10.500l.01 0M29 14.500l-2 2")
private val piecePathParts: Map<Char, List<Path>> by lazy { PIECE_PARTS.mapValues { e -> e.value.map { PathParser().parsePathString(it).toPath() } } }
private val pieceDetailPaths: Map<Char, Path> by lazy { PIECE_DETAIL.mapValues { PathParser().parsePathString(it.value).toPath() } }

@Composable
private fun Piece(c: Char, modifier: Modifier) {
    val white = c.isUpperCase()
    val tk = gameTokens()
    val parts = piecePathParts.getValue(c.lowercaseChar())
    val detail = pieceDetailPaths[c.lowercaseChar()]
    val edge = if (white) tk.whiteEdge else tk.blackEdge
    Canvas(modifier) {
        scale(size.minDimension / 45f, Offset.Zero) {
            val fill = if (white) Brush.horizontalGradient(0f to Color.White, 0.55f to Color(0xFFEEF3F0), 1f to Color(0xFFC4D0CA), startX = 10f, endX = 35f)
            else Brush.horizontalGradient(0f to Color(0xFF5F716A), 0.5f to Color(0xFF2A3631), 1f to Color(0xFF0F1513), startX = 10f, endX = 35f)
            // A soft shadow under the whole piece, then each part with its edge.
            translate(0f, 1.3f) { parts.forEach { drawPath(it, Color(0x40000000)) } }
            parts.forEach { drawPath(it, fill); drawPath(it, edge, style = Stroke(if (white) 1.7f else 1.15f, join = androidx.compose.ui.graphics.StrokeJoin.Round)) }
            detail?.let { drawPath(it, edge, style = Stroke(1.6f, cap = androidx.compose.ui.graphics.StrokeCap.Round)) }
        }
    }
}

// A piece being dragged: where the finger is (root coordinates), where it came from, what it may land on.
private class PieceDrag {
    var from by mutableStateOf<Int?>(null)
    var piece by mutableStateOf('.')
    var pointer by mutableStateOf(Offset.Zero)
    var hover by mutableStateOf<Int?>(null)
    var targets by mutableStateOf<Set<Int>>(emptySet())
    var rect = androidx.compose.ui.geometry.Rect.Zero
    val dragging get() = from != null
}

@Composable
private fun ColumnScope.ChessBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val ui = remember(g.peer, g.id, board.toString()) { PickUi() }
    val d = remember(g.peer, g.id, board.toString()) { PieceDrag() }
    val b = ui.pre ?: board
    val cs = MaterialTheme.colorScheme
    val tk = gameTokens()
    val density = androidx.compose.ui.platform.LocalDensity.current
    fun lift() = GameBoards.lift(d.rect.width / 8f, with(density) { 36.dp.toPx() }, with(density) { 56.dp.toPx() })
    var origin by remember { mutableStateOf(Offset.Zero) }
    val moves = GameBoards.chessMoves(board)
    val white = board.getBoolean("white")
    val cells = b.getString("cells")
    val last = b.optJSONArray("last")?.let { a -> (0 until a.length()).map { a.getInt(it) } } ?: emptyList()
    val check = if (b.isNull("check")) -1 else b.getInt("check")
    val end = if (b.isNull("end")) null else b.getString("end")
    val sel = ui.sel
    val pieceNames = mapOf('p' to "pawn", 'r' to "rook", 'n' to "knight", 'b' to "bishop", 'q' to "queen", 'k' to "king")

    fun squareRect(i: Int): androidx.compose.ui.geometry.Rect {
        val w = d.rect.width / 8f
        return androidx.compose.ui.geometry.Rect(d.rect.left + (i % 8) * w, d.rect.top + (i / 8) * w, d.rect.left + (i % 8 + 1) * w, d.rect.top + (i / 8 + 1) * w)
    }
    fun find(p: Offset): Int? {
        val c = Offset(p.x, p.y - lift())
        val r = d.rect
        val q = GameBoards.squareAt(c.x, c.y, r.left, r.top, r.width, r.height, 1f, 0f, 0f, 8)
        return if (q != null && q in d.targets) q else null
    }
    fun begin(i: Int, at: Offset) {
        d.targets = moves.filter { it.from == i }.map { it.to }.toSet()
        d.piece = cells[i]; d.pointer = at; d.from = i; d.hover = find(at)
    }
    fun moveTo(at: Offset) { d.pointer = at; val h = find(at); if (h != d.hover) d.hover = h }
    fun finish(cancelled: Boolean) {
        val from = d.from; val h = d.hover
        d.from = null; d.hover = null; d.targets = emptySet()
        if (cancelled || from == null || h == null) return
        when (val t = GameBoards.chessTap(moves, from, h)) {
            is ChessTap.Promotion -> ui.promo = t.moves
            is ChessTap.Preview -> ui.preview(g, listOf(t.move), error)
            is ChessTap.Select -> ui.sel = t.square
        }
    }

    Box(Modifier.widthIn(max = minOf(640.dp, boardMax())).fillMaxWidth().padding(horizontal = 8.dp).onGloballyPositioned { origin = it.positionInRoot() }) {
        Column(
            Modifier.fillMaxWidth().shadow(3.dp, RoundedCornerShape(14.dp)).clip(RoundedCornerShape(14.dp)).border(1.dp, cs.outlineVariant, RoundedCornerShape(14.dp))
                .onGloballyPositioned { d.rect = it.boundsInRoot() }
                .semantics { contentDescription = tr("Chess board") },
        ) {
            for (row in 0 until 8) Row(Modifier.fillMaxWidth()) {
                for (col in 0 until 8) {
                    val i = row * 8 + col
                    val c = cells[i]
                    val darkSq = (col + row) % 2 == 1
                    val to = sel != null && moves.any { it.from == sel && it.to == i }
                    val from = can && ui.parts.isEmpty() && moves.any { it.from == i }
                    val lit = d.dragging && i in d.targets
                    val hover = d.hover == i
                    val base = if (darkSq) tk.squareDark else tk.squareLight
                    val bg = when {
                        hover -> lerp(base, cs.primary, 0.5f)
                        i == check -> lerp(base, cs.error, if (darkSq) 0.45f else 0.85f)
                        sel == i -> lerp(base, cs.primary, 0.62f)
                        i in last -> lerp(base, cs.primary, if (darkSq) 0.38f else 0.34f)
                        else -> base
                    }
                    val name = GameBoards.squareName(i, white)
                    val spoken = if (c == '.') name else name + ", " + tr((if (c.isUpperCase()) "white " else "black ") + pieceNames.getValue(c.lowercaseChar()))
                    val dragMod = if (from) Modifier.pointerInput(i, c) {
                        detectDragGestures(
                            onDragStart = { off -> val r = squareRect(i); begin(i, r.topLeft + off) },
                            onDrag = { change, _ -> change.consume(); moveTo(squareRect(i).topLeft + change.position) },
                            onDragEnd = { finish(false) }, onDragCancel = { finish(true) },
                        )
                    } else Modifier
                    Box(
                        Modifier.weight(1f).aspectRatio(1f).background(bg)
                            .then(if (hover || sel == i) Modifier.border(3.dp, cs.primary) else Modifier)
                            .clickable(enabled = to || from, onClickLabel = if (to) tr("Move here") else tr("Show where it can go")) {
                                if (to) when (val t = GameBoards.chessTap(moves, sel, i)) {
                                    is ChessTap.Promotion -> ui.promo = t.moves
                                    is ChessTap.Preview -> ui.preview(g, listOf(t.move), error)
                                    is ChessTap.Select -> ui.sel = t.square
                                } else { ui.sel = if (sel == i) null else i; ui.promo = null }
                            }
                            .then(dragMod)
                            .semantics { contentDescription = spoken; selected = sel == i },
                        contentAlignment = Alignment.Center,
                    ) {
                        if (row == 7) RawText("abcdefgh"[if (white) col else 7 - col].toString(), Modifier.align(Alignment.BottomEnd).padding(end = 2.dp), fontSize = 8.sp, fontWeight = FontWeight.Bold, color = Color(0x990F1513))
                        if (col == 0) RawText((if (white) 8 - row else row + 1).toString(), Modifier.align(Alignment.TopStart).padding(start = 2.dp), fontSize = 8.sp, fontWeight = FontWeight.Bold, color = Color(0x990F1513))
                        if (c != '.') Piece(c, Modifier.fillMaxWidth(0.92f).aspectRatio(1f).graphicsLayer { alpha = if (d.from == i) 0.28f else 1f })
                        if (to || lit) Box(Modifier.fillMaxWidth(if (c != '.') 0.94f else 0.28f).aspectRatio(1f).clip(CircleShape).let {
                            if (c != '.') it.border(3.dp, cs.primary.copy(alpha = 0.85f), CircleShape) else it.background(cs.primary.copy(alpha = 0.8f))
                        })
                    }
                }
            }
        }
        // The lifted piece, above the finger so it stays visible; over a legal square it snaps to it.
        if (d.dragging) {
            val w = d.rect.width / 8f
            val snap = d.hover
            val centre = if (snap != null) squareRect(snap).center else Offset(d.pointer.x, d.pointer.y - lift())
            Piece(d.piece, Modifier.offset { androidx.compose.ui.unit.IntOffset((centre.x - origin.x - w * 0.6f).toInt(), (centre.y - origin.y - w * 0.6f).toInt()) }
                .size(with(density) { (w * 1.2f).toDp() }).graphicsLayer { shadowElevation = 0f })
        }
    }
    if (end != null) Text(GameBoards.CHESS_END.getValue(end))
    else if (check >= 0) Text("Check!", color = cs.error)
    androidx.compose.runtime.DisposableEffect(ui.promo != null) {
        GameFx.back = if (ui.promo != null) ({ ui.promo = null }) else null
        onDispose { GameFx.back = null }
    }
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
        Text(if (sel == null) "Drag a piece, or tap it to see where it can go." else "Tap a marked square.", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
    } else if (ui.parts.isEmpty() && board.optBoolean("offered")) Text("You offered a draw.", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
    if (ui.parts.isEmpty() && can && board.optBoolean("offer")) Text(tr("{0} offers a draw. Accept it, or just move.", peerName(g.peer)), Modifier.padding(horizontal = 10.dp))
    Spacer(Modifier.weight(1f))
    if (ui.parts.isNotEmpty()) ActionRow {
        Action("Undo", Modifier.weight(1f)) { ui.preview(g, emptyList(), error) }
        Action("Send move", Modifier.weight(2f), primary = true) { move(GameBoards.chessSend(ui.parts[0], ui.draw)) }
    } else if (can && board.optBoolean("offer")) ActionRow {
        Action("Accept draw", Modifier.weight(1f), primary = true) { move("draw") }
    }
}

/** A die with depth. A new roll tumbles in (one after the other) unless animations are off. */
@Composable
private fun Die(n: Int, used: Boolean, roll: Int = -1) {
    val on = listOf(listOf(), listOf(4), listOf(0, 8), listOf(0, 4, 8), listOf(0, 2, 6, 8), listOf(0, 2, 4, 6, 8), listOf(0, 2, 3, 5, 6, 8))[n]
    val still = rememberReducedMotion()
    val p = remember { androidx.compose.animation.core.Animatable(if (roll >= 0 && !still) 0f else 1f) }
    androidx.compose.runtime.LaunchedEffect(roll) {
        if (roll >= 0 && !still) { p.snapTo(0f); kotlinx.coroutines.delay(90L * roll); p.animateTo(1f, androidx.compose.animation.core.tween(550, easing = BounceEasing)) }
    }
    val tk = gameTokens()
    val ink = Color(0xFF14201B)
    Canvas(Modifier.size(44.dp, 48.dp).graphicsLayer {
        val v = p.value
        rotationZ = (1f - v) * -300f; translationY = -(1f - v) * 30.dp.toPx(); alpha = (if (used) 0.3f else 1f) * minOf(1f, v * 3f); scaleX = 0.8f + 0.2f * v; scaleY = 0.8f + 0.2f * v
    }.semantics { contentDescription = n.toString() }) {
        val s = 44.dp.toPx()
        val r = androidx.compose.ui.geometry.CornerRadius(s * 0.25f)
        drawRoundRect(Color(0xFFAEBCB5), Offset(0f, 3.dp.toPx()), androidx.compose.ui.geometry.Size(s, s), r)
        drawRoundRect(Brush.linearGradient(listOf(Color.White, Color(0xFFD5DDD8)), Offset.Zero, Offset(s, s)), size = androidx.compose.ui.geometry.Size(s, s), cornerRadius = r)
        for (i in on) {
            val c = Offset(s * (0.27f + 0.23f * (i % 3)), s * (0.27f + 0.23f * (i / 3)))
            drawCircle(Brush.radialGradient(listOf(Color(0xFF4A5A53), ink), c - Offset(s * 0.02f, s * 0.02f), s * 0.1f), s * 0.085f, c)
        }
    }
}

/** A backgammon checker with depth: green is yours, light (or dark) is theirs. */
@Composable
private fun Checker(mine: Boolean, modifier: Modifier, count: Int = 0, ring: Boolean = false) {
    val cs = MaterialTheme.colorScheme
    val base = if (mine) cs.primary else cs.onSurface
    val brush = Brush.radialGradient(listOf(lerp(base, Color.White, 0.45f), base, lerp(base, Color.Black, 0.25f)), Offset(0.35f, 0.3f) * 60f, 90f)
    Box(
        modifier.aspectRatio(1f)
            .drawBehind { if (ring) { drawCircle(cs.background, size.minDimension / 2f + 2.dp.toPx()); drawCircle(cs.primary, size.minDimension / 2f + 4.dp.toPx(), style = Stroke(2.dp.toPx())) } }
            .shadow(3.dp, CircleShape).clip(CircleShape).background(brush),
        contentAlignment = Alignment.Center,
    ) {
        if (count > 5) RawText(count.toString(), fontSize = 11.sp, fontWeight = FontWeight.Bold, color = if (mine) cs.onPrimary else cs.background)
        else Box(Modifier.fillMaxSize(0.56f).border(1.5.dp, Color.Black.copy(alpha = 0.18f), CircleShape))
    }
}

@Composable
private fun ColumnScope.BackgammonBoard(g: Game, board: JSONObject, can: Boolean, move: (String) -> Unit, error: (String?) -> Unit) {
    val ui = remember(g.peer, g.id, board.toString()) { PickUi() }
    val d = remember(g.peer, g.id, board.toString()) { PieceDrag() }
    val b = ui.pre ?: board
    val cs = MaterialTheme.colorScheme
    val density = androidx.compose.ui.platform.LocalDensity.current
    val lift = GameBoards.lift(0f, with(density) { 40.dp.toPx() }, with(density) { 56.dp.toPx() })
    var origin by remember { mutableStateOf(Offset.Zero) }
    var offRect by remember { mutableStateOf(androidx.compose.ui.geometry.Rect.Zero) }
    val spotRects = remember { HashMap<Int, androidx.compose.ui.geometry.Rect>() }
    val accept = board.optBoolean("accept")
    val playing = can && !accept
    val steps = if (playing) GameBoards.steps(b) else emptyList()
    val sel = ui.sel
    val points = b.getJSONArray("points").let { a -> (0 until a.length()).map { a.getInt(it) } }
    val bar = b.getJSONArray("bar").let { listOf(it.getInt(0), it.getInt(1)) }
    val off = b.getJSONArray("off").let { listOf(it.getInt(0), it.getInt(1)) }
    val lastObj = b.optJSONObject("last")
    val moved = if (ui.parts.isEmpty() && lastObj != null) lastObj.getJSONArray("moved").let { a -> (0 until a.length()).map { a.getJSONArray(it).getInt(1) }.toSet() } else emptySet()

    // Choose the step that takes the checker on [from] to [to] (to is 0 for bearing off) and show the board with it made.
    fun stepFromTo(from: Int, to: Int) {
        val s = GameBoards.stepTo(steps, from, to) ?: return
        ui.preview(g, ui.parts + GameBoards.stepPart(s), error)
    }
    fun find(p: Offset): Int? {
        val c = Offset(p.x, p.y - lift)
        val r = d.rect
        val q = GameBoards.pointAt(c.x, c.y, r.left, r.top, r.width, r.height)
        if (q != null) return if (q in 1..24 && q in d.targets) q else null
        val o = offRect.inflate(with(density) { 10.dp.toPx() })
        return if (0 in d.targets && (o.contains(c) || o.contains(p))) 0 else null
    }
    fun begin(point: Int, at: Offset) { d.targets = steps.filter { it.from == point }.map { it.to }.toSet(); d.from = point; d.pointer = at; d.hover = find(at) }
    fun moveTo(at: Offset) { d.pointer = at; val h = find(at); if (h != d.hover) d.hover = h  }
    fun finish(cancelled: Boolean) {
        val from = d.from; val h = d.hover
        d.from = null; d.hover = null; d.targets = emptySet()
        if (cancelled || from == null || h == null) return
        stepFromTo(from, h)
    }
    val tri = cs.onSurface
    val boardBg = cs.surfaceContainer

    @Composable
    fun Spot(point: Int, mine: Int, theirs: Int, low: Boolean, modifier: Modifier) {
        val to = sel != null && GameBoards.stepTo(steps, sel, point) != null && point in 1..24
        val from = steps.any { it.from == point }
        val lit = (d.dragging && point in d.targets) || (!d.dragging && to)
        val hover = d.hover == point
        val isBar = point == 0 || point == 25
        val triColor = if (point % 2 == 1) lerp(boardBg, cs.primary, 0.42f) else lerp(boardBg, tri, 0.28f)
        val name = (if (point == 25) tr("The bar") else if (point == 0) tr("The bar (their checkers)") else tr("Point {0}", point)) +
            (if (mine > 0) ", " + tr("{0} yours", mine) else "") + (if (theirs > 0) ", " + tr("{0} theirs", theirs) else "")
        val dragMod = if (from) Modifier.pointerInput(point, mine, theirs) {
            detectDragGestures(
                onDragStart = { off -> begin(point, (spotRects[point]?.topLeft ?: Offset.Zero) + off) },
                onDrag = { change, _ -> change.consume(); moveTo((spotRects[point]?.topLeft ?: Offset.Zero) + change.position) },
                onDragEnd = { finish(false) }, onDragCancel = { finish(true) },
            )
        } else Modifier
        Column(
            modifier.fillMaxHeight()
                .onGloballyPositioned { spotRects[point] = it.boundsInRoot() }
                .drawBehind {
                    if (isBar) drawRect(lerp(boardBg, tri, 0.1f), Offset(size.width * 0.1f, 0f), androidx.compose.ui.geometry.Size(size.width * 0.8f, size.height))
                    else {
                        val w = size.width; val h = size.height
                        val path = Path().apply {
                            if (low) { moveTo(w * .08f, h); lineTo(w * .92f, h); lineTo(w * .5f, h * .06f) } else { moveTo(w * .08f, 0f); lineTo(w * .92f, 0f); lineTo(w * .5f, h * .94f) }
                            close()
                        }
                        drawPath(path, Brush.verticalGradient(if (low) listOf(lerp(triColor, boardBg, 0.45f), triColor).reversed() else listOf(triColor, lerp(triColor, boardBg, 0.45f))))
                    }
                    if (point in moved && !lit && !hover && sel != point) drawRoundRect(cs.primary.copy(alpha = 0.17f), cornerRadius = androidx.compose.ui.geometry.CornerRadius(8.dp.toPx()))
                    if (lit || hover || sel == point) drawRoundRect(cs.primary.copy(alpha = if (hover) 0.4f else 0.22f), cornerRadius = androidx.compose.ui.geometry.CornerRadius(8.dp.toPx()))
                    if (lit || hover) drawRoundRect(cs.primary.copy(alpha = if (hover) 1f else 0.6f), style = Stroke(if (hover) 3.dp.toPx() else 2.dp.toPx()), cornerRadius = androidx.compose.ui.geometry.CornerRadius(8.dp.toPx()))
                }
                .clickable(enabled = to || from, onClickLabel = if (to) tr("Move here") else tr("Show where it can go")) { if (to) stepFromTo(sel!!, point) else ui.sel = if (sel == point) null else point }
                .then(dragMod)
                .semantics { contentDescription = name; selected = sel == point },
            verticalArrangement = if (low) Arrangement.Bottom else Arrangement.Top,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            val men = buildList { repeat(minOf(mine, 5)) { add(true to mine) }; repeat(minOf(theirs, 5)) { add(false to theirs) } }
            val ordered = if (low) men.reversed() else men
            ordered.forEachIndexed { idx, (m, n) ->
                val top = if (low) idx == 0 else idx == men.size - 1
                Checker(m, Modifier.fillMaxWidth(0.9f).padding(vertical = 1.dp).graphicsLayer { alpha = if (top && d.from == point) 0.3f else 1f }, count = if (top) n else 0, ring = top && from && !d.dragging)
            }
        }
    }

    @Composable
    fun Half(range: IntProgression, low: Boolean, barMine: Int, barTheirs: Int, barPoint: Int) {
        Row(Modifier.fillMaxWidth().height(halfHeight())) {
            val firstHalf = range.toList().take(6)
            val secondHalf = range.toList().drop(6)
            firstHalf.forEach { p -> Spot(p, maxOf(points[p - 1], 0), maxOf(-points[p - 1], 0), low, Modifier.weight(1f)) }
            Spot(barPoint, barMine, barTheirs, low, Modifier.weight(0.8f))
            secondHalf.forEach { p -> Spot(p, maxOf(points[p - 1], 0), maxOf(-points[p - 1], 0), low, Modifier.weight(1f)) }
        }
    }
    // Top row 13-24, bottom row 12-1, the bar between the quarters.
    Box(Modifier.widthIn(max = minOf(640.dp, halfHeight() * 3)).fillMaxWidth().padding(horizontal = 8.dp).onGloballyPositioned { origin = it.positionInRoot() }) {
        Column(
            Modifier.fillMaxWidth().shadow(3.dp, RoundedCornerShape(14.dp)).clip(RoundedCornerShape(14.dp)).background(boardBg).border(1.dp, cs.outlineVariant, RoundedCornerShape(14.dp))
                .padding(horizontal = 4.dp, vertical = 6.dp).onGloballyPositioned { d.rect = it.boundsInRoot().deflate(with(density) { 0.dp.toPx() }) }
                .semantics { contentDescription = tr("Backgammon board") },
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Half((13..24), false, 0, bar[1], 0)
            Half((12 downTo 1), true, bar[0], 0, 25)
        }
        if (d.dragging) {
            val w = (spotRects[d.from]?.width ?: 60f) * 0.9f
            val centre = if (d.hover != null && d.hover != 0) spotRects[d.hover]?.center ?: Offset(d.pointer.x, d.pointer.y - lift) else Offset(d.pointer.x, d.pointer.y - lift)
            Checker(true, Modifier.offset { androidx.compose.ui.unit.IntOffset((centre.x - origin.x - w / 2).toInt(), (centre.y - origin.y - w / 2).toInt()) }.size(with(density) { w.toDp() }))
        }
    }
    val bearing = sel != null && GameBoards.stepTo(steps, sel, 0) != null
    val offLit = d.dragging && 0 in d.targets
    RawText(
        tr("Taken off: you {0}, {1} {2}", off[0], peerName(g.peer), off[1]), Modifier.onGloballyPositioned { offRect = it.boundsInRoot() }
            .clip(RoundedCornerShape(10.dp)).then(if (offLit) Modifier.background(cs.primary.copy(alpha = if (d.hover == 0) 0.4f else 0.2f)).border(2.dp, cs.primary, RoundedCornerShape(10.dp)) else Modifier).padding(horizontal = 10.dp, vertical = 4.dp),
        style = MaterialTheme.typography.bodySmall,
    )
    if (lastObj != null && ui.parts.isEmpty()) {
        val dd = lastObj.getJSONArray("dice")
        GameBoards.lastTurn(lastObj.getBoolean("mine"), lastObj.getJSONArray("moved").length(), dd.getInt(0), dd.getInt(1), peerName(g.peer)) { t, a -> tr(t, *a) }
            ?.let { RawText(it, style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant) }
    }
    if (b.optBoolean("gammon")) Text("A gammon: the loser had not taken any checker off.")
    if (playing) {
        val dice = board.getJSONArray("dice").let { a -> (0 until a.length()).map { a.getInt(it) } }
        val left = b.optJSONArray("left")?.let { a -> (0 until a.length()).map { a.getInt(it) } } ?: emptyList()
        val rk = g.peer + g.id + dice.joinToString(",")
        val roll = ui.parts.isEmpty() && GameFx.rolled[g.peer + g.id] != rk
        GameFx.rolled[g.peer + g.id] = rk
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("Your dice:")
            GameBoards.usedDice(dice, left).forEachIndexed { k, (n, used) -> Die(n, used, if (roll) k else -1) }
        }
    }
    val done = b.optBoolean("done")
    if (playing) Text(if (done) "Press Send move." else if (sel == null) "Drag a checker with a ring, or tap it and then a lit point." else "Now tap a lit point.", style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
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

/** A bottom bar button in the app's own look: the primary one filled, the others outlined; 52 dp high. */
@Composable
private fun Action(label: String, modifier: Modifier, primary: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val pad = androidx.compose.foundation.layout.PaddingValues(horizontal = 4.dp)
    val m = modifier.heightIn(min = 52.dp)
    if (primary) Button(onClick, m, enabled = enabled, contentPadding = pad) { Text(label, maxLines = 1, fontWeight = FontWeight.Bold) }
    else OutlinedButton(onClick, m, enabled = enabled, contentPadding = pad) { Text(label, maxLines = 1, fontSize = 14.sp) }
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
    val tk = gameTokens()
    val still = rememberReducedMotion()
    val b = ui.pre ?: board
    val who = peerName(g.peer)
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
    fun lift() = GameBoards.lift(cellHalf(ui.boardRect, size, ui.zoom) * 2f, with(density) { 32.dp.toPx() }, with(density) { 56.dp.toPx() })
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
        val c = Offset(p.x, p.y - lift())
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
    ZoomBox(Modifier.padding(horizontal = 8.dp).widthIn(max = boardMax()).fillMaxWidth().aspectRatio(1f).shadow(3.dp, RoundedCornerShape(12.dp)).clip(RoundedCornerShape(12.dp)).background(gridLine)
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
                // Word premiums are greens, letter premiums two neutral grey-greens (the web client uses the same values).
                val bg = when {
                    v.isNotEmpty() -> tileBg
                    label == "2L" -> tk.l2
                    label == "3L" -> tk.l3
                    label == "2W" -> tk.w2
                    label == "3W" -> tk.w3
                    else -> squareBg
                }
                val ink = when {
                    v.isNotEmpty() -> tileInk
                    label == "2L" -> tk.l2t
                    label == "3L" -> tk.l3t
                    label == "2W" -> tk.w2t
                    label == "3W" -> tk.w3t
                    else -> cs.onSurfaceVariant
                }
                val hover = ui.hoverPos == pos && ui.dragging
                val where = tr("Row {0}, column {1}", r + 1, c + 1)
                val what = when {
                    v.isNotEmpty() -> tr(GameBoards.plural(if (blank) 0 else value(v.uppercase()).toIntOrNull() ?: 0, "letter {0}, 1 point", "letter {0}, {1} points"), v.uppercase(), if (blank) 0 else value(v.uppercase())) + (if (isNew) ", " + tr("not sent yet") else if (pos in lastCells) ", " + tr("last move") else "")
                    pos == size * size / 2 -> tr("start square")
                    label != null -> tr(when (label) { "2W" -> "double word"; "3W" -> "triple word"; "2L" -> "double letter"; else -> "triple letter" })
                    else -> tr("empty")
                }
                val dragSource = ui.dragging && ui.fromPos == pos
                val dragMod = if (mine && isNew) Modifier.pointerInput(pos, ui.parts) {
                    // The finger is read as a position, never added up from the movements: the first movement after the touch
                    // slop is already inside the start position, and adding it again threw the tile far ahead of a quick drag.
                    detectDragGestures(
                        onDragStart = { off -> begin(v.uppercase(), if (blank) "" else value(v.uppercase()), null, pos, boardFinger(pos, size, ui, off, this.size)) },
                        onDrag = { change, _ -> change.consume(); moveTo(boardFinger(pos, size, ui, change.position, this.size)) },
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
                        RawText(v.uppercase(), Modifier.offset(x = (-1).dp, y = (-2).dp), fontSize = 17.sp, fontWeight = FontWeight.Bold, color = if (blank) cs.primary else ink)
                        if (!blank) RawText(value(v.uppercase()), fontSize = 8.sp, fontWeight = FontWeight.SemiBold, color = ink.copy(alpha = 0.85f), modifier = Modifier.align(Alignment.BottomEnd).padding(end = 2.dp, bottom = 1.dp))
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
            "play" -> tr(GameBoards.plural(lp.getInt("points"), "{0} played {1} for 1 point.", "{0} played {1} for {2} points."), name, lp.getJSONArray("words").let { a -> (0 until a.length()).joinToString(", ") { a.getJSONArray(it).getString(0) } }, lp.getInt("points"))
            "swap" -> tr(GameBoards.plural(lp.getInt("count"), "{0} swapped 1 tile.", "{0} swapped {1} tiles."), name, lp.getInt("count"))
            else -> tr("{0} passed.", name)
        }
        RawText(text, style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant)
    }
    if (board.optBoolean("mismatch")) Text("Your word list is not the same as your friend's, so you cannot play this game. Both of you need the same list.", color = cs.error)
    if (board.optBoolean("waiting_tiles")) Text("Your tiles come after the first move.", style = MaterialTheme.typography.bodySmall)
    if (board.optBoolean("ending") && !g.finished) Text("The game is over. The tiles are being counted.")
    if (g.finished && board.has("left")) board.getJSONArray("left").let { RawText(tr("Tiles left over: you {0} points, {1} {2} points.", it.getInt(0), who, it.getInt(1)), Modifier.padding(horizontal = 10.dp), style = MaterialTheme.typography.bodySmall, color = cs.onSurfaceVariant) }
    if (board.optBoolean("accept")) Button(onClick = { move("accept") }, Modifier.heightIn(min = 52.dp)) { Text("Accept") }
    if (mine) {
        var confirmPass by remember { mutableStateOf(false) }
        val swapping = ui.swapping
        val blankPicked = !swapping && sel != null && shown.getOrNull(sel) == "?"
        val ok = b.optBoolean("valid")
        val words = b.optJSONArray("words")
        // The explaining hint goes away for good after this person's first tile on the board (per device).
        val context = androidx.compose.ui.platform.LocalContext.current
        val hintPrefs = remember { context.getSharedPreferences("maarse-games", android.content.Context.MODE_PRIVATE) }
        var hintSeen by remember { mutableStateOf(hintPrefs.getBoolean("wordsHintSeen", false)) }
        androidx.compose.runtime.LaunchedEffect(ui.parts.isNotEmpty()) { if (ui.parts.isNotEmpty() && !hintSeen) { hintSeen = true; hintPrefs.edit().putBoolean("wordsHintSeen", true).apply() } }
        // Back leaves tile swapping, or the blank letter choice, before it leaves the game.
        androidx.compose.runtime.DisposableEffect(swapping, blankPicked) {
            GameFx.back = if (swapping) ({ ui.swapping = false; ui.swap = emptyList() }) else if (blankPicked) ({ ui.sel = null; ui.pendingPos = null; ui.letter = null }) else null
            onDispose { GameFx.back = null }
        }
        // Preview line, then the rack: right under the board.
        val line = when {
            swapping -> tr("Tap the tiles to swap. They go back into your bag and you draw new ones.")
            ui.parts.isNotEmpty() -> if (ok) tr(GameBoards.plural(b.getInt("points"), "{0} = 1 point", "{0} = {1} points"), (0 until (words?.length() ?: 0)).joinToString(" + ") { words!!.getJSONObject(it).let { w -> w.getString("word") + " " + w.getInt("points") } }, b.getInt("points")) else b.optString("problem", "")
            hintSeen && !blankPicked -> if (board.optBoolean("can_swap")) "" else tr("Too few tiles are left in your bag to swap")
            else -> tr(GameBoards.wordsHint(blankPicked, ui.letter, sel != null)) + if (board.optBoolean("can_swap")) "" else " " + tr("Too few tiles are left in your bag to swap")
        }
        if (line.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
            RawText(line, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, fontWeight = if (ui.parts.isNotEmpty() && ok) FontWeight.SemiBold else FontWeight.Normal,
                color = if (ui.parts.isNotEmpty() && !ok) cs.error else if (ui.parts.isNotEmpty()) cs.onSurface else cs.onSurfaceVariant)
        }
        if (blankPicked) {
            val letters = values.keys().asSequence().toList()
            Column(Modifier.padding(horizontal = 6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                letters.chunked(9).forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterHorizontally), modifier = Modifier.fillMaxWidth()) {
                        row.forEach { l ->
                            val on = ui.letter == l
                            Box(
                                Modifier.size(width = 40.dp, height = 36.dp).clip(RoundedCornerShape(8.dp)).background(if (on) cs.primary else cs.surfaceContainerHigh)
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
                            onDrag = { change, _ -> change.consume(); moveTo((ui.slotRects[i]?.topLeft ?: Offset.Zero) + change.position) },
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
                            .semantics { contentDescription = if (tile == "?") tr("Blank tile") else tr(GameBoards.plural(v.toIntOrNull() ?: 0, "Tile {0}, 1 point", "Tile {0}, {1} points"), tile, v); selected = on },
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
        // While a letter is chosen for the blank the buttons would only push the rack off the screen: Back (or tapping the blank again) cancels.
        if (blankPicked) Unit else if (swapping) ActionRow {
            Action("Cancel", Modifier.weight(2f)) { ui.swapping = false; ui.swap = emptyList() }
            Action(if (ui.swap.isEmpty()) tr("Choose tiles to swap") else tr(GameBoards.plural(ui.swap.size, "Swap 1 tile", "Swap {0} tiles"), ui.swap.size), Modifier.weight(3f), primary = true, enabled = ui.swap.isNotEmpty()) { move(GameBoards.wordsSwap(shown, ui.swap)) }
        } else ActionRow {
            // Only what makes sense now: nothing placed -> Swap, Pass, Shuffle; tiles placed -> Undo, Clear and the one primary Send move.
            if (ui.parts.isEmpty()) {
                Action("Swap", Modifier.weight(1f), enabled = board.optBoolean("can_swap")) { ui.swapping = true; ui.sel = null }
                Action("Pass", Modifier.weight(1f)) { confirmPass = true }
                Action("Shuffle", Modifier.weight(1f), enabled = shown.size > 1) { setOrder(shown.shuffled()) }
            } else {
                Action("Undo", Modifier.weight(1f)) { ui.preview(g, ui.parts.dropLast(1), error) }
                Action("Clear", Modifier.weight(1f)) { ui.preview(g, emptyList(), error) }
                Action("Send move", Modifier.weight(1.6f), primary = true, enabled = ok) { move(GameBoards.join(ui.parts)) }
            }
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
        val centre = if (snap != null) cellCentre(snap, size, r, ui.zoom) else Offset(ui.pointer.x, ui.pointer.y - lift())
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

/** Where a finger is on screen (root coordinates) when it is at [local] inside the square [pos] of a board of [n] (the square is [box] big before zoom). */
private fun boardFinger(pos: Int, n: Int, ui: WordsUi, local: Offset, box: androidx.compose.ui.unit.IntSize): Offset =
    cellCentre(pos, n, ui.boardRect, ui.zoom).let { c -> Offset(GameBoards.fingerAxis(c.x, local.x, box.width.toFloat(), ui.zoom.zoom), GameBoards.fingerAxis(c.y, local.y, box.height.toFloat(), ui.zoom.zoom)) }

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
    val back = { val inner = GameFx.back; if (inner != null) inner() else onDone() }
    Dialog(onDismissRequest = back, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize(), color = cs.background) {
            Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                // The same bar as every other sub-page: back arrow and the title (the versus card names the opponent).
                Row(Modifier.fillMaxWidth().statusBarsPadding().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = back) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                    Text(g.name, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                    IconButton(onClick = { info = true }) { Icon(Icons.Default.Info, "How to play") }
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, "More") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            if (g.status == "offered") DropdownMenuItem(text = { Text("Take it back") }, onClick = { menu = false; act("resign", "") })
                            if (g.sendAgain && g.status != "elsewhere") DropdownMenuItem(text = { Text("Send again") }, onClick = { menu = false; act("again", "") })
                            if (!g.finished && g.status != "invited" && g.status != "offered") DropdownMenuItem(text = { Text("Give up", color = cs.error) }, onClick = { menu = false; sure = true })
                        }
                    }
                }
                if (LocalConfiguration.current.screenHeightDp >= 500) Versus(g, can)
                // Lying down the board takes the whole height: what is under it is reached by scrolling.
                val scroll = g.game == "four" || g.game == "rps" || LocalConfiguration.current.screenHeightDp < 500
                // Four in a row sits in the middle of the height that is left (and scrolls when the screen is small).
                androidx.compose.foundation.layout.BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                androidx.compose.runtime.CompositionLocalProvider(LocalBoardHeight provides maxHeight) {
                Column(
                    Modifier.fillMaxWidth().then(if (scroll) Modifier.heightIn(min = maxHeight).verticalScroll(rememberScrollState()) else Modifier.fillMaxHeight()),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = if (g.game == "four") Arrangement.spacedBy(8.dp, Alignment.CenterVertically) else Arrangement.spacedBy(8.dp),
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
                    if (g.sendAgain && !g.finished && g.status != "elsewhere") OutlinedButton(onClick = { act("again", "") }, Modifier.heightIn(min = 48.dp)) { Text("Send again") }
                }
                }
                }
                // Above the system's navigation bar (three buttons or gesture line), or the buttons hide behind it.
                Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    g.warning?.let { Text(it, color = cs.error) }
                    error?.let { Text(it, color = cs.error) }
                    if (g.status == "invited") Row(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        OutlinedButton(onClick = { act("decline", "") }, Modifier.weight(1f).heightIn(min = 52.dp)) { Text("No thanks") }
                    }
                    if (g.finished) Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(onClick = { onAgain(g.game) }, Modifier.weight(1f).heightIn(min = 52.dp)) { Text("Play again") }
                        OutlinedButton(onClick = { act("remove", ""); onDone() }, Modifier.weight(1f).heightIn(min = 52.dp)) { Text("Remove from the list") }
                    }
                }
            }
        }
    }
    if (info) EditSheet(tr("How to play"), { info = false }) {
        Text(g.rules, style = MaterialTheme.typography.bodyLarge)
    }
    if (sure) AlertDialog(
        onDismissRequest = { sure = false },
        title = { Text("Give up this game?") },
        confirmButton = { TextButton(onClick = { sure = false; act("resign", "") }) { Text("Give up") } },
        dismissButton = { TextButton(onClick = { sure = false }) { Text("Cancel") } },
    )
}
