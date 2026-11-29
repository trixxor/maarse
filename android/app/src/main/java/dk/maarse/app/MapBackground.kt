package dk.maarse.app

import android.content.Context
import android.os.SystemClock
import org.maplibre.android.MapLibre
import org.maplibre.android.camera.CameraPosition
import org.maplibre.android.geometry.LatLng
import org.maplibre.android.maps.MapLibreMap
import org.maplibre.android.maps.MapLibreMapOptions
import org.maplibre.android.maps.MapView
import org.maplibre.android.maps.Style

/**
 * The roads under the app's own drawing: a map view showing the online map or the downloaded file. Used on the
 * phone and on the car screen. [density] is the number of screen pixels per map pixel.
 */
class MapBackground(context: Context, private val density: Float, private val onChanged: () -> Unit) {
    val view: MapView
    private var map: MapLibreMap? = null
    private var camera: CameraPosition? = null
    private var wanted: Triple<MapTiles.Source, Boolean, Long>? = null
    private var failedAt = 0L

    /** Are the tiles on screen? While they are not, the plain grid is drawn instead. */
    var showing = false
        private set

    /** The map, once it is there (for the phone's own gestures). */
    var onReady: (MapLibreMap) -> Unit = {}

    init {
        MapLibre.getInstance(context.applicationContext)
        // A texture view: it can be clipped, and it works on the car's virtual screen. The credit line and
        // the logo are replaced by the app's own credit, which is always on the map.
        val options = MapLibreMapOptions.createFromAttributes(context)
            .textureMode(true).attributionEnabled(false).logoEnabled(false).compassEnabled(false).pixelRatio(density)
        view = MapView(context, options)
        view.onCreate(null)
        view.addOnDidFinishLoadingStyleListener { showing = true; onChanged() }
        view.addOnDidFailLoadingMapListener { why ->
            Node.note("Map not drawn: $why")
            showing = false
            failedAt = SystemClock.elapsedRealtime()
            onChanged()
        }
        view.getMapAsync { m ->
            map = m
            m.uiSettings.isRotateGesturesEnabled = false
            m.uiSettings.isTiltGesturesEnabled = false
            camera?.let { m.cameraPosition = it }
            apply()
            onReady(m)
        }
    }

    /** Show the map from [source] in a light or dark theme; a map that failed is tried again after half a minute. */
    fun style(source: MapTiles.Source, dark: Boolean) {
        val next = Triple(source, dark, if (source == MapTiles.Source.FILE) OfflineMap.state.value.installed?.bytes ?: 0L else 0L)
        val retry = failedAt != 0L && SystemClock.elapsedRealtime() - failedAt > 30_000
        if (next == wanted && !retry) return
        wanted = next
        showing = false
        failedAt = 0L
        apply()
    }

    private fun apply() {
        val (source, dark, _) = wanted ?: return
        view.visibility = if (source == MapTiles.Source.GRID) android.view.View.INVISIBLE else android.view.View.VISIBLE
        val m = map ?: return
        when (source) {
            MapTiles.Source.ONLINE -> m.setStyle(Style.Builder().fromUri(MapTiles.onlineStyle(dark)))
            MapTiles.Source.FILE -> runCatching {
                val template = view.context.assets.open("map/style-${if (dark) "dark" else "light"}.json").bufferedReader().use { it.readText() }
                val maxZoom = OfflineMap.state.value.installed?.maxZoom ?: MapTiles.maxZoomOf("overview")
                m.setStyle(Style.Builder().fromJson(MapTiles.offlineStyle(template, OfflineMap.file().absolutePath, maxZoom)))
            }.onFailure { Node.note("Map file not drawn: ${it.message}") }
            MapTiles.Source.GRID -> {}
        }
    }

    /** The credit that has to stay on the map; empty on the plain grid. */
    fun credit() = if (!showing) "" else if (wanted?.first == MapTiles.Source.FILE) MapTiles.FILE_CREDIT else MapTiles.ONLINE_CREDIT

    /** Puts [view]'s centre at the middle of the area left free by the padding (pixels), at its zoom. */
    fun look(at: CarMap.View, left: Float, top: Float, right: Float, bottom: Float) {
        val next = CameraPosition.Builder().target(LatLng(at.center.lat, at.center.lon))
            .zoom(MapTiles.zoom(at.metresPerPixel, at.center.lat, density))
            .padding(left.toDouble(), top.toDouble(), right.toDouble(), bottom.toDouble()).bearing(0.0).tilt(0.0).build()
        camera = next
        map?.cameraPosition = next
    }

    fun start() { view.onStart(); view.onResume() }
    fun stop() { view.onPause(); view.onStop() }
    fun destroy() { map = null; view.onDestroy() }
}
