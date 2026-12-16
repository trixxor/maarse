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

object Notify {
    const val CH_SERVICE = "service"
    const val CH_MESSAGES = "messages"
    const val CH_ALERTS = "alerts"
    const val CH_ALERTS_QUIET = "alerts-quiet"

    fun channels(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CH_SERVICE, tr("Connection"), NotificationManager.IMPORTANCE_MIN).apply {
            description = tr("Shown while Må:rse keeps the connection to the node")
        })
        nm.createNotificationChannel(NotificationChannel(CH_MESSAGES, tr("Messages"), NotificationManager.IMPORTANCE_HIGH))
        nm.createNotificationChannel(NotificationChannel(CH_ALERTS, tr("Alerts (actual, severe)"), NotificationManager.IMPORTANCE_HIGH).apply {
            description = tr("Signed alerts from trusted issuers: severe or extreme, not a test")
            enableVibration(true)
            vibrationPattern = longArrayOf(0, 600, 300, 600, 300, 600)
        })
        nm.createNotificationChannel(NotificationChannel(CH_ALERTS_QUIET, tr("Alerts (other)"), NotificationManager.IMPORTANCE_DEFAULT).apply {
            description = tr("Minor alerts, exercises, tests and cancellations")
        })
    }

    /** Id of the one ongoing notification, shared by the app's and the host's foreground service. */
    const val SERVICE_ID = 1

    /**
     * The single ongoing notification. Both foreground services (the app's keeps the UI process alive,
     * the host's runs maarse-host) post it under the same id, so the person sees one entry.
     */
    fun service(ctx: Context, server: Boolean?, other: String? = null): Notification {
        val open = PendingIntent.getActivity(ctx, 0, Intent(ctx, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val text = when (server) {
            true -> "Backbone node and post office"
            false -> "Own Må:rse node on the backbone"
            null -> other ?: "Connected"
        }
        return Notification.Builder(ctx, CH_SERVICE)
            .setContentTitle(tr("Må:rse is running")).setContentText(tr(text))
            .setSmallIcon(R.drawable.ic_stat).setContentIntent(open).setOngoing(true).build()
    }

    private fun allowed(ctx: Context) = Build.VERSION.SDK_INT < 33 ||
        ctx.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun open(ctx: Context, conv: String?): PendingIntent {
        val i = Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (conv != null) i.putExtra("conv", conv)
        return PendingIntent.getActivity(ctx, conv?.hashCode() ?: 0, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    /**
     * `kind` picks the sound the person chose for it (see [Sounds]): "dm", "channel" or "mention".
     * Everything that comes from MeshCore (conversation ids start with "mc:") uses the separate
     * "meshcore" tone, so the person can hear which network called.
     */
    fun message(ctx: Context, conv: String, title: String, message: String, kind: String = "dm") {
        val text = PrivateGroups.display(GameText.display(message))
        if (!allowed(ctx)) return
        val meshcore = conv.startsWith("mc:")
        val tone = if (meshcore) "meshcore" else kind
        val n = NotificationCompat.Builder(ctx, Sounds.channelFor(ctx, tone, Node.prefs.sound(tone)))
            .setSmallIcon(R.drawable.ic_stat).setContentTitle(title).setContentText(text)
            .setContentIntent(open(ctx, conv)).setAutoCancel(true).setCategory(Notification.CATEGORY_MESSAGE)
        // Må:rse chats are conversations that Android Auto can read aloud and answer; MeshCore ones are not yet.
        if (meshcore) n.setStyle(NotificationCompat.BigTextStyle().bigText(text))
        else CarActions.apply(ctx, n, conv, title, text, kind == "mention")
        ctx.getSystemService(NotificationManager::class.java).notify(conv, 0, n.build())
    }

    /** Asked for from the car: a notification that opens the war driving setup on the phone. */
    fun warDrivingSetup(ctx: Context) {
        if (!allowed(ctx)) return
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("wardriving", tr("War driving"), NotificationManager.IMPORTANCE_HIGH))
        val intent = Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP).putExtra("open", "wardriving")
        val open = PendingIntent.getActivity(ctx, "wardriving".hashCode(), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        nm.notify("wardriving", 0, Notification.Builder(ctx, "wardriving")
            .setSmallIcon(R.drawable.ic_stat).setContentTitle(tr("Set up War driving"))
            .setContentText(tr("Tap to enter your antenna and where it sits")).setContentIntent(open).setAutoCancel(true).build())
    }

    fun cancel(ctx: Context, conv: String) {
        ctx.getSystemService(NotificationManager::class.java).cancel(conv, 0)
    }

    fun alert(ctx: Context, a: Ev.Alert, what: String, loud: Boolean) {
        if (!allowed(ctx)) return
        val from = if (a.name.isNotEmpty()) a.name else tr("trusted key") + " " + shortAddr(a.issuer)
        val n = Notification.Builder(ctx, if (loud) CH_ALERTS else CH_ALERTS_QUIET)
            .setSmallIcon(R.drawable.ic_stat).setContentTitle(tr(what))
            .setContentText(a.text).setStyle(Notification.BigTextStyle().bigText("${a.text}\n\n" + tr("From {0}", from)))
            .setContentIntent(open(ctx, "alerts")).setAutoCancel(true).setCategory(Notification.CATEGORY_ALARM).build()
        ctx.getSystemService(NotificationManager::class.java).notify("alert", a.key.hashCode(), n)
    }
}
