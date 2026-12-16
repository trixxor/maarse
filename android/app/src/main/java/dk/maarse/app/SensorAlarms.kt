package dk.maarse.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.Person

/**
 * A sensor alarm as a notification. It has the shape of a message, which is what lets Android Auto show it over
 * whatever is on the car's screen and read it aloud. Replying marks the alarm as seen.
 */
object SensorAlarms {
    const val PREFIX = "sensor:"
    private const val CHANNEL = "sensor-alarms"
    private const val TOLD = "told"

    /** Called with every new list of sensors: tells each alarm once, and takes away those that have ended. */
    fun check(ctx: Context, sensors: List<SensorInfo>) {
        val store = ctx.getSharedPreferences(CHANNEL, Context.MODE_PRIVATE)
        val told = store.getStringSet(TOLD, emptySet()).orEmpty()
        val now = sensors.filter { it.alarm != null }.associateBy { "${it.node}:${it.alarmT}" }
        val nm = ctx.getSystemService(NotificationManager::class.java)
        sensors.filter { it.alarm == null && told.any { k -> k.startsWith(it.node + ":") } }.forEach { nm.cancel(PREFIX + it.node, 0) }
        if (now.keys == told) return
        if (Build.VERSION.SDK_INT >= 33 && ctx.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        now.filterKeys { it !in told }.values.forEach { post(ctx, nm, it) }
        store.edit().putStringSet(TOLD, now.keys.toSet()).apply()
    }

    fun cancel(ctx: Context, node: String) = ctx.getSystemService(NotificationManager::class.java).cancel(PREFIX + node, 0)

    private fun post(ctx: Context, nm: NotificationManager, s: SensorInfo) {
        nm.createNotificationChannel(NotificationChannel(CHANNEL, tr("Sensor alarms"), NotificationManager.IMPORTANCE_HIGH).apply {
            description = tr("From your own sensors")
            enableVibration(true)
        })
        val conv = PREFIX + s.node
        val text = tr("Alarm: {0}", s.alarm ?: "")
        val open = PendingIntent.getActivity(ctx, conv.hashCode(),
            Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra("conv", conv),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(ctx, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat).setContentTitle(s.title).setContentText(text)
            .setContentIntent(open).setAutoCancel(true).setCategory(Notification.CATEGORY_MESSAGE)
        val from = Person.Builder().setName(s.title).setKey(conv).build()
        n.setStyle(NotificationCompat.MessagingStyle(CarActions.self()).addMessage(text, System.currentTimeMillis(), from))
        CarActions.addActions(ctx, n, conv)
        nm.notify(conv, 0, n.build())
    }
}
