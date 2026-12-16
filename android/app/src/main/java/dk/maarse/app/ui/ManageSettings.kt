package dk.maarse.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import dk.maarse.app.PRECISION
import dk.maarse.app.RemoteAdmin
import dk.maarse.app.tr

/**
 * A node's Bluetooth name: what phones see when they scan. Empty gives it back the factory name. Used for the radio
 * connected to this phone and for a node managed from a distance. The same card as in the PC client.
 */
@Composable
internal fun BleNameCard(current: String?, save: (String) -> Unit) {
    var name by remember(current) { mutableStateOf(current ?: "") }
    GroupTitle("Bluetooth name")
    Card2 {
        Text(tr("The name phones and computers see when they scan for this radio, for example Demo-Tag. Letters, digits and common symbols, up to 20 characters. Leave it empty for the factory name (Maarse-xxxx)."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (current == null) Text(tr("The radio has not told its name yet."), style = MaterialTheme.typography.bodySmall)
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(name, { name = it.filter { c -> c.code in 0x20..0x7e }.take(20) }, Modifier.weight(1f), label = { Text("Name") }, singleLine = true, enabled = current != null)
            TextButton(onClick = { save(name) }, enabled = current != null && name.trim() != current) { Text("Save") }
        }
    }
}

/**
 * Everything about a node except its radio settings, for a node you administer: name, regions, position sharing, site and
 * Bluetooth name. Nothing is asked until the person presses the button (every request costs airtime).
 */
@Composable
internal fun NodeSettingsPart() {
    val asked by RemoteAdmin.settingsAsked.collectAsState()
    val name by RemoteAdmin.name.collectAsState()
    val regions by RemoteAdmin.regions.collectAsState()
    val sharing by RemoteAdmin.sharing.collectAsState()
    val site by RemoteAdmin.site.collectAsState()
    val bleName by RemoteAdmin.bleName.collectAsState()
    val any = name != null || regions != null || sharing != null || site != null || bleName != null

    GroupTitle("Node settings")
    Card2 {
        Text(tr("Name, regions, position sharing, site and Bluetooth name of this node. Each change is a short message over the network and costs a little airtime."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (!any) AskState(asked = asked, idle = "The node's settings have not been asked for yet.", waiting = "Settings requested. Waiting for the node to answer…")
        (if (any) OutlinedButton(onClick = { RemoteAdmin.readSettings() }, Modifier.heightIn(min = 48.dp), enabled = asked == null) { Text(if (asked == null) "Ask again" else "Asked, waiting…") }
        else Button(onClick = { RemoteAdmin.readSettings() }, Modifier.heightIn(min = 48.dp), enabled = asked == null) { Text(if (asked == null) "Ask for the node's settings" else "Asked, waiting…") })
    }
    if (!any) return

    name?.let { current ->
        var v by remember(current) { mutableStateOf(current) }
        GroupTitle("Name")
        Card2 {
            Text(tr("Shown to others in the node's announces. Not proven: anyone can pick any name."), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(v, { v = it.take(24) }, Modifier.weight(1f), label = { Text("Name") }, singleLine = true)
                TextButton(onClick = { RemoteAdmin.setName(v) }, enabled = v.trim() != current) { Text("Save") }
            }
        }
    }

    regions?.let { current ->
        var v by remember(current) { mutableStateOf(current.names) }
        GroupTitle("Regions")
        Card2 {
            Text(tr("Channel messages marked with a region only travel where nodes have that region. Leave empty to get everything."), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(v, { v = it }, Modifier.weight(1f), label = { Text("e.g. dk, nordjylland") }, singleLine = true)
                TextButton(onClick = { RemoteAdmin.setRegions(current.strict, v) }, enabled = v.trim() != current.names) { Text("Save") }
            }
        }
    }

    sharing?.let { current ->
        var prec by remember(current) { mutableStateOf(current.prec) }
        var tel by remember(current) { mutableStateOf(current.telemetry) }
        var moves by remember(current) { mutableStateOf(current.moves) }
        GroupTitle("Position sharing")
        Card2 {
            Text(tr("What the node shares in its announces. A fixed node's position is set under Site below."), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            PRECISION.forEachIndexed { i, p ->
                Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { prec = i }, verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(prec == i, { prec = i }); Text(tr(p))
                }
            }
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Share battery and uptime", Modifier.weight(1f))
                Switch(tel, { tel = it })
            }
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("This radio moves (car, bike, backpack)", Modifier.weight(1f))
                Switch(moves, { moves = it })
            }
            TextButton(onClick = { RemoteAdmin.setSharing(prec, (current.lat * 1e7).toInt(), (current.lon * 1e7).toInt(), tel, moves, current.carry) }, enabled = prec != current.prec || tel != current.telemetry || moves != current.moves) { Text("Save") }
        }
    }

    site?.let { current ->
        var height by remember(current) { mutableStateOf(if (current.heightDm > 0) "%.1f".format(java.util.Locale.ROOT, current.heightDm / 10.0) else "") }
        var gain by remember(current) { mutableStateOf(if (current.heightDm > 0) "%.1f".format(java.util.Locale.ROOT, current.gainHdb / 2.0) else "") }
        var owner by remember(current) { mutableStateOf(current.owner) }
        GroupTitle("Site")
        Card2 {
            Text(tr("For a radio on a roof or mast. Sent in its announces, so everything here is public."), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(height, { height = it.filter { c -> c.isDigit() || c == '.' || c == ',' }.take(6) }, Modifier.weight(1f), label = { Text("Antenna height, m") }, singleLine = true)
                OutlinedTextField(gain, { gain = it.filter { c -> c.isDigit() || c == '.' || c == ',' || c == '-' }.take(5) }, Modifier.weight(1f), label = { Text("Antenna gain, dBi") }, singleLine = true)
            }
            OutlinedTextField(owner, { owner = it.take(40) }, Modifier.fillMaxWidth(), label = { Text("Owner: name or call sign (and a contact, if you want it public)") }, singleLine = true)
            TextButton(onClick = {
                val h = height.replace(',', '.').toDoubleOrNull() ?: 0.0
                val g = gain.replace(',', '.').toDoubleOrNull() ?: 0.0
                RemoteAdmin.setSite((h * 10).toInt().coerceIn(0, 65535), (g * 2).toInt().coerceIn(-128, 127), owner.trim())
            }) { Text("Save") }
        }
    }

    bleName?.let { current -> BleNameCard(current) { RemoteAdmin.setBleName(it) } }
}
