package dk.maarse.app.ui

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.view.ViewGroup
import android.view.WindowManager
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text as RawText
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LocalLifecycleOwner
import dk.maarse.app.CarMap
import dk.maarse.app.Cmd
import dk.maarse.app.Conn
import dk.maarse.app.JourneyRules
import dk.maarse.app.KnownNodes
import dk.maarse.app.Node
import dk.maarse.app.PositionSource
import dk.maarse.app.Sight
import dk.maarse.app.SightRules
import dk.maarse.app.SignalRules
import dk.maarse.app.SignalTools
import dk.maarse.app.tr
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

// Sight (You > Tools): the camera bearing view. Four steps on one page: all around me, one radio,
// take a bearing, where it is. docs/user/sight.md.

private val ACCENT = Color(0xFF7FD1A5)
private val ROUGH = Color(0xFFF0A93A)
private val PANEL = Color(0xD9111412)
private val PANEL_TEXT = Color(0xFFE2E6E3)
private val PANEL_MUTED = Color(0xFFB4BCB7)

@Composable
private fun Lead(text: String) = Text(text, Modifier.padding(horizontal = 20.dp, vertical = 6.dp), style = MaterialTheme.typography.bodyLarge)

@Composable
private fun Muted(text: String) =
    Text(text, Modifier.padding(horizontal = 20.dp, vertical = 2.dp), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
private fun Warn(text: String) = Text(text, Modifier.padding(horizontal = 20.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.error)

@Composable
private fun Big(text: String, enabled: Boolean = true, onClick: () -> Unit) {
    Button(onClick, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).heightIn(min = 52.dp), enabled = enabled) {
        Text(text, style = MaterialTheme.typography.titleMedium)
    }
}

@Composable
private fun Second(text: String, onClick: () -> Unit) {
    OutlinedButton(onClick, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp).heightIn(min = 48.dp)) { Text(text) }
}

@Composable
private fun Fact(name: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 3.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(name, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 12.dp))
        Text(value, textAlign = TextAlign.End, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun Pick(title: String, note: String, onClick: () -> Unit) {
    Row(
        Modifier.padding(horizontal = 16.dp, vertical = 3.dp).fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(14.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer).clickable(onClick = onClick).padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RawText(title, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
        Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

private fun nameOf(addr: String) = friendlyName(Node.label(addr))

private fun distanceWords(s: SightRules.Seen): String = when {
    s.vague -> tr("somewhere near you")
    s.spot.radiusM > 0 -> tr("about {0}", SignalRules.distanceText(s.distM))
    else -> SignalRules.distanceText(s.distM)
}

private fun turnWords(t: SightRules.Turn) = when (t.side) {
    SightRules.Side.ON -> tr("On target")
    SightRules.Side.LEFT -> tr("{0}° left", t.deg)
    SightRules.Side.RIGHT -> tr("{0}° right", t.deg)
}

/** What the camera shows; a plain sky and ground without a camera. */
@Composable
private fun CameraPreview(allowed: Boolean, modifier: Modifier) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val usable = allowed && remember { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    // Preview only: no use case that captures or analyses a picture is switched on, so nothing is stored or sent.
    val controller = remember { LifecycleCameraController(context).apply { setEnabledUseCases(0) } }
    var failed by remember { mutableStateOf(false) }
    DisposableEffect(owner, usable) {
        if (usable) failed = runCatching {
            controller.cameraSelector = CameraSelector.DEFAULT_BACK_CAMERA
            controller.bindToLifecycle(owner)
        }.isFailure
        onDispose { controller.unbind() }
    }
    if (!usable || failed) {
        Column(modifier) {
            Box(Modifier.weight(1f).fillMaxWidth().background(Color(0xFF5F7F99)))
            Box(Modifier.weight(1f).fillMaxWidth().background(Color(0xFF2E3F31)))
        }
        return
    }
    // TextureView mode, so that the markers are drawn over the picture and clipping works.
    AndroidView({
        PreviewView(it).apply { implementationMode = PreviewView.ImplementationMode.COMPATIBLE; this.controller = controller }
    }, modifier)
}

/** A compass strip: the directions in view, with a mark in the middle. */
@Composable
private fun CompassStrip(heading: Double, fov: Double, width: Float, modifier: Modifier) {
    Box(modifier.fillMaxWidth().height(44.dp).clip(RoundedCornerShape(14.dp)).background(PANEL)) {
        for (deg in 0 until 360 step 15) {
            val x = SightRules.screenX(deg.toDouble(), heading, fov, width) ?: continue
            val name = if (deg % 45 == 0) SightRules.windShort(deg.toDouble()) else if (deg % 30 == 0) "$deg°" else "·"
            RawText(name, Modifier.offset { IntOffset(x.roundToInt() - 20.dp.roundToPx(), 6.dp.roundToPx()) }.width(40.dp),
                color = PANEL_TEXT, textAlign = TextAlign.Center, fontWeight = if (deg % 45 == 0) FontWeight.Bold else FontWeight.Normal, fontSize = 13.sp)
        }
        Box(Modifier.align(Alignment.BottomCenter).width(2.dp).height(14.dp).background(ACCENT))
    }
}

@Composable
private fun MarkerBox(name: String, distance: String, rough: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val colour = if (rough) ROUGH else ACCENT
    Column(
        modifier.clip(RoundedCornerShape(12.dp)).background(PANEL).clickable(onClick = onClick)
            .drawBehind {
                // A dashed edge: the position is only rough.
                drawRoundRect(colour, cornerRadius = CornerRadius(12.dp.toPx()),
                    style = Stroke(2.dp.toPx(), pathEffect = if (rough) PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx())) else null))
            }
            .padding(horizontal = 8.dp, vertical = 5.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        RawText(name, color = PANEL_TEXT, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp)
        RawText(distance, color = PANEL_MUTED, maxLines = 1, fontSize = 12.sp)
    }
}

private const val MARKER_DP = 140

/**
 * The camera over the whole screen with the compass strip and the markers; the menus lie on top. [top] is drawn
 * under the compass strip, [bottom] along the lower edge (on the right in landscape when [side] is set).
 */
@Composable
private fun FullScene(
    camera: Boolean, facing: Sight.Facing?, seen: List<SightRules.Seen>, onPick: (String) -> Unit, onBack: () -> Unit,
    side: Boolean = false, top: @Composable () -> Unit = {}, middle: @Composable () -> Unit = {}, bottom: @Composable () -> Unit,
) {
    Dialog(onBack, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        val view = LocalView.current
        LaunchedEffect(window) {
            val w = window ?: return@LaunchedEffect
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            w.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            WindowCompat.getInsetsController(w, view).run {
                systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                hide(WindowInsetsCompat.Type.systemBars())
            }
        }
        val context = LocalContext.current
        BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
            CameraPreview(camera, Modifier.fillMaxSize())
            val width = constraints.maxWidth.toFloat()
            val height = constraints.maxHeight.toFloat()
            val landscape = width > height
            val beside = side && landscape
            val density = LocalDensity.current
            // Where the menu begins: markers stay above it.
            var menu by remember { mutableIntStateOf(0) }
            if (facing != null) {
                val fov = remember(width, height) { Sight.cameraFov(context, width.toDouble() / height) }
                val half = with(density) { (MARKER_DP / 2).dp.toPx() }
                val step = with(density) { 56.dp.toPx() }
                val start = height * if (landscape) 0.24f else 0.22f
                val floor = if (beside) height else height - menu
                val rows = ((floor - start) / step).toInt().coerceIn(1, 4)
                // Markers follow the horizon as the phone tips up and down.
                val tilt = with(density) { ((-facing.pitch).coerceIn(-30.0, 30.0).toFloat() * 3).dp.toPx() }
                val taken = Array(rows) { mutableListOf<Float>() }
                var left: SightRules.Seen? = null
                var right: SightRules.Seen? = null
                for (s in seen) {
                    if (s.vague) continue
                    val x = SightRules.screenX(s.bearing, facing.heading, fov, width)
                    if (x == null) {
                        if (SightRules.diff(s.bearing, facing.heading) < 0) left = left ?: s else right = right ?: s
                        continue
                    }
                    val row = taken.indexOfFirst { r -> r.none { abs(it - x) < 2 * half } }
                    if (row < 0) continue
                    taken[row].add(x)
                    val y = (start + tilt + row * step).coerceIn(with(density) { 60.dp.toPx() }, maxOf(with(density) { 60.dp.toPx() }, floor - step))
                    MarkerBox(s.spot.name, distanceWords(s), s.spot.radiusM > 0,
                        Modifier.offset { IntOffset((x - half).roundToInt(), y.roundToInt()) }.width(MARKER_DP.dp)) { onPick(s.spot.addr) }
                }
                // One arrow at each edge for the nearest radio out of view, just above the menu.
                Box(Modifier.fillMaxSize().padding(bottom = if (beside) 0.dp else with(density) { menu.toDp() }, end = if (beside) SIDE_DP.dp else 0.dp)) {
                    for ((s, edge) in listOf(left to Alignment.BottomStart, right to Alignment.BottomEnd)) {
                        if (s == null) continue
                        val turn = SightRules.turn(s.bearing, facing.heading)
                        val isLeft = edge == Alignment.BottomStart
                        Column(Modifier.align(edge).padding(8.dp).width(150.dp).clip(RoundedCornerShape(14.dp)).background(PANEL)
                            .clickable { onPick(s.spot.addr) }.padding(horizontal = 10.dp, vertical = 8.dp),
                            horizontalAlignment = if (isLeft) Alignment.Start else Alignment.End) {
                            RawText(if (isLeft) "← " + s.spot.name else s.spot.name + " →", color = PANEL_TEXT, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            RawText(turnWords(turn) + " · " + distanceWords(s), color = PANEL_MUTED, fontSize = 12.sp, maxLines = 1)
                        }
                    }
                }
            }
            Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout)) {
                Column(Modifier.align(Alignment.TopStart).padding(8.dp).padding(end = if (beside) SIDE_DP.dp else 0.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(44.dp).clip(RoundedCornerShape(14.dp)).background(PANEL).clickable(onClick = onBack), contentAlignment = Alignment.Center) {
                            Icon(Icons.AutoMirrored.Outlined.ArrowBack, tr("Back"), tint = PANEL_TEXT)
                        }
                        if (facing != null) BoxWithConstraints(Modifier.padding(start = 8.dp).weight(1f)) {
                            val all = remember(width, height) { Sight.cameraFov(context, width.toDouble() / height) }
                            val strip = constraints.maxWidth.toFloat()
                            CompassStrip(facing.heading, all * strip / width, strip, Modifier)
                        }
                    }
                    top()
                }
                Box(Modifier.align(Alignment.Center).padding(end = if (beside) SIDE_DP.dp else 0.dp)) { middle() }
                Box(
                    (if (beside) Modifier.align(Alignment.CenterEnd).width(SIDE_DP.dp).fillMaxHeight() else Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                        .heightIn(max = with(density) { (height * 0.55f).toDp() }))
                        .background(PANEL).onSizeChanged { menu = it.height }.verticalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 8.dp),
                ) { Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { bottom() } }
            }
        }
    }
}

private const val SIDE_DP = 270

/** A short message over the camera. */
@Composable
private fun Note(text: String) = Text(text, Modifier.padding(top = 6.dp).clip(RoundedCornerShape(12.dp)).background(PANEL).padding(10.dp), color = ROUGH, fontSize = 13.sp)

@Composable
private fun Small(text: String, modifier: Modifier = Modifier, enabled: Boolean = true, main: Boolean = false, onClick: () -> Unit) {
    Box(modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(22.dp)).background(if (main) ACCENT else Color(0xFF243B30))
        .clickable(enabled = enabled, onClick = onClick).padding(horizontal = 14.dp, vertical = 8.dp), contentAlignment = Alignment.Center) {
        Text(text, color = (if (main) Color(0xFF00391F) else Color(0xFFCDE8D8)).copy(alpha = if (enabled) 1f else 0.4f), fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center)
    }
}

@Composable
private fun Toggle(text: String, on: Boolean, onClick: () -> Unit) {
    Box(Modifier.heightIn(min = 40.dp).clip(RoundedCornerShape(20.dp)).background(if (on) Color(0xFF1F4D36) else Color.Transparent)
        .border(1.dp, if (on) ACCENT else Color(0xFF3A423D), RoundedCornerShape(20.dp)).clickable(onClick = onClick).padding(horizontal = 14.dp, vertical = 8.dp),
        contentAlignment = Alignment.Center) { Text((if (on) "✓ " else "") + tr(text), color = PANEL_TEXT, fontSize = 14.sp) }
}

@Composable
private fun Line(name: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(name, color = PANEL_MUTED, fontSize = 13.sp, modifier = Modifier.padding(end = 10.dp))
        Text(value, color = PANEL_TEXT, fontSize = 13.sp, textAlign = TextAlign.End, modifier = Modifier.weight(1f))
    }
}

private fun timeWords(ms: Long): String = if (ms <= 0) tr("not heard by this phone") else time(ms)

private fun positionWords(spot: SightRules.Spot, publicMap: Boolean) = when {
    spot.radiusM >= 10_000 -> tr("Rough: within about 10 km")
    spot.radiusM >= 1_000 -> tr("Rough: within about 1 km")
    publicMap -> tr("From the public map")
    else -> tr("Precise, shared by the radio")
}

@Composable
fun SightPage(go: (MePage) -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val activity = context.activity()
    val nodes by Node.nodes.collectAsState()
    Node.nicknames.collectAsState().value
    val known by KnownNodes.list.collectAsState()
    val me by Node.me.collectAsState()
    val stats by Node.stats.collectAsState()
    val conn by Node.conn.collectAsState()
    val saved by Sight.bearings.collectAsState()
    val sweep by SignalTools.sweep.collectAsState()
    val note by SignalTools.note.collectAsState()

    var step by rememberSaveable { mutableStateOf("around") }
    var target by rememberSaveable { mutableStateOf("") }
    var repeaters by rememberSaveable { mutableStateOf(true) }
    var people by rememberSaveable { mutableStateOf(false) }
    var limit by rememberSaveable { mutableIntStateOf(1) }
    var details by rememberSaveable { mutableStateOf(false) }

    // The camera is asked for only here; without it the view works on a plain background.
    var camera by remember { mutableStateOf(context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    var asked by rememberSaveable { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        camera = context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    }
    val compass = remember { Sight.Compass(context) { view.display?.rotation ?: 0 } }
    val hasCompass = remember { Sight.hasCompass(context) }
    val facing by compass.facing.collectAsState()
    DisposableEffect(Unit) {
        Sight.load(context)
        KnownNodes.refresh(context)
        SignalTools.resetSweep()
        compass.start()
        view.keepScreenOn = true
        val before = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR
        if (!asked) {
            asked = true
            val want = buildList {
                if (!camera && context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) add(Manifest.permission.CAMERA)
                if (Node.prefs.usePhoneGps && !Node.hasLocation(context)) {
                    add(Manifest.permission.ACCESS_FINE_LOCATION)
                    add(Manifest.permission.ACCESS_COARSE_LOCATION)
                }
            }
            if (want.isNotEmpty()) permission.launch(want.toTypedArray())
        }
        onDispose {
            compass.stop()
            SignalTools.resetSweep()
            view.keepScreenOn = false
            if (before != null) activity.requestedOrientation = before
        }
    }
    // The radio's own position is in its status, which costs no airtime.
    LaunchedEffect(conn.state) { while (conn.state == Conn.State.ONLINE) { Node.send(Cmd.getStats()); delay(5_000) } }

    val phone = rememberPhonePosition()?.let { CarMap.Geo(it.latitude, it.longitude) }
    val fix = PositionSource.choose(PositionSource.radio(stats), phone, Node.prefs.usePhoneGps)
    val here = fix?.at
    LaunchedEffect(here == null) { here?.let { compass.setPosition(it) } }

    val spots = buildList {
        for (n in nodes.values) {
            if (n.addr == me?.addr || n.lat == null || n.lon == null) continue
            add(SightRules.Spot(n.addr, nameOf(n.addr), if (kindOf(n) == NodeKind.REPEATER) SightRules.Kind.REPEATER else SightRules.Kind.PERSON,
                CarMap.Geo(n.lat, n.lon), SightRules.radiusOf(n.prec), n.lastHeard))
        }
        for (k in known) {
            if (k.addr == me?.addr || nodes[k.addr]?.lat != null) continue
            add(SightRules.Spot(k.addr, k.name.ifBlank { nameOf(k.addr) }, SightRules.Kind.REPEATER, CarMap.Geo(k.lat, k.lon), 0.0, k.lastSeenMs))
        }
    }
    // Radios we found ourselves from bearings are shown too, as rough places.
    val found = saved.groupBy { it.target }.mapNotNull { (addr, list) ->
        (SightRules.cross(list) as? SightRules.Cross.Found)?.takeIf { spots.none { it.addr == addr } }
            ?.let { SightRules.Spot(addr, list.last().name, SightRules.Kind.REPEATER, it.at, it.radiusM) }
    }
    val every = spots + found

    BackHandler(enabled = step != "around") {
        SignalTools.resetSweep()
        step = "around"
    }

    val noPosition = if (here != null) "" else tr(
        if (!Node.prefs.usePhoneGps) "No position. \"Use the phone's GPS\" is switched off under Name and position, and the radio has no GPS fix."
        else if (!Node.hasLocation(context)) "No position. Allow location for Må:rse, or use a radio with GPS."
        else "No position yet. Go outside, away from walls, and wait a moment."
    )
    val unsure = facing?.poor == true
    val warnings: @Composable () -> Unit = {
        if (unsure) Note("The compass is unsure. Move the phone in a figure of eight, away from metal and magnets.")
        if (noPosition.isNotEmpty()) Note(noPosition)
    }
    val max = if (limit == 0) 20_000.0 else null
    val seen = here?.let { SightRules.around(it, every, repeaters, people, max) } ?: emptyList()
    val chosen = every.firstOrNull { it.addr == target }

    // With a compass the two camera views take the whole screen.
    if (hasCompass && step == "around") {
        val f = facing
        val inView = if (f == null) 0 else seen.count { !it.vague && abs(SightRules.diff(it.bearing, f.heading)) <= 28 }
        FullScene(camera, f, seen, { target = it; step = "one" }, { go(MePage.EXPERIMENTAL) }, top = {
            warnings()
            if (details) Column(Modifier.padding(top = 6.dp).width(280.dp).clip(RoundedCornerShape(12.dp)).background(PANEL).padding(10.dp)) {
                f?.let {
                    Line("Facing", tr("{0}° from north", it.heading.roundToInt()))
                    it.errorDeg?.let { e -> Line("Compass error", tr("about {0}°", e.roundToInt())) }
                }
                fix?.let { Line("Your position", tr(if (it.from == PositionSource.From.RADIO) "From the radio's GPS" else "From the phone's GPS")) }
                Text("Directions are from true north. The camera picture is only shown, never saved or sent.", color = PANEL_MUTED, fontSize = 12.sp)
            }
        }) {
            Text(tr("{0} in view · {1} around you", inView, seen.size), color = PANEL_TEXT, fontWeight = FontWeight.Bold)
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Toggle("Repeaters", repeaters) { repeaters = !repeaters }
                Toggle("People", people) { people = !people }
                Toggle("Within 20 km", limit == 0) { limit = 1 - limit }
                Toggle("Details", details) { details = !details }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Small("Choose one to find", Modifier.weight(1f), enabled = seen.isNotEmpty(), main = true) { step = "list" }
                Small("Find one without a position", Modifier.weight(1f)) { step = "pick" }
                if (saved.isNotEmpty()) Small("Saved bearings", Modifier.weight(1f)) { step = "where"; target = saved.last().target }
            }
        }
        return
    }
    if (hasCompass && step == "one" && chosen != null && here != null) {
        val s = SightRules.see(here, chosen)
        val f = facing
        FullScene(camera, f, listOf(s), {}, { step = "around" }, side = true, top = warnings, middle = {
            if (f != null && !s.vague) {
                val turn = SightRules.turn(s.bearing, f.heading, f.errorDeg ?: 0.0)
                Column(Modifier.clip(RoundedCornerShape(20.dp)).background(PANEL).padding(horizontal = 18.dp, vertical = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    RawText(if (turn.side == SightRules.Side.ON) tr("On target") else tr(if (turn.side == SightRules.Side.LEFT) "Turn left {0}°" else "Turn right {0}°", turn.deg),
                        color = ACCENT, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.ExtraBold)
                    RawText(tr("bearing {0}°", s.bearing.roundToInt()) + if (turn.side == SightRules.Side.ON) " · " + tr("within compass error") else "",
                        color = PANEL_MUTED, fontSize = 13.sp)
                }
            }
        }) {
            RawText(chosen.name, color = PANEL_TEXT, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            RawText(distanceWords(s), color = PANEL_TEXT, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.ExtraBold)
            if (s.vague) Text("You are inside the area this position stands for, so there is no direction to show.", color = ROUGH, fontSize = 13.sp)
            else Line("Direction", tr("{0}, {1}°", tr(SightRules.windWord(s.bearing)), s.bearing.roundToInt()))
            val guessed = found.any { it.addr == target }
            Line("Position", if (guessed) tr("Worked out from your bearings") else positionWords(chosen, nodes[chosen.addr]?.lat == null))
            Line("Last heard", timeWords(chosen.lastHeard))
            val snr = snrOf(chosen.addr)
            Line("Signal here", if (snr == null) tr("Not heard directly") else SignalRules.word(SignalRules.percent(snr, Node.radio.value?.sf ?: SignalRules.SF)))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Small("Measure signal this way", Modifier.weight(1f), main = true) { go(if (SignalTools.isFixed(chosen.addr)) MePage.X_AIM else MePage.X_FOX) }
                Small("Show all around me", Modifier.weight(1f)) { step = "around" }
            }
        }
        return
    }

    Column(Modifier.fillMaxWidth()) {
        if (!hasCompass) Warn("This phone has no compass. Directions are given as words and degrees, not on the picture.")
        else if (unsure) Warn("The compass is unsure. Move the phone in a figure of eight, away from metal and magnets.")
        if (noPosition.isNotEmpty()) Warn(noPosition)
        when (step) {
            "around" -> {
                Text(tr("{0} around you", seen.size), Modifier.padding(horizontal = 20.dp, vertical = 6.dp), fontWeight = FontWeight.Bold)
                Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(repeaters, { repeaters = !repeaters }, { Text("Repeaters") })
                    FilterChip(people, { people = !people }, { Text("People") })
                    FilterChip(limit == 0, { limit = 1 - limit }, { Text("Within 20 km") })
                }
                seen.take(30).forEach { s ->
                    Pick(s.spot.name, distanceWords(s) + " · " + SightRules.windShort(s.bearing)) { target = s.spot.addr; step = "one" }
                }
                Second("Find one without a position") { step = "pick" }
                if (saved.isNotEmpty()) Second("Saved bearings") { step = "where"; target = saved.last().target }
            }
            "list" -> {
                Lead("Choose the radio to find.")
                val seen = here?.let { SightRules.around(it, every, true, true, null) } ?: emptyList()
                seen.take(60).forEach { s -> Pick(s.spot.name, distanceWords(s)) { target = s.spot.addr; step = "one" } }
                if (seen.isEmpty()) Muted("No radio with a known position yet.")
            }
            "one" -> {
                if (chosen == null || here == null) Muted("Nothing to point at yet.")
                else {
                    val s = SightRules.see(here, chosen)
                    RawText(chosen.name, Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.titleLarge)
                    RawText(distanceWords(s), Modifier.padding(horizontal = 20.dp, vertical = 4.dp), style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.ExtraBold)
                    if (!s.vague) Fact("Direction", tr("{0}, {1}°", tr(SightRules.windWord(s.bearing)), s.bearing.roundToInt()))
                    Fact("Position", if (found.any { it.addr == target }) tr("Worked out from your bearings") else positionWords(chosen, nodes[chosen.addr]?.lat == null))
                    Fact("Last heard", timeWords(chosen.lastHeard))
                    Big("Measure signal this way") { go(if (SignalTools.isFixed(chosen.addr)) MePage.X_AIM else MePage.X_FOX) }
                    Second("Show all around me") { step = "around" }
                }
            }
            "pick" -> {
                Lead("Choose a radio that has no position. You find the direction by turning with your radio.")
                val have = spots.map { it.addr }.toSet()
                val without = nodes.keys.filter { it != me?.addr && it !in have }
                    .sortedWith(compareByDescending<String> { SignalTools.isFixed(it) }.thenBy { nameOf(it).lowercase() })
                without.take(40).forEach { addr ->
                    Pick(nameOf(addr), if (SignalTools.isFixed(addr)) "Repeater" else "Radio") { SignalTools.resetSweep(); target = addr; step = "sweep" }
                }
                if (without.isEmpty()) Muted("Every radio you have heard has a position.")
            }
            "sweep" -> SweepStep(target, sweep, note, facing, here, hasCompass) { step = it }
            "where" -> WhereStep(target, saved, here, { target = it }) { step = it }
        }
    }
}

@Composable
private fun SweepStep(target: String, sweep: SignalTools.SweepView?, note: String, facing: Sight.Facing?, here: CarMap.Geo?, hasCompass: Boolean, go: (String) -> Unit) {
    val context = LocalContext.current
    val saved by Sight.bearings.collectAsState()
    val v = sweep?.takeIf { it.target == target }
    val number = saved.count { it.target == target } + 1
    RawText(tr("Find {0}", nameOf(target)), Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.ExtraBold)
    Lead("Hold the phone and your radio close to your chest and turn slowly. Wait for each slice to fill.")
    val problem = note.ifEmpty { if (v == null) SignalTools.blocked(context, true) else "" }
    if (problem.isNotEmpty()) Warn(problem)
    if (!hasCompass) { Warn("A bearing needs a compass, which this phone does not have."); return }
    val start = { here?.let { SignalTools.startSweep(context, target, it) }; Unit }
    if (v == null) {
        Big("Start", enabled = here != null && SignalTools.blocked(context, true).isEmpty(), onClick = start)
        Muted("It takes about two or three minutes. The radio asks at most every 10 seconds.")
        return
    }
    val done = v.cells.count { it != null }
    val heading = facing?.heading
    val status = when {
        !v.running -> if (done == SightRules.SECTORS) tr("All 12 done") else tr("Stopped · {0} of 12 done", done)
        v.pending != null -> tr("Hold still · {0} of 12 done", done)
        heading == null -> tr("{0} of 12 done", done)
        else -> tr(when (SightRules.turnTo(v.cells, heading)) {
            SightRules.Side.ON -> "Hold still · {0} of 12 done"
            SightRules.Side.LEFT -> "Turn left · {0} of 12 done"
            SightRules.Side.RIGHT -> "Turn right · {0} of 12 done"
        }, done)
    }
    RawText(status, Modifier.fillMaxWidth().padding(4.dp), textAlign = TextAlign.Center, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
    Slices(v, heading)
    if (v.mute) Warn("The radio does not reply. Is it still connected?")
    if (v.error.isNotEmpty()) Warn(v.error)
    val e = v.estimate
    val strongest = v.cells.withIndex().filter { it.value?.score != null }.maxByOrNull { it.value!!.score!! }
    Card2(Modifier.padding(vertical = 4.dp)) {
        if (e is SightRules.Estimate.Direction) {
            Text(tr("Strongest so far: {0}, about {1}°", tr(SightRules.windWord(e.deg)), e.deg.roundToInt()), fontWeight = FontWeight.Bold)
            Muted(tr("Rough: could be {0}° to either side.", e.half))
        } else if (e is SightRules.Estimate.NoDirection) Text("The signal is about the same all round. No direction to tell from here: try another spot.")
        else if (strongest != null) {
            Text(tr("Strongest so far: {0}, about {1}°", tr(SightRules.windWord(strongest.index * 30.0)), strongest.index * 30))
        } else Text(if (done > 0) "No answer yet from any direction." else "Nothing measured yet.")
    }
    val moved = here != null && SignalRules.metres(v.from, here) > 50
    if (moved) Warn("You moved while turning. A bearing is for one spot: start again.")
    if (!v.running && e !is SightRules.Estimate.Direction) Muted("Not enough for a bearing. Start again, or move somewhere more open.")
    Big(tr("Save bearing {0}", number), enabled = e is SightRules.Estimate.Direction && !moved) {
        val d = e as SightRules.Estimate.Direction
        Sight.add(context, SightRules.Bearing(target, nameOf(target), v.from, d.deg, d.half, System.currentTimeMillis()))
        SignalTools.resetSweep()
        go("where")
    }
    Second(if (v.running) "Stop" else "Start again") {
        if (v.running) SignalTools.stop() else { SignalTools.resetSweep(); start() }
    }
}

/** Twelve slices around a circle, north at the top: filled by how strong it was, a cross where nothing answered. */
@Composable
private fun Slices(v: SignalTools.SweepView, heading: Double?) {
    val empty = MaterialTheme.colorScheme.surfaceContainerHighest
    val silent = MaterialTheme.colorScheme.outline
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(Modifier.padding(horizontal = 60.dp, vertical = 8.dp).fillMaxWidth().aspectRatio(1f)) {
        val c = center
        val r = size.minDimension / 2
        for (i in 0 until SightRules.SECTORS) {
            val cell = v.cells[i]
            val colour = when {
                cell == null -> if (v.pending == i) ROUGH else empty
                cell.score == null -> silent
                else -> ACCENT.copy(alpha = 0.25f + 0.75f * cell.score / 100f)
            }
            drawArc(colour, i * 30f - 105f + 1f, 28f, true, Offset(c.x - r, c.y - r), Size(2 * r, 2 * r))
            if (cell != null && cell.score == null) {
                val a = Math.toRadians(i * 30.0)
                val x = c.x + (r * 0.7f * sin(a)).toFloat()
                val y = c.y - (r * 0.7f * cos(a)).toFloat()
                val d = 6.dp.toPx()
                drawLine(ink, Offset(x - d, y - d), Offset(x + d, y + d), 2.dp.toPx())
                drawLine(ink, Offset(x - d, y + d), Offset(x + d, y - d), 2.dp.toPx())
            }
        }
        if (heading != null) {
            val a = Math.toRadians(heading)
            drawLine(ink, c, Offset(c.x + (r * sin(a)).toFloat(), c.y - (r * cos(a)).toFloat()), 3.dp.toPx())
        }
    }
    Muted("North is at the top. The line is where you face; a cross means no answer from that way.")
}

@Composable
private fun WhereStep(target: String, saved: List<SightRules.Bearing>, here: CarMap.Geo?, choose: (String) -> Unit, go: (String) -> Unit) {
    val context = LocalContext.current
    val targets = saved.map { it.target }.distinct()
    val addr = if (target in targets) target else targets.lastOrNull()
    if (addr == null) { Muted("No saved bearings."); Second("Show all around me") { go("around") }; return }
    if (targets.size > 1) ChipRow(targets.map { a -> saved.last { it.target == a }.name }, targets.indexOf(addr), onSelect = { choose(targets[it]) })
    val list = saved.filter { it.target == addr }
    val name = list.last().name
    val c = SightRules.cross(list)
    val result = c as? SightRules.Cross.Found
    RawText(if (result != null) tr("{0} is about here", name) else name, Modifier.padding(horizontal = 20.dp, vertical = 4.dp),
        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.ExtraBold)
    when (c) {
        SightRules.Cross.NeedTwo -> Lead("One bearing gives only a line. Take another from a spot well to the side.")
        SightRules.Cross.SameSpot -> Lead("The bearings were taken from the same spot. Walk or drive some way to the side and take another.")
        SightRules.Cross.Parallel -> Lead("The bearings run nearly side by side and do not cross. Take one from a spot well to the side.")
        SightRules.Cross.NoMeet -> Lead("The bearings do not meet. One of them is probably wrong: delete it and measure again.")
        is SightRules.Cross.Found -> {}
    }
    val reach = list.maxOf { b -> result?.let { SignalRules.metres(b.from, it.at) * 1.3 } ?: 3000.0 }
    val points = list.mapIndexed { i, b -> MapPoint("spot$i", tr("Spot {0}", i + 1), PKind.PERSON, b.from.lat, b.from.lon) } +
        listOfNotNull(result?.let { MapPoint("found", tr("about here"), PKind.REPEATER, it.at.lat, it.at.lon, radiusM = it.radiusM) })
    val lines = list.map { Triple(it.from, SightRules.along(it.from, it.deg, reach), JourneyRules.Line.RADIO) }
    MapArea(points, points, null, {}, Modifier.fillMaxWidth().height(320.dp), emptyList(), legs = lines)
    if (result != null) {
        if (here != null) Fact("From you", tr("about {0}, {1}", SignalRules.distanceText(SignalRules.metres(here, result.at)), tr(SightRules.windWord(SightRules.bearing(here, result.at)))))
        Fact("Uncertainty", tr("about {0}", SignalRules.distanceText(result.radiusM)))
    }
    Fact("Based on", tr(if (list.size == 1) "1 bearing" else "{0} bearings", list.size))
    Muted("A spot well to the side makes the area smaller. Walls, hills and reflections can mislead. Saved on this phone only.")
    Big(if (list.size < 2) "Add a second bearing" else "Add another bearing") { choose(addr); SignalTools.resetSweep(); go("sweep") }
    Second("Show all around me") { go("around") }
    list.forEachIndexed { i, b ->
        Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            RawText(tr("Spot {0}", i + 1) + " · " + tr("{0}°, ±{1}°", b.deg.roundToInt(), b.half) + " · " + time(b.at), Modifier.weight(1f))
            TextButton({ Sight.delete(context, b.at) }) { Text("Delete") }
        }
    }
}
