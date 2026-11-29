package dk.maarse.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dk.maarse.app.CarMap
import dk.maarse.app.MapBackground
import dk.maarse.app.MapTiles
import dk.maarse.app.OfflineMap
import dk.maarse.app.tr
import org.maplibre.android.maps.MapLibreMap

/** The phone map's tiles: the map view, what it shows now, and whether the person has moved it. */
class PhoneTiles(val map: MapBackground) {
    var library: MapLibreMap? = null
    /** The part of the world on screen, for drawing nodes and coverage on top. */
    var camera by mutableStateOf<CarMap.View?>(null)
    var moved = false
    var changes by mutableIntStateOf(0)
    var ready by mutableStateOf(false)
}

/**
 * The map view under the phone map. [onTap] gets a tap's screen position; the view keeps its own dragging and
 * zooming.
 */
@Composable
fun rememberPhoneTiles(onTap: (CarMap.View, Float, Float) -> Unit): PhoneTiles {
    val context = LocalContext.current
    val density = LocalDensity.current.density
    val tap by rememberUpdatedState(onTap)
    val tiles = remember {
        var holder: PhoneTiles? = null
        val map = MapBackground(context, density) { holder?.let { it.changes++ } }
        val tiles = PhoneTiles(map)
        holder = tiles
        map.onReady = { library ->
            tiles.library = library
            fun read() {
                val position = library.cameraPosition
                val target = position.target ?: return
                tiles.camera = CarMap.View(
                    CarMap.Geo(target.latitude, target.longitude), MapTiles.metresPerPixel(position.zoom, target.latitude, density),
                    map.view.width / 2f, map.view.height / 2f,
                )
            }
            library.addOnCameraMoveListener { read() }
            library.addOnCameraIdleListener { read() }
            library.addOnCameraMoveStartedListener { reason -> if (reason == MapLibreMap.OnCameraMoveStartedListener.REASON_API_GESTURE) tiles.moved = true }
            library.addOnMapClickListener { at ->
                val view = tiles.camera
                if (view != null) {
                    val p = library.projection.toScreenLocation(at)
                    tap(view, p.x, p.y)
                }
                true
            }
            tiles.ready = true
        }
        tiles
    }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        var started = false
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_START && !started) { started = true; tiles.map.start() }
            if (event == Lifecycle.Event.ON_STOP && started) { started = false; tiles.map.stop() }
        }
        owner.lifecycle.addObserver(observer)
        onDispose {
            owner.lifecycle.removeObserver(observer)
            if (started) tiles.map.stop()
            tiles.map.destroy()
        }
    }
    val offline by OfflineMap.state.collectAsState()
    val dark = isSystemInDarkTheme()
    LaunchedEffect(offline.installed, offline.onlineOn, dark) {
        while (true) {
            tiles.map.style(OfflineMap.source(), dark)
            kotlinx.coroutines.delay(15_000) // the network may come and go
        }
    }
    return tiles
}

private fun megabytes(b: Long) = if (b >= 100_000_000) "${b / 1_000_000} MB" else "%.1f MB".format(b / 1e6)

private fun builtOn(build: String) = if (build.length == 8) "${build.take(4)}-${build.substring(4, 6)}-${build.drop(6)}" else build

private fun plainError(e: String) = when {
    Regex("(?i)sha|hash|checksum|size|damaged").containsMatchIn(e) -> "The downloaded file was damaged and has been thrown away. Press Download to try again."
    Regex("(?i)resolve|connect|network|timed? ?out|unreachable|HTTP|map list").containsMatchIn(e) -> "The map server could not be reached. Check the internet connection and try again."
    else -> "The download did not finish. Check the internet connection and try again."
}

/** The choice to keep the map of Denmark on the phone, in the same words as the web client. */
@Composable
fun OfflineMapDialog(onClose: () -> Unit) {
    val s by OfflineMap.state.collectAsState()
    var asking by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { OfflineMap.check() }
    val levels = listOf(Triple("overview", "Overview", "The whole country: towns, main roads and coast."), Triple("detailed", "Detailed", "Streets and buildings in towns."))
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    AlertDialog(
        onDismissRequest = onClose,
        title = { RawText(tr("Offline map of Denmark")) },
        confirmButton = { TextButton(onClose) { RawText(tr("Close")) } },
        dismissButton = {
            if (s.installed != null && s.download == null) TextButton({ asking = true }) { RawText(tr("Delete the map"), color = MaterialTheme.colorScheme.error) }
        },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                val here = s.installed
                val name = { level: String -> tr(levels.firstOrNull { it.first == level }?.second ?: level) }
                RawText(
                    if (here == null) tr("No map file is installed. Download one to use the map without internet, and without sending anything to a map server.")
                    else if (here.build.isNotEmpty()) tr("Installed: {0}, {1}, built {2}. The map is drawn from this file, with no internet.", name(here.level), megabytes(here.bytes), builtOn(here.build))
                    else tr("Installed: {0}, {1}. The map is drawn from this file, with no internet.", name(here.level), megabytes(here.bytes)),
                )
                if (here == null) Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f)) {
                        RawText(tr("Use online map"), fontWeight = FontWeight.SemiBold)
                        RawText(tr("Until a map file is installed, the map is loaded from OpenFreeMap over the internet. That server sees this phone's address and the area you look at. Turn it off to show only the plain grid."),
                            style = MaterialTheme.typography.bodySmall, color = muted)
                    }
                    Switch(s.onlineOn, { OfflineMap.setOnline(it) })
                }
                val d = s.download
                if (d != null) {
                    RawText(if (d.verifying) tr("Checking the downloaded file …") else if (d.total == 0L) tr("Contacting the map server …")
                    else tr("Downloading {0}: {1} of {2} ({3} %)", name(d.level), megabytes(d.received), megabytes(d.total), d.received * 100 / d.total))
                    LinearProgressIndicator({ if (d.total > 0) d.received.toFloat() / d.total else 0f }, Modifier.fillMaxWidth())
                    OutlinedButton({ OfflineMap.cancel() }) { RawText(tr("Cancel")) }
                    RawText(tr("A cancelled download carries on from where it stopped."), style = MaterialTheme.typography.bodySmall, color = muted)
                } else for ((level, title, what) in levels) {
                    val file = s.files.firstOrNull { it.level == level }
                    val installed = s.installed?.level == level
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Column(Modifier.weight(1f)) {
                            RawText(tr(title), fontWeight = FontWeight.SemiBold)
                            RawText(tr(what) + " " + (file?.let { megabytes(it.bytes) } ?: tr(if (s.checking) "Looking up the size …" else "Size not known yet.")),
                                style = MaterialTheme.typography.bodySmall, color = muted)
                        }
                        Button({ OfflineMap.download(level) }, enabled = !installed) {
                            RawText(tr(if (installed) "Installed" else if (s.installed != null) "Replace" else "Download"))
                        }
                    }
                }
                if (s.error.isNotEmpty() && d == null) RawText(tr(plainError(s.error)) + " (" + s.error + ")", color = MaterialTheme.colorScheme.error)
                RawText("© OpenStreetMap contributors (ODbL) · Protomaps · OpenFreeMap · OpenMapTiles", style = MaterialTheme.typography.labelSmall, color = muted)
            }
        },
    )
    if (asking) AlertDialog(
        onDismissRequest = { asking = false },
        text = { RawText(tr("Delete the map file from this phone? The map then comes from the internet again (or shows the plain grid if the online map is turned off).")) },
        confirmButton = { TextButton({ asking = false; OfflineMap.delete() }) { RawText(tr("Delete"), color = MaterialTheme.colorScheme.error) } },
        dismissButton = { TextButton({ asking = false }) { RawText(tr("Cancel")) } },
    )
}
