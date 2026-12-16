@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dk.maarse.app.ui

import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.Icons
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import dk.maarse.app.KnownNodes
import dk.maarse.app.AprsStations
import androidx.compose.ui.platform.LocalContext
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.viewinterop.AndroidView
import dk.maarse.app.CarMap
import dk.maarse.app.Coverage
import dk.maarse.app.WarDrive
import dk.maarse.app.Mapping
import dk.maarse.app.History
import dk.maarse.app.JourneyRules
import dk.maarse.app.OfflineMap
import dk.maarse.app.SharedMap
import dk.maarse.app.Node
import dk.maarse.app.Sensors
import dk.maarse.app.tr
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/** What is drawn on the map. */
internal enum class PKind { PERSON, REPEATER, SENSOR, NODE, APRS }

internal data class MapPoint(
    val id: String, val name: String, val kind: PKind, val lat: Double, val lon: Double,
    val hops: Int? = null, val heard: Long = 0, val state: Int = 0, val value: String = "",
    /** How far off a shared position may be, in metres (a friend who shares roughly): drawn as a circle. */
    val radiusM: Double = 0.0,
)

internal val MAP_FILTERS = listOf("All", "People", "Repeaters", "Sensors")
private val NICE_KM = doubleArrayOf(0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0)

/**
 * The Map place: an offline grid, no tiles and no internet. Only nodes that share a position are drawn
 * (a dot is a person, a rounded square a repeater, a teal square a sensor). Tap one to see who it is.
 * `onNode` opens a person or repeater, `onSensor` a sensor, `onMessage` starts a chat (card button, optional).
 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun MapScreen(onNode: (String) -> Unit, onSensor: (String) -> Unit = {}, onMessage: ((String) -> Unit)? = null, onWarDriving: () -> Unit = {}) {
    val nodes by Node.nodes.collectAsState()
    Node.nicknames.collectAsState().value
    val sensors by Sensors.list.collectAsState()
    LaunchedEffect(Unit) { Sensors.refresh() }
    var filter by remember { mutableIntStateOf(0) }
    var selected by remember { mutableStateOf<String?>(null) }
    var choosingMap by remember { mutableStateOf(false) }
    var find by remember { mutableStateOf("") }
    var layersOpen by remember { mutableStateOf(false) }
    var showCells by rememberSaveable { mutableStateOf(true) }
    var showRoute by rememberSaveable { mutableStateOf(true) }
    val sensorNodes = (sensors ?: emptyList()).map { it.node }.toSet()
    // APRS stations heard by the host's gateway: a layer of its own, on by default only when the gateway is on.
    val aprsContext = LocalContext.current
    LaunchedEffect(Unit) { AprsStations.load(aprsContext); while (true) { AprsStations.refresh(); kotlinx.coroutines.delay(30_000) } }
    val aprsList by AprsStations.list.collectAsState()
    val aprsGateway by AprsStations.gateway.collectAsState()
    val aprsChoice by AprsStations.choice.collectAsState()
    val aprsOn = aprsChoice ?: aprsGateway

    val known by KnownNodes.list.collectAsState()
    val knownContext = LocalContext.current
    LaunchedEffect(Unit) { KnownNodes.refresh(knownContext) }
    val stats by Node.stats.collectAsState()
    val phone = rememberPhonePosition()?.let { CarMap.Geo(it.latitude, it.longitude) }
    val base = buildList {
        // Our own GPS position, exact (a fix from the radio), is drawn as "You".
        val glat = stats[116]; val glon = stats[117]
        if (glat != null && glon != null && (glat != 0 || glon != 0)) add(MapPoint("me", tr("You (GPS)"), PKind.PERSON, glat / 1e7, glon / 1e7, value = "The radio's position"))
        // Without a radio fix the phone's position stands in, if the person allows it.
        else phone?.let { add(MapPoint("me", tr("You (phone)"), PKind.PERSON, it.lat, it.lon, value = "This phone's position")) }
        for (n in nodes.values) {
            if (n.lat == null || n.lon == null || n.addr in sensorNodes) continue
            add(MapPoint(n.addr, friendlyName(Node.label(n.addr)), when (kindOf(n)) { NodeKind.PERSON -> PKind.PERSON; NodeKind.REPEATER -> PKind.REPEATER; NodeKind.UNKNOWN -> PKind.NODE }, n.lat!!, n.lon!!, n.hops, n.lastHeard,
                value = if (kindOf(n) == NodeKind.PERSON) sharedHow(n.prec) else "", radiusM = shareRadius(n.prec)))
        }
        // Fixed repeaters the shared server knows a position for, when our own list has none for them.
        for (k in known) {
            if (nodes[k.addr]?.lat != null) continue
            add(MapPoint(k.addr, k.name.ifBlank { friendlyName(Node.label(k.addr)) }, PKind.REPEATER, k.lat, k.lon, null, k.lastSeenMs))
        }
        for (s in sensors ?: emptyList()) {
            val e = nodes[s.node] ?: continue
            if (e.lat == null || e.lon == null) continue
            val lead = s.channels.firstOrNull { it.value != null }
            add(MapPoint(s.node, s.title, PKind.SENSOR, e.lat!!, e.lon!!, e.hops, e.lastHeard,
                state = if (s.alarm != null) 2 else if (s.quiet) 1 else 0,
                value = if (s.quiet) "quiet" else lead?.let { it.value?.let { v -> (if (abs(v) >= 1000) v.toLong().toString() else "%.1f".format(v).removeSuffix(".0")) + if (it.unit.isNotBlank()) " " + it.unit else "" } } ?: ""))
        }
    }
    val aprsPoints = if (aprsOn) aprsList.map { MapPoint("aprs:" + it.call, it.call, PKind.APRS, it.lat, it.lon, value = it.comment, state = if (it.via == "vhf") 1 else 0, heard = it.fetchedMs - it.ageS * 1000) } else emptyList()
    val all = base + aprsPoints
    val shown = all.filter { it.kind == PKind.APRS || filter == 0 || (filter == 1 && it.kind == PKind.PERSON) || (filter == 2 && it.kind == PKind.REPEATER) || (filter == 3 && it.kind == PKind.SENSOR) }
    val sel = all.firstOrNull { it.id == selected }
    val noPosition = nodes.values.count { it.lat == null && it.addr !in sensorNodes }
    val coverageOn by History.coverageOn.collectAsState()
    val trip by Mapping.state.collectAsState()
    // What the war driving layer shows: what has been heard, plus this trip's silent places; and the route driven.
    val mapContext = androidx.compose.ui.platform.LocalContext.current
    val kept = remember(trip.saved, trip.quiet.size) {
        (Mapping.store(mapContext).all() + Mapping.missed(mapContext).all()).map { History.Spot(it.t, (it.lat * 1e6).toInt(), (it.lon * 1e6).toInt(), it.snr ?: CarMap.SILENT) }
    }
    val spots = History.spots.collectAsState().value + trip.quiet + kept
    val trail = trip.track

    // War driving has a view of its own: the map fills the screen, the figures sit in a panel over it.
    if (coverageOn) {
        if (choosingMap) OfflineMapDialog { choosingMap = false }
        WarMap(all, shown, filter, { filter = it; selected = null }, sel, { selected = it }, spots, trip,
            showCells, { showCells = !showCells }, showRoute, { showRoute = !showRoute },
            aprs = if (aprsGateway || aprsChoice == true) aprsOn else null, onAprs = { AprsStations.setShown(aprsContext, !aprsOn); selected = null },
            onOfflineMap = { choosingMap = true }, onClose = { History.showCoverage = false; selected = null },
            onSettings = onWarDriving, onNode = onNode, onSensor = onSensor, onMessage = onMessage)
        return
    }

    // Above the map: what is drawn. Below it: the card or hint, the legend and the one note.
    // The layers: what more is drawn, beyond the filter.
    val layerChips: @Composable () -> Unit = {
        // The coverage layer is a choice (Experimental): where the radio heard others, from the places you have been.
        // Not offered in the Simple view; once switched on it can always be switched off.
        if (SettingsView.advanced || coverageOn) androidx.compose.material3.FilterChip(coverageOn, { History.showCoverage = !coverageOn }, { Text("War driving") })
        // Amateur radio stations the APRS gateway has heard. Only shown here; nothing is sent because of it.
        if (aprsGateway || aprsChoice == true) androidx.compose.material3.FilterChip(aprsOn, { AprsStations.setShown(aprsContext, !aprsOn); selected = null }, { Text("APRS stations") })
        // The layers over the map can be switched off one by one.
        if (coverageOn) {
            androidx.compose.material3.FilterChip(showCells, { showCells = !showCells }, { Text("Cells") })
            if (showCells) LayerChip()
            androidx.compose.material3.FilterChip(showRoute, { showRoute = !showRoute }, { Text("Route") })
        }
        val offline by OfflineMap.state.collectAsState()
        androidx.compose.material3.FilterChip(false, { choosingMap = true }, { Text(if (offline.installed != null) "Offline map" else "Use without internet") })
    }
    val chips: @Composable () -> Unit = {
        // The narrow side panel wraps the chips onto more lines; on a phone standing up each row scrolls sideways.
        if (isWide()) FlowRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            MAP_FILTERS.forEachIndexed { i, name ->
                androidx.compose.material3.FilterChip(i == filter, { filter = i; selected = null }, { Text(name, maxLines = 1) })
            }
            layerChips()
        } else {
            ChipRow(MAP_FILTERS, filter, { filter = it; selected = null })
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) { layerChips() }
        }
        if (choosingMap) OfflineMapDialog { choosingMap = false }
    }
    val info: @Composable () -> Unit = {
        if (coverageOn) Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
            WarDriveStartStop(Modifier.weight(1f), onSetUp = onWarDriving)
            OutlinedButton(onClick = onWarDriving, Modifier.heightIn(min = 48.dp)) { Text("War driving settings", maxLines = 1) }
        }
        if (sel != null) PointCard(sel, onNode, onSensor, onMessage)
        else if (base.isEmpty() && aprsPoints.isEmpty()) Column(Modifier.padding(horizontal = 24.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text("No node shares a position yet", fontWeight = FontWeight.SemiBold)
            Text("A node shows up here when it shares where it is (under Name and position). Nothing is guessed.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else if (shown.isEmpty()) Text("Nothing in this filter shares a position.", Modifier.padding(horizontal = 24.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        else Text("Tap a point to see who it is and how well you hear it.", Modifier.padding(horizontal = 24.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        // Friends only appear when they have chosen to share where they are, and each decides how exactly.
        if (sel == null && (filter == 1 || base.none { it.kind == PKind.PERSON && it.id != "me" })) Text(
            "Friends show here when they share their position. Each friend chooses how exactly: precise, about 1 km (a circle) or about 10 km. Under Name and position you choose the same for yourself.",
            Modifier.padding(horizontal = 24.dp, vertical = 2.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (coverageOn) TripStatus(trip, spots)
        if (coverageOn) CoverageNote(spots)
        Legend(coverageOn, aprsOn)
        if (base.isNotEmpty() && noPosition > 0) Text(
            if (noPosition == 1) "1 node has not shared a position and is not drawn." else "$noPosition nodes have not shared a position and are not drawn.",
            Modifier.padding(horizontal = 24.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val map: @Composable (Modifier) -> Unit = { mapModifier ->
        MapArea(all, shown, selected, { selected = it }, mapModifier, if (coverageOn) spots else emptyList(), if (coverageOn) trail else emptyList(), follow = coverageOn && trip.active, cells = showCells, showRoute = showRoute)
    }
    // A wide window: the map takes the whole height and the rest stands beside it.
    if (isWide()) Row(Modifier.fillMaxSize()) {
        map(Modifier.weight(1f).fillMaxHeight())
        Column(Modifier.width(240.dp).fillMaxHeight().verticalScroll(rememberScrollState()).padding(bottom = 8.dp)) {
            chips()
            info()
        }
    } else Column(Modifier.fillMaxSize()) {
        if (choosingMap) OfflineMapDialog { choosingMap = false }
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            androidx.compose.material3.OutlinedTextField(
                find, { text ->
                    find = text
                    // One match is shown at once: its card opens under the map.
                    val hits = shown.filter { text.length >= 2 && it.name.contains(text.trim(), ignoreCase = true) }
                    selected = hits.singleOrNull()?.id
                }, Modifier.weight(1f), singleLine = true,
                placeholder = { Text("Search the map") }, leadingIcon = { androidx.compose.material3.Icon(Icons.Default.Search, null) },
                supportingText = if (find.length >= 2 && shown.none { it.name.contains(find.trim(), ignoreCase = true) }) ({ Text("Nothing found.") }) else null,
                shape = RoundedCornerShape(24.dp),
            )
            androidx.compose.material3.IconButton(onClick = { layersOpen = true }, modifier = Modifier.size(52.dp)) {
                androidx.compose.material3.Icon(Icons.Outlined.Layers, "Map layers")
            }
        }
        if (layersOpen) androidx.compose.material3.ModalBottomSheet(onDismissRequest = { layersOpen = false }, containerColor = MaterialTheme.colorScheme.surface) {
            Column(Modifier.fillMaxWidth().padding(bottom = 32.dp)) {
                Text("Show on the map", Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                ChipRow(MAP_FILTERS, filter, { filter = it; selected = null })
                FlowRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) { layerChips() }
            }
        }
        map(Modifier.weight(1f).heightIn(min = 160.dp).padding(top = 6.dp))
        Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState()).padding(bottom = 8.dp)) { info() }
    }
}

/** Where a place is on the screen. */
private interface Placement {
    fun x(lon: Double): Float
    fun y(lat: Double): Float
}

/** Where the points are in kilometres from a middle point, and how big a square of the grid is. */
private class View(val lat0: Double, val lon0: Double, val kmPerPx: Double, val step: Double, val w: Float, val h: Float) : Placement {
    private val kx = 111.32 * cos(Math.toRadians(lat0))
    override fun x(lon: Double) = (w / 2 + (lon - lon0) * kx / kmPerPx).toFloat()
    override fun y(lat: Double) = (h / 2 - (lat - lat0) * 110.57 / kmPerPx).toFloat()
}

/** The same on map tiles: the map view says what it shows. */
private fun placement(tiles: CarMap.View) = object : Placement {
    override fun x(lon: Double) = tiles.x(lon)
    override fun y(lat: Double) = tiles.y(lat)
}

/** The range walk's map: a dot in its colour for each place asked, and the repeater when it shares its position. */
@Composable
fun WalkMap(dots: List<Pair<CarMap.Geo, Color>>, repeater: Pair<String, CarMap.Geo>?, follow: Boolean, modifier: Modifier) {
    val points = repeater?.let { (name, at) -> listOf(MapPoint("repeater", name, PKind.REPEATER, at.lat, at.lon)) }.orEmpty()
    // The spots only make the map hold every dot; no cells are drawn from them.
    val spots = dots.map { History.Spot(0, (it.first.lat * 1e6).toInt(), (it.first.lon * 1e6).toInt(), 0) }
    MapArea(points, points, null, {}, modifier, spots, trail = dots.map { it.first }, follow = follow, cells = false, showRoute = false, dots = dots)
}

/**
 * The map of a message's journey: the stops with a known position, numbered like the list under it, and the way
 * between them. [ends] are the sender and the recipient.
 */
@Composable
fun JourneyMap(stops: List<Pair<String, CarMap.Geo>>, ends: Set<String>, lines: List<Triple<CarMap.Geo, CarMap.Geo, JourneyRules.Line>>, modifier: Modifier) {
    val points = stops.map { (name, at) -> MapPoint(name, name, if (name in ends) PKind.PERSON else PKind.REPEATER, at.lat, at.lon) }
    MapArea(points, points, null, {}, modifier, emptyList(), legs = lines)
}

/** The map: roads from the downloaded file or the internet, otherwise the plain grid. */
/** Zoom and follow from buttons outside the map. */
internal class MapControl {
    /** Scale used while the map follows the car. */
    var followScale = 12.0
    var zoom: (Boolean) -> Unit = {}
    var follow: () -> Unit = {}
    /** True while there are map tiles to steer; the plain grid has no buttons. */
    var available by mutableStateOf(false)
    var following by mutableStateOf(true)
}

@Composable
internal fun MapArea(all: List<MapPoint>, shown: List<MapPoint>, selected: String?, onSelect: (String?) -> Unit, modifier: Modifier, spots: List<History.Spot>, trail: List<CarMap.Geo> = emptyList(), follow: Boolean = false, cells: Boolean = true, showRoute: Boolean = true, dots: List<Pair<CarMap.Geo, Color>> = emptyList(), legs: List<Triple<CarMap.Geo, CarMap.Geo, JourneyRules.Line>> = emptyList(), control: MapControl? = null, shared: Boolean = false) {
    val offline by OfflineMap.state.collectAsState()
    if (offline.installed == null && !offline.onlineOn) {
        control?.available = false
        MapCanvas(all, shown, selected, onSelect, modifier, spots, inBox = control != null, trail = trail, cells = cells, showRoute = showRoute, dots = dots, legs = legs, shared = shared)
        return
    }
    val reach = with(LocalDensity.current) { 40.dp.toPx() }
    val shownNow by rememberUpdatedState(shown)
    val select by rememberUpdatedState(onSelect)
    val tiles = rememberPhoneTiles { view, x, y ->
        val points = shownNow.map { CarMap.Point(it.id, it.name, CarMap.Geo(it.lat, it.lon)) }
        select(CarMap.hit(points, view, x, y, reach)?.id)
    }
    var box by remember { mutableStateOf(IntSize.Zero) }
    // Until the person moves the map, it holds all the points (the whole of Denmark without any).
    // During a trip the map follows the car, like a navigation map, until the person moves it.
    val here = if (follow) trail.lastOrNull() else null
    LaunchedEffect(tiles.ready, box, here) {
        if (here == null || !tiles.ready || tiles.moved || box.width == 0) return@LaunchedEffect
        tiles.map.look(CarMap.View(here, control?.followScale ?: 12.0, box.width / 2f, box.height / 2f), 0f, 0f, 0f, 0f)
    }
    LaunchedEffect(tiles.ready, box, all.map { it.lat to it.lon }, spots.size) {
        if (here != null || !tiles.ready || tiles.moved || box.width == 0) return@LaunchedEffect
        val points = all + spots.map { MapPoint("spot", "", PKind.NODE, it.latE6 / 1e6, it.lonE6 / 1e6) }
        val fit = if (points.isEmpty()) View(56.2, 10.4, 420.0 / box.width, 50.0, box.width.toFloat(), box.height.toFloat())
        else makeView(points, box.width.toFloat(), box.height.toFloat())
        tiles.map.look(CarMap.View(CarMap.Geo(fit.lat0, fit.lon0), fit.kmPerPx * 1000, box.width / 2f, box.height / 2f), 0f, 0f, 0f, 0f)
    }
    val showing = remember(tiles.changes) { tiles.map.showing }
    if (control != null) {
        fun look(at: CarMap.Geo, scale: Double) = tiles.map.look(CarMap.View(at, scale, box.width / 2f, box.height / 2f), 0f, 0f, 0f, 0f)
        control.available = tiles.ready && showing
        control.zoom = { closer ->
            val factor = if (closer) 0.5 else 2.0
            val following = here != null && !tiles.moved
            if (following) { control.followScale = (control.followScale * factor).coerceIn(0.5, 2000.0); look(here!!, control.followScale) }
            else tiles.camera?.let { look(it.center, it.metresPerPixel * factor) }
        }
        control.follow = {
            // Without a trip nothing is followed: the look must stay, or the fit of all the points undoes it at once.
            tiles.moved = here == null
            val at = here ?: trail.lastOrNull() ?: all.firstOrNull { it.id == "me" }?.let { CarMap.Geo(it.lat, it.lon) }
            if (at != null) look(at, control.followScale)
        }
        LaunchedEffect(tiles.camera) { control.following = !tiles.moved }
    }
    val frame = if (control != null) modifier else modifier.padding(horizontal = 16.dp, vertical = 6.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp))
    Box(frame.onSizeChanged { box = it }) {
        AndroidView({ tiles.map.view }, Modifier.fillMaxSize())
        val camera = tiles.camera
        if (showing && camera != null) MapCanvas(all, shown, selected, onSelect, Modifier.fillMaxSize(), spots, camera, tiles.map.credit(), trail = trail, cells = cells, showRoute = showRoute, dots = dots, legs = legs, shared = shared)
        // No tiles (yet): the plain grid covers the empty map view.
        else MapCanvas(all, shown, selected, onSelect, Modifier.fillMaxSize(), spots, inBox = true, trail = trail, cells = cells, showRoute = showRoute, dots = dots, legs = legs, shared = shared)
    }
}

private fun makeView(points: List<MapPoint>, w: Float, h: Float): View {
    // APRS stations come from all over the world: they never decide where the map looks.
    val points = points.filter { it.kind != PKind.APRS }
    if (points.isEmpty() || w <= 0f) return View(0.0, 0.0, 1.0, 1.0, w, h)
    val latMin = points.minOf { it.lat }; val latMax = points.maxOf { it.lat }
    val lonMin = points.minOf { it.lon }; val lonMax = points.maxOf { it.lon }
    val lat0 = (latMin + latMax) / 2; val lon0 = (lonMin + lonMax) / 2
    val kx = 111.32 * cos(Math.toRadians(lat0))
    // At least 2 km across so a single point does not fill the map; 20 % room around the edge.
    val spanX = max((lonMax - lonMin) * kx, 2.0) * 1.4
    val spanY = max((latMax - latMin) * 110.57, 2.0 * h / w) * 1.4
    val kmPerPx = max(spanX / w, spanY / h)
    val kmWide = kmPerPx * w
    val step = NICE_KM.firstOrNull { kmWide / it <= 8 } ?: NICE_KM.last()
    return View(lat0, lon0, kmPerPx, step, w, h)
}

private fun kmText(km: Double) = if (km < 1) "${(km * 1000).toInt()} m" else if (km == floor(km)) "${km.toInt()} km" else "$km km"

@Composable
private fun MapCanvas(
    all: List<MapPoint>, shown: List<MapPoint>, selected: String?, onSelect: (String?) -> Unit, modifier: Modifier = Modifier,
    spots: List<History.Spot> = emptyList(),
    /** Drawn over map tiles that show this part of the world: no ground, no grid, and the map handles touches. */
    tiles: CarMap.View? = null,
    credit: String = "",
    /** The caller's box already gives the margin and the rounded corners. */
    inBox: Boolean = false,
    /** The route driven this trip. */
    trail: List<CarMap.Geo> = emptyList(),
    /** The war driving layers can be switched off one by one, so the map underneath can be read. */
    cells: Boolean = true,
    showRoute: Boolean = true,
    /** The range walk's dots. */
    dots: List<Pair<CarMap.Geo, Color>> = emptyList(),
    /** The parts of a message's journey. */
    legs: List<Triple<CarMap.Geo, CarMap.Geo, JourneyRules.Line>> = emptyList(),
    /** Draw everybody's fields from the server under one's own. */
    shared: Boolean = false,
) {
    val measurer = rememberTextMeasurer()
    val cs = MaterialTheme.colorScheme
    val grid = cs.outlineVariant
    val ink = cs.onSurface
    val muted = cs.onSurfaceVariant
    val primary = cs.primary
    val teal = SensorColors.teal
    val red = cs.error
    val amber = Amber
    val label = TextStyle(fontSize = 11.sp, color = ink, fontWeight = FontWeight.SemiBold)
    val small = TextStyle(fontSize = 10.sp, color = muted)
    val colours = all.filter { it.kind == PKind.PERSON }.associate { it.id to avatarColor(it.id) }
    var box by remember { mutableStateOf(Size.Zero) }
    // The saved points say which repeater and how well it heard us; the spots also hold what was heard without a trip.
    val context = androidx.compose.ui.platform.LocalContext.current
    val measured = remember(spots) {
        spots.map { Coverage.Meas(it.t, CarMap.Geo(it.latE6 / 1e6, it.lonE6 / 1e6), null, it.snr.takeIf { s -> s != CarMap.SILENT }, null) } +
            (if (spots.isEmpty()) emptyList() else Mapping.store(context).all().map { Coverage.Meas(it.t, CarMap.Geo(it.lat, it.lon), it.node, it.snr, it.snrUp) })
    }
    val colourOf = (measured.map { it.node }.distinct().map { Coverage.Fill.NODE to it } + Coverage.Fill.entries.map { it to null })
        .associateWith { coverageColor(it.first, it.second) }
    // The view also holds the coverage spots, so they are all on the map.
    val sharedAnswer by SharedMap.answer.collectAsState()
    val sharedColour = (sharedAnswer.fields.map { it.node }.distinct().map { Coverage.Fill.NODE to it } + Coverage.Fill.entries.map { it to null })
        .associateWith { coverageColor(it.first, it.second) }
    val view = remember(all, spots, box) { makeView(all + spots.map { MapPoint("spot", "", PKind.NODE, it.latE6 / 1e6, it.lonE6 / 1e6) }, box.width, box.height) }
    val frame = if (tiles != null) modifier
    else (if (inBox) modifier else modifier.padding(horizontal = 16.dp, vertical = 6.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)))
        .background(cs.surfaceContainerHigh)
        .pointerInput(shown, view) {
            detectTapGestures { tap ->
                val near = shown.minByOrNull { hypot((view.x(it.lon) - tap.x).toDouble(), (view.y(it.lat) - tap.y).toDouble()) }
                val d = near?.let { hypot((view.x(it.lon) - tap.x).toDouble(), (view.y(it.lat) - tap.y).toDouble()) } ?: Double.MAX_VALUE
                onSelect(if (near != null && d < 40.dp.toPx()) near.id else null)
            }
        }
    val place: Placement = if (tiles != null) placement(tiles) else view
    Canvas(frame.onSizeChanged { box = Size(it.width.toFloat(), it.height.toFloat()) }) {
        // The grid: lines at whole steps, so a square is one step wide.
        val stepPx = if (tiles != null) 0f else (view.step / view.kmPerPx).toFloat()
        if (stepPx > 4f) {
            val kx = 111.32 * cos(Math.toRadians(view.lat0))
            fun pm(v: Double, m: Double) = ((v % m) + m) % m
            val offX = pm(view.lon0 * kx, view.step) / view.kmPerPx
            val offY = pm(view.lat0 * 110.57, view.step) / view.kmPerPx
            var x = (((size.width / 2 - offX) % stepPx) + stepPx).toFloat() % stepPx
            while (x < size.width) { drawLine(grid, Offset(x, 0f), Offset(x, size.height), 1.dp.toPx()); x += stepPx }
            var y = (((size.height / 2 + offY) % stepPx) + stepPx).toFloat() % stepPx
            while (y < size.height) { drawLine(grid, Offset(0f, y), Offset(size.width, y), 1.dp.toPx()); y += stepPx }
        }
        if (tiles == null) drawText(measurer, tr("Offline grid · 1 square ≈ {0}", kmText(view.step)), Offset(8.dp.toPx(), size.height - 18.dp.toPx()), small)
        else if (credit.isNotEmpty()) {
            val lay = measurer.measure(credit, small)
            drawRect(cs.surface.copy(alpha = 0.8f), Offset(4.dp.toPx(), size.height - lay.size.height - 8.dp.toPx()), Size(lay.size.width + 8.dp.toPx(), lay.size.height + 4.dp.toPx()))
            drawText(lay, topLeft = Offset(8.dp.toPx(), size.height - lay.size.height - 6.dp.toPx()))
        }
        // The route driven, under the cells.
        if (showRoute && trail.size >= 2) {
            val line = androidx.compose.ui.graphics.Path().apply { trail.forEachIndexed { i, g -> if (i == 0) moveTo(place.x(g.lon), place.y(g.lat)) else lineTo(place.x(g.lon), place.y(g.lat)) } }
            val round = Stroke(width = 7.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round)
            drawPath(line, cs.surface.copy(alpha = 0.8f), style = round)
            drawPath(line, primary, style = Stroke(width = 3.5.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round))
        }
        // The shared map: everybody's published fields, under one's own and painted more faintly.
        if (shared) {
            val mpp = if (tiles != null) tiles.metresPerPixel else view.kmPerPx * 1000
            // Both axes are close to linear over a screen, so two samples give the bounds.
            val x0 = place.x(10.0); val perLon = place.x(11.0) - x0
            val y0 = place.y(56.0); val perLat = y0 - place.y(57.0)
            if (perLon > 0 && perLat > 0) SharedMap.want(context, 56.0 + (y0 - size.height) / perLat, 10.0 - x0 / perLon,
                56.0 + y0 / perLat, 10.0 + (size.width - x0) / perLon, CarMap.cellRadius(mpp, 14.dp.toPx()))
            val radiusPx = (sharedAnswer.radiusM / mpp).toFloat()
            val now = System.currentTimeMillis()
            if (radiusPx >= 1f) for (field in sharedAnswer.fields) {
                val cell = SharedMap.fill(field, MapLayer.current, now) ?: continue
                val cx = place.x(cell.centre.lon); val cy = place.y(cell.centre.lat)
                if (cx < -radiusPx || cx > size.width + radiusPx || cy < -radiusPx || cy > size.height + radiusPx) continue
                val hex = androidx.compose.ui.graphics.Path().apply {
                    for (k in 0 until 6) {
                        val a = Math.PI / 3 * k + Math.PI / 6
                        val px = cx + (radiusPx * 0.96f * cos(a)).toFloat(); val py = cy + (radiusPx * 0.96f * kotlin.math.sin(a)).toFloat()
                        if (k == 0) moveTo(px, py) else lineTo(px, py)
                    }
                    close()
                }
                val colour = sharedColour[cell.fill to cell.node] ?: continue
                drawPath(hex, colour.copy(alpha = colour.alpha * 0.32f))
                drawPath(hex, colour.copy(alpha = colour.alpha * 0.75f), style = Stroke(1.dp.toPx()))
            }
        }
        // Coverage: hexagons, the same fields and layers as in the web client (see Coverage).
        if (cells && spots.isNotEmpty()) {
            val mpp = if (tiles != null) tiles.metresPerPixel else view.kmPerPx * 1000
            val radiusM = CarMap.cellRadius(mpp, 14.dp.toPx())
            val radiusPx = (radiusM / mpp).toFloat()
            for (cell in Coverage.cells(measured, MapLayer.current, radiusM, System.currentTimeMillis())) {
                val cx = place.x(cell.centre.lon); val cy = place.y(cell.centre.lat)
                if (cx < -radiusPx || cx > size.width + radiusPx || cy < -radiusPx || cy > size.height + radiusPx) continue
                val hex = androidx.compose.ui.graphics.Path().apply {
                    for (k in 0 until 6) {
                        val a = Math.PI / 3 * k + Math.PI / 6
                        val px = cx + (radiusPx * 0.96f * cos(a)).toFloat(); val py = cy + (radiusPx * 0.96f * kotlin.math.sin(a)).toFloat()
                        if (k == 0) moveTo(px, py) else lineTo(px, py)
                    }
                    close()
                }
                // See-through, so roads and names stay readable; a thin edge keeps each cell visible.
                val colour = colourOf.getValue(cell.fill to cell.node)
                drawPath(hex, colour.copy(alpha = colour.alpha * 0.38f))
                drawPath(hex, colour.copy(alpha = colour.alpha * 0.85f), style = Stroke(1.dp.toPx()))
            }
        }
        // A message's journey: solid for radio, blue dots for the internet, grey dashes past stops with no position.
        for ((from, to, kind) in legs) {
            val a = Offset(place.x(from.lon), place.y(from.lat)); val b = Offset(place.x(to.lon), place.y(to.lat))
            val dash = when (kind) {
                JourneyRules.Line.RADIO -> null
                JourneyRules.Line.INTERNET -> androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(1f, 9.dp.toPx()))
                JourneyRules.Line.UNKNOWN_BETWEEN -> androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(10.dp.toPx(), 8.dp.toPx()))
            }
            val colour = when (kind) { JourneyRules.Line.RADIO -> primary; JourneyRules.Line.INTERNET -> Color(0xFF3F72D0); JourneyRules.Line.UNKNOWN_BETWEEN -> muted }
            drawLine(cs.surface.copy(alpha = 0.8f), a, b, 7.dp.toPx(), androidx.compose.ui.graphics.StrokeCap.Round)
            drawLine(colour, a, b, (if (kind == JourneyRules.Line.INTERNET) 5 else 4).dp.toPx(), androidx.compose.ui.graphics.StrokeCap.Round, dash)
        }
        // The range walk: a dot where the repeater was asked, with a white edge so it stands out on any map.
        for ((g, colour) in dots) {
            val c = Offset(place.x(g.lon), place.y(g.lat))
            drawCircle(Color.White, 8.dp.toPx(), c)
            drawCircle(colour, 6.5.dp.toPx(), c)
        }
        // A friend who shares roughly is somewhere inside a circle, not at its centre.
        for (p in all) {
            if (p.radiusM <= 0.0 || p !in shown) continue
            val mpp = if (tiles != null) tiles.metresPerPixel else view.kmPerPx * 1000
            val c = Offset(place.x(p.lon), place.y(p.lat)); val rr = (p.radiusM / mpp).toFloat()
            if (rr < 9.dp.toPx()) continue
            drawCircle(colours[p.id]?.copy(alpha = 0.12f) ?: primary.copy(alpha = 0.12f), rr, c)
            drawCircle(colours[p.id]?.copy(alpha = 0.55f) ?: primary.copy(alpha = 0.55f), rr, c, style = Stroke(1.5.dp.toPx(), pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(10f, 8f))))
        }
        // Dim the points the filter hides, draw the rest on top.
        val order = all.sortedBy { it.id == selected }
        // A name is only written where no other name already is, so a crowd of nodes stays readable.
        val taken = mutableListOf<androidx.compose.ui.geometry.Rect>()
        for (p in order) {
            val on = p in shown
            val c = Offset(place.x(p.lon), place.y(p.lat))
            val a = if (on) 1f else 0.18f
            val r = 7.dp.toPx() + if (p.id == selected) 3.dp.toPx() else 0f
            when (p.kind) {
                PKind.PERSON -> drawCircle(colours.getValue(p.id).copy(alpha = a), r, c)
                PKind.NODE -> drawCircle(cs.outline.copy(alpha = a), r, c)
                PKind.APRS -> {
                    val d = Path().apply { moveTo(c.x, c.y - r - 2.dp.toPx()); lineTo(c.x + r + 2.dp.toPx(), c.y); lineTo(c.x, c.y + r + 2.dp.toPx()); lineTo(c.x - r - 2.dp.toPx(), c.y); close() }
                    drawPath(d, AprsViolet.copy(alpha = a)); drawPath(d, Color.White.copy(alpha = a), style = Stroke(1.5.dp.toPx()))
                }
                PKind.REPEATER -> drawRoundRect(primary.copy(alpha = a), Offset(c.x - r, c.y - r), Size(2 * r, 2 * r), CornerRadius(3.dp.toPx()))
                PKind.SENSOR -> {
                    val fill = if (p.state == 1) amber else teal
                    drawRoundRect(fill.copy(alpha = a), Offset(c.x - r, c.y - r), Size(2 * r, 2 * r), CornerRadius(4.dp.toPx()))
                    if (p.state == 2 && on) drawRoundRect(red, Offset(c.x - r - 5.dp.toPx(), c.y - r - 5.dp.toPx()), Size(2 * r + 10.dp.toPx(), 2 * r + 10.dp.toPx()), CornerRadius(8.dp.toPx()), style = Stroke(2.dp.toPx()))
                }
            }
            if (p.id == selected) drawCircle(primary, r + 8.dp.toPx(), c, style = Stroke(2.dp.toPx()))
            // No name for a point outside the picture (APRS stations can be on the other side of the world):
            // the room left for it would be millions of pixels, which text layout cannot take.
            if (on && c.x >= 0f && c.x <= size.width && c.y >= 0f && c.y <= size.height) {
                val name = p.name.take(14)
                val x = c.x + r + 5.dp.toPx()
                val room = size.width - x - 4.dp.toPx()
                val lay = measurer.measure(name, label, overflow = TextOverflow.Ellipsis, maxLines = 1, constraints = androidx.compose.ui.unit.Constraints(maxWidth = room.coerceIn(40f, max(size.width, 40f)).toInt()))
                val flip = room < lay.size.width
                val at = Offset(if (flip) c.x - r - 5.dp.toPx() - lay.size.width else x, c.y - lay.size.height / 2f)
                val box = androidx.compose.ui.geometry.Rect(at, androidx.compose.ui.geometry.Size(lay.size.width.toFloat(), lay.size.height.toFloat())).inflate(2.dp.toPx())
                if (p.id == selected || taken.none { it.overlaps(box) }) { taken += box; drawText(lay, topLeft = at) }
                if (p.kind == PKind.SENSOR && p.value.isNotBlank()) {
                    val v = measurer.measure(p.value, small)
                    drawText(v, topLeft = Offset(if (flip) c.x - r - 5.dp.toPx() - v.size.width else x, c.y + lay.size.height / 2f - 2.dp.toPx()))
                }
            }
        }
    }
}

@Composable
internal fun PointCard(p: MapPoint, onNode: (String) -> Unit, onSensor: (String) -> Unit, onMessage: ((String) -> Unit)?) {
    if (p.kind == PKind.APRS) {
        // An amateur radio station the gateway heard: read only, there is no one in Må:rse to open or write to.
        Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(p.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(listOfNotNull(tr("APRS station"), if (p.state == 1) tr("Heard over amateur radio") else tr("Heard on the APRS internet"), tr("heard {0}", time(p.heard))).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (p.value.isNotBlank()) Text(p.value)
        }
        return
    }
    Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            // Our own point has no one to write to or open: its card only says where the position comes from.
            val own = p.id == "me"
            Avatar(if (own) tr("You") else p.name, p.id, 44.dp)
            Column(Modifier.weight(1f)) {
                Text(p.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val kind = when (p.kind) { PKind.PERSON -> "Person"; PKind.REPEATER -> "Repeater"; PKind.SENSOR -> "Sensor"; PKind.NODE -> "Node"; PKind.APRS -> "APRS station" }
                Text(if (own) p.value else listOfNotNull(kind, if (p.kind == PKind.SENSOR) p.value.ifBlank { null } else hopsText(p.hops), if (p.heard > 0) tr("heard {0}", time(p.heard)) else null).joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                // A friend chooses how exactly they share where they are.
                if (!own && p.kind == PKind.PERSON && p.value.isNotBlank()) Text(p.value, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
            }
            if (p.kind != PKind.SENSOR) snrOf(p.id)?.let { SignalBars(it) }
        }
        if (p.id != "me") Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val message = onMessage
            if (message != null && p.kind == PKind.PERSON) Button(onClick = { message("dm:" + p.id) }, Modifier.heightIn(min = 48.dp)) { Text("Message", maxLines = 1) }
            val open = { if (p.kind == PKind.SENSOR) onSensor(p.id) else onNode(p.id) }
            if (message != null && p.kind == PKind.PERSON) OutlinedButton(onClick = open, Modifier.heightIn(min = 48.dp)) { Text("Open", maxLines = 1) }
            else Button(onClick = open, Modifier.heightIn(min = 48.dp)) { Text("Open", maxLines = 1) }
        }
    }
}

@Composable
internal fun Legend(coverage: Boolean = false, aprs: Boolean = false) {
    FlowRow(Modifier.padding(horizontal = 24.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (coverage) for ((fill, name) in layerKeys(MapLayer.current)) LegendItem(coverageColor(fill), false, name)
        LegendItem(MaterialTheme.colorScheme.onSurfaceVariant, true, "Person")
        LegendItem(MaterialTheme.colorScheme.primary, false, "Repeater")
        LegendItem(MaterialTheme.colorScheme.outline, true, "Node")
        LegendItem(SensorColors.teal, false, "Sensor")
        if (aprs) LegendItem(AprsViolet, false, "APRS station")
    }
}

@Composable
private fun LegendItem(color: Color, round: Boolean, text: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(10.dp).clip(if (round) RoundedCornerShape(50) else RoundedCornerShape(3.dp)).background(color))
        Text(text, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, softWrap = false)
    }
}

/** The APRS station diamond: the same violet as in the PC web client. */
private val AprsViolet = Color(0xFF7C3AED)

/** How far from the shown point someone may really be, by what they chose to share (see PRECISION). */
private fun shareRadius(prec: Int) = when (prec) { 1 -> 10_000.0; 2 -> 1_000.0; else -> 0.0 }

/** What a friend shares, in words. */
private fun sharedHow(prec: Int) = when (prec) {
    3 -> tr("Shares their exact position")
    2 -> tr("Shares roughly where they are (about 1 km)")
    1 -> tr("Shares roughly where they are (about 10 km)")
    else -> ""
}

/** How the trip is going: distance, time, cells and repeaters; before the first trip it says what the map will show. */
@Composable
private fun TripStatus(trip: Mapping.State, spots: List<History.Spot>) {
    val cells = CarMap.cells(spots, WarDrive.FIELD_RADIUS_M).size
    val line = Mapping.tripLine(trip, cells)
    if (line.isEmpty()) return
    Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(12.dp)) {
        Text(if (trip.active) "On the road" else "Last trip", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
        Text(line, fontWeight = FontWeight.SemiBold)
        if (trip.saved > 0) Text(tr("{0} points saved", trip.saved), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** The outline of the places something was heard (convex hull, Andrew's monotone chain). */
private fun hull(spots: List<History.Spot>): List<History.Spot> {
    val pts = spots.distinctBy { it.latE6 to it.lonE6 }.sortedWith(compareBy({ it.lonE6 }, { it.latE6 }))
    if (pts.size < 3) return pts
    fun cross(o: History.Spot, a: History.Spot, b: History.Spot) =
        (a.lonE6 - o.lonE6).toLong() * (b.latE6 - o.latE6) - (a.latE6 - o.latE6).toLong() * (b.lonE6 - o.lonE6)
    val lower = ArrayList<History.Spot>()
    for (p in pts) { while (lower.size >= 2 && cross(lower[lower.size - 2], lower.last(), p) <= 0) lower.removeAt(lower.size - 1); lower.add(p) }
    val upper = ArrayList<History.Spot>()
    for (p in pts.asReversed()) { while (upper.size >= 2 && cross(upper[upper.size - 2], upper.last(), p) <= 0) upper.removeAt(upper.size - 1); upper.add(p) }
    return lower.dropLast(1) + upper.dropLast(1)
}

/** One line under the map when the coverage layer is on: how many spots and how far apart the farthest two are. */
@Composable
private fun CoverageNote(spots: List<History.Spot>) {
    val text = if (spots.isEmpty())
        "No war driving points yet. A point is saved when the radio hears someone and the position is known right then. It stays on the phone."
    else {
        val h = hull(spots)
        var far = 0.0
        for (a in h) for (b in h) far = max(far, History.distanceM(a.latE6 / 1e6, a.lonE6 / 1e6, b.latE6 / 1e6, b.lonE6 / 1e6))
        tr("{0} measurements, farthest apart {1}.", spots.distinctBy { it.latE6 to it.lonE6 }.size, if (far < 1000) "${far.toInt()} m" else "%.1f km".format(far / 1000))
    }
    Text(text, Modifier.padding(horizontal = 24.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
