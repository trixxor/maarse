package dk.maarse.app

import android.content.Intent
import androidx.car.app.CarContext
import androidx.car.app.CarToast
import androidx.car.app.Screen
import androidx.car.app.model.Action
import androidx.car.app.model.Header
import androidx.car.app.model.MessageTemplate
import androidx.car.app.model.ParkedOnlyOnClickListener
import androidx.car.app.model.Template

private fun header(title: String) = Header.Builder().setStartHeaderAction(Action.BACK).setTitle(title).build()

/** The warning before every trip: nothing is measured until Start. */
class CarWarDriveWarningScreen(carContext: CarContext, private val map: CarMapController) : Screen(carContext) {
    override fun onGetTemplate(): Template {
        val start = Action.Builder().setTitle(tr("Start")).setOnClickListener {
            val started = Mapping.start(carContext) == Mapping.Start.OK
            toast(carContext, if (started) tr("War driving started") else tr("War driving could not start"))
            map.draw()
            screenManager.popToRoot()
        }.build()
        val cancel = Action.Builder().setTitle(tr("Cancel")).setOnClickListener { screenManager.pop() }.build()
        return MessageTemplate.Builder(tr(WarDrive.WARNING_CAR))
            .setHeader(header(tr("War driving"))).addAction(start).addAction(cancel).build()
    }
}

/** The equipment is entered on the phone, once, before the first trip. */
class CarWarDriveSetupScreen(carContext: CarContext) : Screen(carContext) {
    override fun onGetTemplate(): Template {
        val open = Action.Builder().setTitle(tr("Open on the phone")).setOnClickListener(ParkedOnlyOnClickListener.create {
            // Android may refuse to bring the app up from here without saying so: the notification always works.
            runCatching {
                carContext.applicationContext.startActivity(
                    Intent(carContext.applicationContext, MainActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra("open", "wardriving"),
                )
            }
            Notify.warDrivingSetup(carContext)
            toast(carContext, tr("Look at the phone"))
        }).build()
        return MessageTemplate.Builder(tr("Set up War driving on the phone first: your radio's antenna and where it sits."))
            .setHeader(header(tr("War driving"))).addAction(open).build()
    }
}

private fun toast(context: CarContext, text: String) = CarToast.makeText(context, text, CarToast.LENGTH_LONG).show()
