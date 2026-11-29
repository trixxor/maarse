package dk.maarse.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import androidx.car.app.CarAppService
import androidx.car.app.CarContext
import androidx.car.app.CarToast
import androidx.car.app.Screen
import androidx.car.app.Session
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.Pane
import androidx.car.app.model.PaneTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.car.app.navigation.model.MapWithContentTemplate
import androidx.car.app.navigation.model.NavigationTemplate
import androidx.car.app.validation.HostValidator
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch

/** Må:rse on the car screen (Android Auto): a map of the mesh, messages and coverage mapping. */
class MaarseCarService : CarAppService() {
    // Only Google's own car hosts (Android Auto, also with the Desktop Head Unit) may connect.
    override fun createHostValidator(): HostValidator =
        HostValidator.Builder(applicationContext).addAllowedHosts(androidx.car.app.R.array.hosts_allowlist_sample).build()

    override fun onCreateSession(): Session = object : Session() {
        private var map: CarMapController? = null
        override fun onCreateScreen(intent: Intent): Screen {
            val controller = CarMapController(carContext, this).also { map = it }
            if (CarSettings.autoMapping(carContext)) Mapping.start(carContext)
            return CarHomeScreen(carContext, controller)
        }

        override fun onCarConfigurationChanged(newConfiguration: Configuration) { map?.draw() }
    }
}

/** The car's own choices (the menu on the car screen). */
object CarSettings {
    private fun prefs(context: Context) = context.getSharedPreferences("car", Context.MODE_PRIVATE)
    fun nextRepeater(context: Context) = prefs(context).getBoolean("next", true)
    fun setNextRepeater(context: Context, on: Boolean) = prefs(context).edit().putBoolean("next", on).apply()
    fun autoMapping(context: Context) = prefs(context).getBoolean("auto", false)
    fun setAutoMapping(context: Context, on: Boolean) = prefs(context).edit().putBoolean("auto", on).apply()
}

/**
 * The map, as free as the car's rules allow: three buttons in the corner and a panel of a single line (a map
 * app has to have a panel). Everything else the radio reports is drawn small on the map.
 */
private class CarHomeScreen(carContext: CarContext, private val map: CarMapController) : Screen(carContext) {
    private var shown = ""
    private var shownUnread = 0
    private var announced: String? = null
    private var job: Job? = null

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                job = lifecycleScope.launch {
                    combine(listOf(Node.nodes, Node.unread, History.spots, Mapping.state)) { it.toList() }
                        .conflate().collect {
                            announceNewRepeater()
                            if (map.summary() != shown || unread() != shownUnread) invalidate()
                            delay(2000)
                        }
                }
            }

            override fun onStop(owner: LifecycleOwner) { job?.cancel() }
        })
    }

    private fun announceNewRepeater() {
        val newest = Mapping.state.value.newest
        if (newest != null && newest != announced) {
            announced = newest
            toast(tr("New repeater heard: {0}", CarInbox.spokenName(Node.label(newest))))
        }
    }

    private fun toast(text: String) = CarToast.makeText(carContext, text, CarToast.LENGTH_LONG).show()

    private fun unread() = Node.unread.value.values.sum()

    private fun startOrStop() {
        if (Mapping.state.value.active) {
            Mapping.stop()
            toast(tr("Mapping stopped"))
        } else if (!CarMap.coverageTrusted(Node.prefs.mode)) toast(tr("Coverage needs the radio as the node"))
        else if (Mapping.start(carContext)) toast(tr("Mapping started"))
        else askForLocation()
        map.draw()
        invalidate()
    }

    private fun askForLocation() {
        carContext.requestPermissions(listOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION)) { _, _ ->
            map.startLocation(); map.draw(); invalidate()
        }
    }

    override fun onGetTemplate(): Template {
        shown = map.summary()
        shownUnread = unread()
        // Icons only: buttons with words run into the panel.
        fun button(icon: Int, onClick: () -> Unit) = Action.Builder().setIcon(carIcon(carContext, icon)).setOnClickListener { onClick() }
            .apply { if (BuildConfig.CAR_NAVIGATION) setFlags(Action.FLAG_IS_PERSISTENT) }
        val messages = button(R.drawable.ic_message) { screenManager.push(CarMessagesScreen(carContext)) }.build()
        val active = Mapping.state.value.active
        val mapping = if (Node.prefs.usePhoneGps && !Node.hasLocation(carContext)) Action.Builder().setTitle(tr("Allow location")).setOnClickListener { askForLocation() }.build()
        else button(if (active) R.drawable.ic_stop else R.drawable.ic_record) { startOrStop() }.build()
        val menu = button(R.drawable.ic_menu) { screenManager.push(CarMenuScreen(carContext, map)) }.build()
        val actions = ActionStrip.Builder().addAction(messages).addAction(mapping).addAction(menu).build()
        // The private navigation build: nothing but the map and the buttons.
        if (BuildConfig.CAR_NAVIGATION) return NavigationTemplate.Builder()
            .setActionStrip(actions).setMapActionStrip(map.mapButtons()).setPanModeListener { }.build()
        val panel = PaneTemplate.Builder(Pane.Builder().addRow(Row.Builder().setTitle("Må:rse").addText(shown).build()).build()).build()
        return MapWithContentTemplate.Builder()
            .setContentTemplate(panel)
            .setActionStrip(actions)
            .setMapController(map.buttons())
            .build()
    }
}
