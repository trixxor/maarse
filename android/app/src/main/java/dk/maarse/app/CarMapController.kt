package dk.maarse.app

import android.annotation.SuppressLint
import android.graphics.Canvas
import android.graphics.Rect
import android.graphics.RectF
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Looper
import android.os.SystemClock
import androidx.car.app.AppManager
import androidx.car.app.CarContext
import androidx.car.app.SurfaceCallback
import androidx.car.app.SurfaceContainer
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.navigation.model.MapController
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import dk.maarse.app.ui.NodeKind
import dk.maarse.app.ui.kindOf
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch

/**
 * The map on the car's surface, shared by all of Må:rse's car screens: the tiles, our own layer, where the car
 * is, and the person's dragging and zooming. Lives as long as the car session.
 */
class CarMapController(private val carContext: CarContext, private val owner: LifecycleOwner) : SurfaceCallback {
    private companion object {
        /** The height the car's one-line panel takes at the top, in density-independent pixels. */
        const val PANEL_DP = 112f
    }

    private var surface: SurfaceContainer? = null
    private var display: CarDisplay? = null
    private var free: Rect? = null
    /** The area that stays free also while the car shows its buttons: the map is placed by this one, so that it does not jump. */
    private var stable: Rect? = null
    /** Where the person dragged the map to; null while the map follows the car. */
    private var dragged: CarMap.Geo? = null
    private var zoom: Double? = null
    var location: Location? = null
        private set
    private var selected: String? = null
    /** A tool's page to draw in place of the map (see [CarBoard]); null shows the map. */
    var board: (() -> CarBoard)? = null
    private var job: Job? = null
    private var locations: LocationManager? = null
    private val listener = LocationListener { location = it; feed(); draw() }
    private val glide = CarGlide()
    private var gliding: Job? = null
    private var shown = false
    /** What the map shows apart from the car's position; kept while the car glides between two positions. */
    private var scene: CarMapRenderer.Scene? = null

    init {
        owner.lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onCreate(owner: LifecycleOwner) = askForSurface()

            override fun onStart(owner: LifecycleOwner) {
                // Again at every start, also when we think we have a surface: after an app restart during a connection
                // the car can lose the first request, or take the surface down without saying so, and the map would
                // stay black. The car answers with the surface it has now.
                shown = true
                askForSurface()
                startLocation()
                KnownNodes.refresh(carContext)
                job = owner.lifecycleScope.launch {
                    launch {
                        // Ask the node who it hears, often enough for a moving car (nothing is sent on the air).
                        while (true) {
                            Node.send(Cmd.getNeighbors())
                            Node.send(Cmd.getStats()) // the radio's GPS position
                            delay(5000)
                        }
                    }
                    launch {
                        // Still no surface a moment after the start: ask once more.
                        delay(2000)
                        if (surface == null) askForSurface()
                    }
                    launch { Node.stats.collect { feed() } }
                    combine(listOf(Node.nodes, KnownNodes.list, Node.neighbors, Node.stats, Node.conn, Node.unread, History.spots, OfflineMap.state, Mapping.state, SharedMap.on, SharedMap.answer)) { it.toList() }
                        .conflate().collect {
                            draw()
                            delay(1000) // several changes at once make one redraw
                        }
                }
            }

            override fun onStop(owner: LifecycleOwner) {
                shown = false
                job?.cancel()
                gliding?.cancel()
                locations?.removeUpdates(listener)
                locations = null
            }

            override fun onDestroy(owner: LifecycleOwner) = closeDisplay()
        })
    }

    private fun askForSurface() {
        runCatching { carContext.getCarService(AppManager::class.java).setSurfaceCallback(this) }
            .onFailure { Node.note("Car map surface: ${it.message}") }
    }

    @SuppressLint("MissingPermission")
    fun startLocation() {
        if (!Node.prefs.usePhoneGps) {
            locations?.removeUpdates(listener)
            locations = null
            location = null
            return
        }
        if (locations != null || !Node.hasLocation(carContext)) return
        val manager = carContext.getSystemService(LocationManager::class.java)
        locations = manager
        val have = manager.getProviders(true)
        val wanted = if (Build.VERSION.SDK_INT >= 31 && LocationManager.FUSED_PROVIDER in have) listOf(LocationManager.FUSED_PROVIDER)
        else listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).filter { it in have }
        location = have.mapNotNull { runCatching { manager.getLastKnownLocation(it) }.getOrNull() }.maxByOrNull { it.time } ?: location
        wanted.forEach { runCatching { manager.requestLocationUpdates(it, 1000L, 0f, listener, Looper.getMainLooper()) } }
    }

    private fun now() = SystemClock.elapsedRealtime()

    private fun feed() {
        val here = car() ?: return
        val fix = location?.takeIf { it.latitude == here.lat && it.longitude == here.lon }
        glide.fix(here, fix?.takeIf { it.hasSpeed() }?.speed, fix?.takeIf { it.hasBearing() }?.bearing, now())
        glideOn()
    }

    /** About 15 frames a second, only while the car moves and the map is on screen. */
    private fun glideOn() {
        if (gliding?.isActive == true || !shown || surface == null || board != null || !glide.moving(now())) return
        gliding = owner.lifecycleScope.launch {
            while (shown && surface != null && board == null && glide.moving(now())) {
                paintNow()
                delay(66)
            }
            paintNow()
        }
    }

    // ---------- what is on the map ----------

    fun car() = PositionSource.choose(
        PositionSource.radio(Node.stats.value), location?.let { CarMap.Geo(it.latitude, it.longitude) }, Node.prefs.usePhoneGps,
    )?.at

    /** Direction of travel, when the car moves fast enough for it to mean something. */
    fun heading() = location?.takeIf { it.hasBearing() && it.speed > 3f }?.bearing

    fun repeaters(): List<CarMapRenderer.Repeater> {
        val heard = Node.neighbors.value.filter { CarMap.strongest(listOf(it)) != null }.map { it.prefix }
        val own = Node.nodes.value.values.mapNotNull { n ->
            val lat = n.lat ?: return@mapNotNull null
            val lon = n.lon ?: return@mapNotNull null
            if (kindOf(n) != NodeKind.REPEATER) return@mapNotNull null
            val point = CarMap.Point(n.addr, CarInbox.spokenName(Node.label(n.addr)), CarMap.Geo(lat, lon))
            CarMapRenderer.Repeater(point, heard.any { n.addr.startsWith(it) })
        }
        // Fixed repeaters the shared server knows a position for, when our own list has none for them.
        val ownAddr = own.map { it.point.id }.toSet()
        val shared = KnownNodes.list.value.filter { it.addr !in ownAddr && Node.nodes.value[it.addr]?.lat == null }.map { k ->
            val point = CarMap.Point(k.addr, CarInbox.spokenName(k.name.ifBlank { Node.label(k.addr) }), CarMap.Geo(k.lat, k.lon))
            CarMapRenderer.Repeater(point, heard.any { k.addr.startsWith(it) })
        }
        return own + shared
    }

    private fun canDrive() = CarMap.warDriving(Node.prefs.mode, ModemBridge.enabled(carContext))

    fun spots() = if (canDrive()) History.spots.value else emptyList()

    /** The coverage cells of the map: what has been heard, and the places of this trip where nothing answered. */
    private fun cellSpots() = spots() + (if (canDrive()) Mapping.state.value.quiet else emptyList())

    // ---------- drawing ----------

    private fun density() = (surface?.dpi ?: 160) / 160f

    /**
     * Where we may put things: the whole surface, minus the car's buttons on the right. The car's own free area
     * also leaves out the whole column of its one-line panel, which only covers the top of it.
     */
    private fun area(): RectF {
        val s = surface
        val width = s?.width?.toFloat() ?: 0f
        val height = s?.height?.toFloat() ?: 0f
        val seen = stable?.takeIf { !it.isEmpty } ?: free?.takeIf { !it.isEmpty }
        return RectF(0f, 0f, seen?.right?.toFloat() ?: width, seen?.bottom?.toFloat() ?: height)
    }

    private fun view(): CarMap.View {
        val fixed = car() ?: repeaters().firstOrNull()?.point?.at ?: spots().lastOrNull()?.let { CarMap.Geo(it.latE6 / 1e6, it.lonE6 / 1e6) }
        val area = area()
        val known = glide.show(now()) ?: fixed
        // Nothing known at all: the whole of Denmark.
        return CarMap.View(dragged ?: known ?: CarMap.Geo(56.2, 10.4), zoom ?: if (known != null) 8.0 else 450.0, area.centerX(), area.centerY())
    }

    /** Unread messages and how far mapping is, in one short line. */
    fun summary(): String {
        val m = Mapping.state.value
        val mapping = if (m.active) tr("War driving · {0} points", m.spots) else tr("{0} points saved", spots().size)
        val unread = Node.unread.value.values.sum()
        return if (unread > 0) tr("{0} unread", unread) + " · " + mapping else mapping
    }

    /** Connection, signal, the next repeater and airtime: short lines drawn on the map. */
    private fun status(): List<String> {
        val conn = Node.conn.value
        var first = if (conn.state == Conn.State.ONLINE) tr(conn.text) else tr("Not connected")
        // The radio's battery, when a radio reports it.
        Node.stats.value[85]?.let { first += " · " + tr("radio battery {0} %", it) }
        Node.stats.value[41]?.let { first += " · " + tr("airtime {0}", formatStat(41, it)) }
        val lines = mutableListOf(first)
        // How far the trip has come: distance, time, cells and repeaters.
        Mapping.state.value.let { t -> if (canDrive() && t.startedAt > 0) lines += Mapping.tripLine(t, CarMap.cells(cellSpots(), WarDrive.FIELD_RADIUS_M).size) }
        // Without a panel the summary has its place on the map.
        if (BuildConfig.CAR_NAVIGATION) lines += summary()
        CarMap.strongest(Node.neighbors.value)?.let { n ->
            val name = Node.nodes.value.keys.firstOrNull { it.startsWith(n.prefix) }?.let { Node.label(it) } ?: n.prefix
            lines += "${CarInbox.spokenName(name)} · SNR ${n.snr} dB · ${n.rssi} dBm"
        }
        val car = car()
        if (car != null && CarSettings.nextRepeater(carContext)) {
            Drive.ahead(car, heading(), repeaters().map { it.point })?.let { lines += tr("Next: {0} in {1} km", it.point.name, "%.1f".format(it.km)) }
        }
        return lines
    }

    private fun scene(credit: String): CarMapRenderer.Scene {
        val spots = spots()
        val note = if (!canDrive()) tr("War driving needs radio")
        else if (spots.isEmpty()) tr("No war driving points yet") else ""
        val trip = Mapping.state.value
        val shared = shared()
        return CarMapRenderer.Scene(repeaters(), cellSpots(), car(), location?.takeIf { it.hasBearing() }?.bearing, selected, note, credit, status(),
            if (canDrive()) trip.track else emptyList(), shared.fields, shared.radiusM)
    }

    /** Everybody's fields around the car, when the person has turned the shared map on in the app. */
    private fun shared(): SharedMap.Answer {
        SharedMap.load(carContext)
        if (!SharedMap.on.value) return SharedMap.Answer()
        val view = view()
        val area = area()
        // Wider than the screen, so the car can glide a while on the same answer.
        val lat = area.height() * view.metresPerPixel / CarMap.METRES_PER_DEGREE_LAT
        val lon = area.width() * view.metresPerPixel / (CarMap.METRES_PER_DEGREE_LAT * 0.55)
        SharedMap.want(carContext, view.center.lat - lat, view.center.lon - lon, view.center.lat + lat, view.center.lon + lon,
            CarMap.cellRadius(view.metresPerPixel, 14 * density()))
        return SharedMap.answer.value
    }

    private fun paint(canvas: Canvas, credit: String) {
        val page = board
        if (page == null) CarMapRenderer.draw(canvas, view(), (scene?.takeIf { it.credit == credit } ?: scene(credit).also { scene = it })
            .let { it.copy(car = glide.show(now()) ?: it.car) }, area(), carContext.isDarkMode, density())
        // A page keeps clear of everything the car puts on top, also a panel on the left.
        else {
            val room = RectF((stable ?: free)?.takeIf { !it.isEmpty }?.let { RectF(it) } ?: area())
            // The map build's one-line panel covers only the top left: use the whole width below it.
            if (!BuildConfig.CAR_NAVIGATION) { room.left = 0f; room.top = maxOf(room.top, PANEL_DP * density()) }
            page().draw(canvas, room, carContext.isDarkMode, density(), heading = BuildConfig.CAR_NAVIGATION)
        }
    }

    /** Something on the map has changed. */
    fun draw() {
        scene = null
        paintNow()
    }

    private fun paintNow() {
        val s = surface ?: return
        val shown = display
        if (shown != null) {
            val area = area()
            // Under a page the map is not needed (the page covers it).
            shown.map.style(if (board != null) MapTiles.Source.GRID else OfflineMap.source(), carContext.isDarkMode)
            shown.map.look(view(), area.left, area.top, s.width - area.right, s.height - area.bottom)
            shown.redraw()
            return
        }
        // No virtual screen: draw straight on the surface, on the plain grid.
        val target = s.surface?.takeIf { it.isValid } ?: return
        val canvas = runCatching { target.lockCanvas(null) }.getOrNull() ?: return
        try {
            paint(canvas, "")
        } finally {
            target.unlockCanvasAndPost(canvas)
        }
    }

    private fun closeDisplay() {
        display?.close()
        display = null
    }

    // ---------- the car's surface ----------

    override fun onSurfaceAvailable(surfaceContainer: SurfaceContainer) {
        closeDisplay()
        surface = surfaceContainer
        display = CarDisplay.open(carContext, surfaceContainer, { draw() }) { canvas -> paint(canvas, display?.map?.credit().orEmpty()) }
        draw()
    }

    override fun onVisibleAreaChanged(visibleArea: Rect) { free = Rect(visibleArea); draw() }
    override fun onStableAreaChanged(stableArea: Rect) { stable = Rect(stableArea); draw() }
    override fun onSurfaceDestroyed(surfaceContainer: SurfaceContainer) { closeDisplay(); surface = null }
    override fun onScroll(distanceX: Float, distanceY: Float) { dragged = view().panned(distanceX, distanceY).center; draw() }
    override fun onScale(focusX: Float, focusY: Float, scaleFactor: Float) { zoomBy(scaleFactor) }
    override fun onClick(x: Float, y: Float) {
        selected = CarMap.hit(repeaters().map { it.point }, view(), x, y, 44 * density())?.id
        draw()
    }

    private fun zoomBy(factor: Float) { zoom = view().zoomed(factor).metresPerPixel; draw() }

    // ---------- the map's buttons ----------

    private fun button(id: Int, onClick: () -> Unit) = Action.Builder()
        .setIcon(carIcon(carContext, id))
        .setOnClickListener { onClick() }
        // A navigation screen hides its buttons after a while unless they ask to stay.
        .apply { if (BuildConfig.CAR_NAVIGATION) setFlags(Action.FLAG_IS_PERSISTENT) }.build()

    /** Pan, zoom and back to the car. */
    fun mapButtons(): ActionStrip = ActionStrip.Builder()
        .addAction(Action.PAN)
        .addAction(button(R.drawable.ic_zoom_in) { zoomBy(1.6f) })
        .addAction(button(R.drawable.ic_zoom_out) { zoomBy(1 / 1.6f) })
        .addAction(button(R.drawable.ic_recenter) { dragged = null; selected = null; draw() })
        .build()

    fun buttons(): MapController = MapController.Builder().setMapActionStrip(mapButtons()).build()
}
