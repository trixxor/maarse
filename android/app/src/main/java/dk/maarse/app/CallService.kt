package dk.maarse.app

import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** Holds the call notification (answer, decline, hang up) for as long as a call lasts. */
class CallService : Service() {
    private val scope = MainScope()
    private var job: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == HANG_UP) Calls.hangup()
        // Android wants the notification within seconds of the start, so it is put up before anything else.
        show()
        if (job == null) job = scope.launch {
            Calls.state.map { it.phase to it.peer }.distinctUntilChanged().collect {
                if (it.first == Calls.Phase.IDLE) {
                    ServiceCompat.stopForeground(this@CallService, ServiceCompat.STOP_FOREGROUND_REMOVE)
                    stopSelf()
                } else show()
            }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun show() {
        val s = Calls.state.value
        val name = if (s.peer.isEmpty()) "Må:rse" else Node.label(s.peer)
        val person = Person.Builder().setName(name).setImportant(true).build()
        val open = activity(1, null)
        val hangUp = PendingIntent.getService(this, 2, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE)
        val ringing = s.phase == Calls.Phase.RINGING
        val n = NotificationCompat.Builder(this, "calls").setSmallIcon(R.drawable.ic_stat).setContentIntent(open)
            .setCategory(NotificationCompat.CATEGORY_CALL).setOngoing(true)
            .setStyle(if (ringing) NotificationCompat.CallStyle.forIncomingCall(person, hangUp, activity(3, "answer"))
                else NotificationCompat.CallStyle.forOngoingCall(person, hangUp))
        if (ringing) n.setFullScreenIntent(open, true).setPriority(NotificationCompat.PRIORITY_MAX) else n.setOnlyAlertOnce(true)
        val call = ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL
        val built = n.build()
        // The microphone type is refused when the call was answered without the app on screen; the call type stays.
        val types = if (s.phase == Calls.Phase.ACTIVE && android.os.Build.VERSION.SDK_INT >= 30) listOf(call or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE, call) else listOf(call)
        for (type in types) if (runCatching { ServiceCompat.startForeground(this, ID, built, type) }.isSuccess) return
    }

    private fun activity(code: Int, action: String?) = PendingIntent.getActivity(this, 700 + code,
        Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_NEW_TASK).putExtra("call", action),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    companion object {
        private const val ID = 7001
        private const val HANG_UP = "hangup"
    }
}
