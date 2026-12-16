package dk.maarse.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dk.maarse.app.ShareApp
import dk.maarse.app.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Settings > This phone > Share Må:rse with another phone. The PC web client has the same page for phones near the computer. */
@Composable
fun ShareAppPage() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val blocked = remember { ShareApp.cannotShare(ctx) }
    val size = remember { ShareApp.apkSize(ctx) }
    val fingerprint = remember { ShareApp.sharedFingerprint(ctx) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }

    Hint("Send the app to a phone near you. No internet is needed.")
    if (blocked != null) {
        Hint(tr(blocked))
    } else {
        Button(
            onClick = {
                busy = true; error = ""
                scope.launch {
                    val file = runCatching { withContext(Dispatchers.IO) { ShareApp.prepare(ctx) } }
                    busy = false
                    file.onSuccess { runCatching { ctx.startActivity(ShareApp.chooser(ctx, it)) }.onFailure { error = "Could not open the share list." } }
                        .onFailure { error = "Could not copy the app. Is there room on this phone?" }
                }
            },
            enabled = !busy, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth().height(56.dp),
        ) { Text(tr(if (busy) "Getting ready…" else "Send the app")) }
        if (error.isNotEmpty()) Text(tr(error), Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        Hint(tr("The file is {0}. Quick Share takes under a minute, Bluetooth several minutes.", if (ShareApp.megabytes(size) > 0) tr("about {0} MB", ShareApp.megabytes(size)) else tr("a small file")))
    }

    GroupTitle("Check it is the right app")
    Card2 {
        if (fingerprint != null) {
            Text(ShareApp.groupFingerprint(fingerprint), fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyLarge)
        } else Text(tr("Android does not show this phone's app code."), style = MaterialTheme.typography.bodyMedium)
    }
    Hint("The other phone shows the same code under You > Share Må:rse when it has installed the app. If the codes differ, do not use the app.")

    GroupTitle("On the other phone")
    Group {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(
                "1. Accept the file in Quick Share or Bluetooth.",
                "2. Open the file. Android may ask you to allow \"Install unknown apps\" for the app you opened it from. Allow it once.",
                "3. Tap Install.",
            ).forEach { Text(tr(it), style = MaterialTheme.typography.bodyMedium) }
        }
    }
    Hint("If Må:rse is already on that phone, it is updated and keeps its chats. Android only does this when both apps come from the same maker key. If it refuses, remove the old app first, but that also removes its chats.")
}
