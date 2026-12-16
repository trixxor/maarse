package dk.maarse.app.ui

import android.net.Uri
import android.view.WindowManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import dk.maarse.app.FirmwareLibrary
import dk.maarse.app.FlashBoard
import dk.maarse.app.Node
import dk.maarse.app.Flasher
import dk.maarse.app.tr

/** "New radio by cable": choose the board, plug it in, press Install. */
@Composable
fun FlashSection() {
    val ctx = LocalContext.current
    val view = LocalView.current
    val state by Flasher.state.collectAsState()
    var board by remember { mutableStateOf(FlashBoard.ALL.first()) }
    var own by remember { mutableStateOf<Uri?>(null) }
    var readError by remember { mutableStateOf(false) }
    // Never remembered: erasing is chosen anew each time.
    var erase by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf(false) }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { own = it; readError = false }

    // The screen stays on while the board is written.
    DisposableEffect(state.busy) {
        view.keepScreenOn = state.busy
        onDispose { view.keepScreenOn = false }
    }
    DisposableEffect(Unit) { onDispose { Flasher.reset() } }
    LaunchedEffect(Unit) { FirmwareLibrary.refresh(ctx) }
    LaunchedEffect(state.done) { if (state.done) erase = false }

    fun install() {
        val uri = own
        val bytes = uri?.let { runCatching { ctx.contentResolver.openInputStream(it)!!.use { s -> s.readBytes() } }.getOrNull() }
        readError = uri != null && bytes == null
        if (!readError) Flasher.install(ctx, board, bytes, erase)
    }

    Hint("Put Må:rse on a new radio, or repair one, with a USB cable from the phone.")

    if (state.busy) {
        Card2 {
            Text(tr(state.step), style = MaterialTheme.typography.titleMedium)
            if (state.progress >= 0f) {
                LinearProgressIndicator(progress = { state.progress }, modifier = Modifier.fillMaxWidth().padding(top = 12.dp))
                Text("${(state.progress * 100).toInt()} %", style = MaterialTheme.typography.bodySmall)
            } else LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 12.dp))
        }
        return
    }

    GroupTitle("Which radio is it?")
    Group {
        FlashBoard.ALL.forEach { b ->
            GroupRow(b.name, last = b == FlashBoard.ALL.last(), leading = { RadioButton(selected = b == board, onClick = null) }) {
                board = b; own = null; erase = false; Flasher.reset()
            }
        }
    }

    GroupTitle("Plug it in")
    Card2 {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(tr("1. Connect the radio to the phone with a USB cable. A small USB adapter may be needed."), style = MaterialTheme.typography.bodyMedium)
            Text(tr("2. Tap Install, and Allow when Android asks."), style = MaterialTheme.typography.bodyMedium)
            Text(tr("3. Leave the cable in until it says ready."), style = MaterialTheme.typography.bodyMedium)
        }
    }

    GroupTitle("Start over")
    Group {
        SwitchRow("Erase everything on the radio", "Factory reset. Leave it off for an ordinary update.", erase, last = true) { erase = it }
    }
    if (erase) {
        Text(
            tr("This cannot be undone. The radio loses its identity, name, radio settings, contacts, administrators, stored messages, sensor setup and Bluetooth pairings. Afterwards it is a new radio that others have to add again."),
            Modifier.padding(horizontal = 16.dp, vertical = 4.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium,
        )
    }
    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text(tr("Erase everything?")) },
            text = { Text(tr("The radio's identity and everything stored on it is removed. It cannot be brought back.")) },
            confirmButton = { TextButton(onClick = { confirm = false; install() }) { Text(tr("Yes, erase the radio"), color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text(tr("Cancel")) } },
        )
    }

    Button(
        onClick = { if (erase) confirm = true else install() },
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp).fillMaxWidth().height(56.dp),
    ) { Text(tr("Install")) }

    if (state.done) Hint(state.step)
    if (state.error.isNotEmpty() || readError) {
        Text(
            tr(if (readError) "Could not read the file." else state.error),
            Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium,
        )
    }
    TextButton(onClick = { pick.launch(arrayOf("*/*")) }, modifier = Modifier.padding(horizontal = 8.dp)) {
        Text(tr(if (own == null) "Use my own firmware file instead" else "Using your own file. Choose another"))
    }
    Hint("Without your own file the newest version is downloaded from the internet first.")
    FirmwareKept()
}

/** The choice to keep the newest firmware on the phone, and what is kept now. */
@Composable
private fun FirmwareKept() {
    val ctx = LocalContext.current
    val status by FirmwareLibrary.status.collectAsState()
    var keep by remember { mutableStateOf(Node.prefs.keepFirmware) }

    GroupTitle("Without internet")
    Group {
        SwitchRow("Keep the newest firmware on this phone", "About 7 MB, fetched on Wi-Fi when a new version comes", keep, last = true) {
            keep = it
            Node.prefs.keepFirmware = it
            if (it) FirmwareLibrary.update(ctx) else FirmwareLibrary.remove(ctx)
        }
    }
    if (!keep) return
    Hint(
        when {
            status.busy -> "Fetching firmware…"
            status.files == 0 -> "Nothing is kept yet."
            else -> tr("Version {0} is on this phone, for {1} kinds of radio.", status.version.ifEmpty { "?" }, status.files)
        },
    )
    if (status.error.isNotEmpty()) Text(tr(status.error), Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
    TextButton(onClick = { FirmwareLibrary.update(ctx) }, enabled = !status.busy, modifier = Modifier.padding(horizontal = 8.dp)) { Text(tr("Look for a new version now")) }
}
