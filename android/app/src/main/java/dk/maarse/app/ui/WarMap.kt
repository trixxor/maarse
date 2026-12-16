@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dk.maarse.app.ui

import androidx.compose.runtime.collectAsState
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.LocationOn
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dk.maarse.app.SharedMap
import dk.maarse.app.CarMap
import dk.maarse.app.History
import dk.maarse.app.Mapping
import dk.maarse.app.Node
import dk.maarse.app.WarFound
import dk.maarse.app.tr

/**
 * War driving as a map app: the map fills the screen, a few figures and Start/Stop sit in a panel at the bottom,
 * and the panel pulls up for what was heard, the layers and the legend.
 */
@Composable
internal fun WarMap(
    all: List<MapPoint>, shown: List<MapPoint>, filter: Int, onFilter: (Int) -> Unit,
    sel: MapPoint?, onSelect: (String?) -> Unit,
    spots: List<History.Spot>, trip: Mapping.State,
    cells: Boolean, onCells: () -> Unit, showRoute: Boolean, onRoute: () -> Unit,
    /** Whether APRS stations are shown; null when there is no such layer. */
    aprs: Boolean?, onAprs: () -> Unit,
    onOfflineMap: () -> Unit, onClose: () -> Unit, onSettings: () -> Unit,
    onNode: (String) -> Unit, onSensor: (String) -> Unit, onMessage: ((String) -> Unit)?,
) {
    val context = LocalContext.current
    val control = remember { MapControl() }
    LaunchedEffect(Unit) { SharedMap.load(context) }
    val shared by SharedMap.on.collectAsState()
    var expanded by rememberSaveable { mutableStateOf(false) }
    var peek by remember { mutableIntStateOf(0) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var saved by remember { mutableStateOf("") }
    // The clock in the figures and the "ago" texts move on while nothing else changes.
    LaunchedEffect(trip.active, trip.latest.size) { while (true) { now = System.currentTimeMillis(); kotlinx.coroutines.delay(10_000) } }
    // The screen stays on during a trip, as in a navigation app.
    val view = LocalView.current
    DisposableEffect(trip.active) {
        view.keepScreenOn = trip.active
        onDispose { view.keepScreenOn = false }
    }
    BackHandler { if (expanded) expanded = false else onClose() }
    val peekDp = with(LocalDensity.current) { peek.toDp() }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val panelMax = maxHeight - 76.dp
        // Held sideways (or in a wide window) the panel stands at the right, like on the ordinary map.
        val wide = maxWidth > maxHeight
        val side = if (wide) minOf(300.dp, maxWidth * 0.42f) else 0.dp
        val under = if (wide) 0.dp else peekDp
        MapArea(all, shown, sel?.id, onSelect, Modifier.fillMaxSize().padding(end = side, bottom = under), spots, trail = trip.track,
            follow = trip.active, cells = cells, showRoute = showRoute, control = control, shared = shared)

        Column(Modifier.fillMaxWidth().padding(start = 12.dp, end = side + 12.dp, top = 8.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(28.dp), color = MaterialTheme.colorScheme.surfaceContainer, shadowElevation = 4.dp) {
                Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = onClose) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                    Text("War driving", Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1)
                    IconButton(onClick = onSettings) { Icon(Icons.Filled.Settings, "War driving settings") }
                }
            }
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                MAP_FILTERS.forEachIndexed { i, name -> FloatingChip(filter == i, { onFilter(i) }, name) }
            }
        }

        if (control.available && (wide || !expanded)) Column(Modifier.align(Alignment.BottomEnd).padding(end = side + 12.dp, bottom = under + 12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            RoundButton({ control.follow() }, active = control.following && trip.active) { Icon(Icons.Filled.LocationOn, "Follow my position") }
            RoundButton({ control.zoom(true) }) { Icon(Icons.Filled.Add, "Zoom in") }
            RoundButton({ control.zoom(false) }) { androidx.compose.material3.Text("−", style = MaterialTheme.typography.headlineSmall) }
        }

        val more: @Composable () -> Unit = {
                if (trip.latest.isNotEmpty()) {
                    Heading("Heard on this trip")
                    trip.latest.entries.sortedByDescending { it.value.second }.take(12).forEach { (addr, last) -> HeardRow(addr, last.first, last.second, now) }
                }
                Heading("Show on the map")
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(cells, onCells, { Text("Cells") })
                    if (cells) LayerChip()
                    FilterChip(shared, { SharedMap.set(context, !shared) }, { Text("Shared map") })
                    FilterChip(showRoute, onRoute, { Text("Route") })
                    if (aprs != null) FilterChip(aprs, onAprs, { Text("APRS stations") })
                    FilterChip(false, onOfflineMap, { Text("Use without internet") })
                }
                // The legend brings its own side margin; the panel already has one.
                Legend(true, aprs == true)
                if (trip.saved > 0) Text(tr("{0} points saved", trip.saved), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                OutlinedButton(onClick = {
                    val name = Mapping.save(context)
                    saved = if (name != null) tr("Saved in Downloads: {0}", name) else tr("Nothing to save yet")
                }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Save war driving report", maxLines = 1) }
                if (saved.isNotEmpty()) androidx.compose.material3.Text(saved, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
        }
        if (wide) Surface(Modifier.align(Alignment.CenterEnd).width(side).fillMaxHeight(),
            color = MaterialTheme.colorScheme.surfaceContainer, shadowElevation = 8.dp) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (sel != null) PointCard(sel, onNode, onSensor, onMessage)
                Figures(trip, spots, now)
                WarDriveStartStop(Modifier.fillMaxWidth(), details = false, onSetUp = onSettings)
                if (trip.latest.isEmpty()) LastHeard(trip, now, false) {}
                more()
            }
        } else Surface(Modifier.align(Alignment.BottomCenter).fillMaxWidth().heightIn(max = panelMax),
            shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp), color = MaterialTheme.colorScheme.surfaceContainer, shadowElevation = 8.dp) {
            Column {
                // Its height is how much the map leaves free at the bottom.
                Column(Modifier.onSizeChanged { if (!expanded) peek = it.height }.padding(horizontal = 20.dp).padding(bottom = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(Modifier.fillMaxWidth().height(24.dp)
                        .clickable(onClickLabel = tr("Show more or less")) { expanded = !expanded }
                        .pointerInput(Unit) { detectVerticalDragGestures { _, dy -> if (dy < -4f) expanded = true else if (dy > 4f) expanded = false } },
                        contentAlignment = Alignment.Center) {
                        Box(Modifier.width(40.dp).height(4.dp).clip(RoundedCornerShape(2.dp)).background(MaterialTheme.colorScheme.outline))
                    }
                    if (sel != null) PointCard(sel, onNode, onSensor, onMessage)
                    Figures(trip, spots, now)
                    LastHeard(trip, now, expanded) { expanded = !expanded }
                    WarDriveStartStop(Modifier.fillMaxWidth(), details = false, onSetUp = onSettings)
                }
                if (expanded) Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) { more() }
            }
        }
    }
}

@Composable
private fun Heading(text: String) = Text(text, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)

@Composable
private fun FloatingChip(on: Boolean, press: () -> Unit, name: String) {
    Surface(shape = RoundedCornerShape(8.dp), shadowElevation = 3.dp, color = MaterialTheme.colorScheme.surfaceContainer) {
        FilterChip(on, press, { Text(name) }, Modifier.height(36.dp),
            colors = FilterChipDefaults.filterChipColors(selectedContainerColor = MaterialTheme.colorScheme.primaryContainer), border = null)
    }
}

@Composable
private fun RoundButton(press: () -> Unit, active: Boolean = false, content: @Composable () -> Unit) {
    Surface(onClick = press, modifier = Modifier.size(48.dp), shape = CircleShape, shadowElevation = 4.dp,
        color = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainer,
        contentColor = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface) {
        Box(contentAlignment = Alignment.Center) { content() }
    }
}

/** Distance, time, cells and repeaters of the trip. */
@Composable
private fun Figures(trip: Mapping.State, spots: List<History.Spot>, now: Long) {
    val cells = remember(spots) { CarMap.cells(spots, dk.maarse.app.WarDrive.FIELD_RADIUS_M).size }
    val minutes = if (trip.startedAt == 0L || !trip.active) null else (now - trip.startedAt).coerceAtLeast(0) / 60_000
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Figure("%.1f".format(trip.distanceM / 1000), "km")
        Figure(minutes?.let { "${it / 60}:${"%02d".format(it % 60)}" } ?: "–", "time")
        Figure("$cells", "cells")
        Figure("${trip.heard.size}", "repeaters")
    }
}

@Composable
private fun Figure(value: String, label: String) {
    Column {
        androidx.compose.material3.Text(value, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, maxLines = 1)
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** The repeater that answered last; a tap opens the list. */
@Composable
private fun LastHeard(trip: Mapping.State, now: Long, expanded: Boolean, press: () -> Unit) {
    val last = trip.latest.entries.maxByOrNull { it.value.second }
    Box(Modifier.fillMaxWidth().heightIn(min = 32.dp).clickable(onClick = press), contentAlignment = Alignment.CenterStart) {
        if (last == null) Text(if (trip.active) "No repeater has answered yet" else "Press Start and drive: the repeaters you hear show up here",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        // While the list is open the newest one is its first row.
        else if (!expanded) HeardRow(last.key, last.value.first, last.value.second, now)
    }
}

@Composable
private fun HeardRow(addr: String, snr: Int, at: Long, now: Long) {
    val minutes = (now - at).coerceAtLeast(0) / 60_000
    Row(Modifier.fillMaxWidth().heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        SignalBars(snr)
        androidx.compose.material3.Text(Node.label(addr), Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        androidx.compose.material3.Text(WarFound.db(snr) + " · " + if (minutes == 0L) tr("now") else tr("{0} min ago", minutes),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
