package dk.maarse.app.ui

import android.annotation.SuppressLint
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Looper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import dk.maarse.app.Node

/**
 * The phone's position while the calling screen is shown, if the person lets it stand in for the radio's GPS and
 * the app has the permission; otherwise null. It never asks for the permission.
 */
@SuppressLint("MissingPermission")
@Composable
fun rememberPhonePosition(): Location? {
    val context = LocalContext.current
    val allowed = Node.prefs.usePhoneGps && Node.hasLocation(context)
    var position by remember { mutableStateOf<Location?>(null) }
    DisposableEffect(allowed) {
        val manager = context.getSystemService(LocationManager::class.java)
        val listener = LocationListener { position = it }
        if (allowed) {
            val have = manager.getProviders(true)
            position = have.mapNotNull { runCatching { manager.getLastKnownLocation(it) }.getOrNull() }.maxByOrNull { it.time }
            listOf(LocationManager.GPS_PROVIDER, LocationManager.NETWORK_PROVIDER).filter { it in have }
                .forEach { runCatching { manager.requestLocationUpdates(it, 3000L, 0f, listener, Looper.getMainLooper()) } }
        } else position = null
        onDispose { manager.removeUpdates(listener) }
    }
    return position
}
