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
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.ActionStrip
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

/** Må:rse on the car screen (Android Auto): a map of the mesh, messages and war driving. */
class MaarseCarService : CarAppService() {
    // Only Google's own car hosts (Android Auto, also with the Desktop Head Unit) may connect.
    override fun createHostValidator(): HostValidator =
        HostValidator.Builder(applicationContext).addAllowedHosts(androidx.car.app.R.array.hosts_allowlist_sample).build()

    override fun onCreateSession(): Session = object : Session() {
        private var map: CarMapController? = null
        override fun onCreateScreen(intent: Intent): Screen {
            val controller = CarMapController(carContext, this).also { map = it }
            CarSettings.forgetAutoStart(carContext)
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
    /** War driving used to be able to start by itself; the stored choice is removed. */
    fun forgetAutoStart(context: Context) = prefs(context).edit().remove("auto").apply()
}

/**
 * The map, as free as the car's rules allow: three buttons in the corner and a panel of a single line (a map
 * app has to have a panel). Everything else the radio reports is drawn small on the map.
 */
private class CarHomeScreen(carContext: CarContext, private val map: CarMapController) : Screen(carContext) {
    private var shown = ""
    private var shownUnread = 0
    private var sensorButton: String? = null
    private var announced: String? = null
    private var job: Job? = null

    init {
        lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                job = lifecycleScope.launch {
                    combine(listOf(Node.nodes, Node.unread, History.spots, Mapping.state, Sensors.list)) { it.toList() }
                        .conflate().collect {
                            announceNewRepeater()
                            if (map.summary() != shown || unread() != shownUnread || sensorLabel() != sensorButton) invalidate()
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

    private fun sensorLabel(): String? {
        val sensors = Sensors.list.value.orEmpty()
        if (sensors.isEmpty()) return null
        val alarms = sensors.count { it.alarm != null }
        return if (alarms > 0) tr("Sensors: {0} with an alarm", alarms) else tr("Sensors")
    }

    private fun startOrStop() {
        if (Mapping.state.value.active) {
            Mapping.stop()
            toast(tr("War driving stopped"))
        } else when (Mapping.ready(carContext)) {
            Mapping.Start.OK -> screenManager.push(CarWarDriveWarningScreen(carContext, map))
            Mapping.Start.NO_RADIO -> toast(tr("War driving needs a radio"))
            Mapping.Start.NO_SETUP -> screenManager.push(CarWarDriveSetupScreen(carContext))
            Mapping.Start.NO_LOCATION -> askForLocation()
        }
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
        // Icons only: buttons with words run into the panel. Chats, Contacts, You, then war driving.
        val active = Mapping.state.value.active
        val mapping = if (Node.prefs.usePhoneGps && !Node.hasLocation(carContext)) Action.Builder().setTitle(tr("Allow location")).setOnClickListener { askForLocation() }.build()
        else Action.Builder().setIcon(carIcon(carContext, if (active) R.drawable.ic_stop else R.drawable.ic_record)).setOnClickListener { startOrStop() }
            .apply { if (BuildConfig.CAR_NAVIGATION) setFlags(Action.FLAG_IS_PERSISTENT) }.build()
        val actions = carTabs(carContext, { screenManager.push(it) }, map, mapping)
        // The private navigation build: nothing but the map and the buttons.
        if (BuildConfig.CAR_NAVIGATION) return NavigationTemplate.Builder()
            .setActionStrip(actions).setMapActionStrip(map.mapButtons()).setPanModeListener { }.build()
        // One row, to leave the map as much room as possible: the host decides the panel's width, only its
        // height is ours. For those who have sensors the row is also the handle of the sensor panel.
        sensorButton = sensorLabel()
        val row = Row.Builder().setTitle(sensorButton ?: "Må:rse").addText(shown)
        if (sensorButton != null) row.setBrowsable(true).setOnClickListener { screenManager.push(CarSensorsScreen(carContext, map)) }
        val panel = ListTemplate.Builder().setSingleList(ItemList.Builder().addItem(row.build()).build()).build()
        return MapWithContentTemplate.Builder()
            .setContentTemplate(panel)
            .setActionStrip(actions)
            .setMapController(map.buttons())
            .build()
    }
}
