package dk.maarse.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dk.maarse.app.KnownNodes
import dk.maarse.app.Mapping
import dk.maarse.app.Node
import dk.maarse.app.WarFound
import dk.maarse.app.tr
import androidx.compose.foundation.layout.RowScope

/** The name of a repeater found on a trip: what we know it as, or what the shared server calls it. */
@Composable
private fun foundName(addr: String): String {
    val known by KnownNodes.list.collectAsState()
    val nodes by Node.nodes.collectAsState()
    val own = nodes[addr]?.name?.takeIf { it.isNotBlank() }
    return own ?: known.firstOrNull { it.addr == addr }?.name?.takeIf { it.isNotBlank() } ?: friendlyName(Node.label(addr))
}

@Composable
private fun FoundRow(f: WarFound.Found, isNew: Boolean) {
    Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.size(22.dp).clip(RoundedCornerShape(5.dp)).background(MaterialTheme.colorScheme.primary))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(foundName(f.addr), fontWeight = FontWeight.SemiBold, maxLines = 1, modifier = Modifier.weight(1f, fill = false))
                if (isNew) Text("NEW", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onPrimary, fontWeight = FontWeight.Bold,
                    modifier = Modifier.clip(RoundedCornerShape(8.dp)).background(MaterialTheme.colorScheme.primary).padding(horizontal = 7.dp, vertical = 2.dp))
            }
            Text(tr("{0} points · best {1} · {2} away", f.points, WarFound.db(f.bestSnr), WarFound.km(f.farthestM)),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        SignalBars(f.bestSnr)
    }
}

/** On the War driving page: the first few repeaters found on the trip, and the way to the whole list. */
@Composable
fun WarFoundCard(onAll: () -> Unit) {
    val trip by Mapping.state.collectAsState()
    if (trip.startedAt == 0L || trip.found.isEmpty()) return
    val sum = WarFound.summary(trip.found.values, trip.before)
    GroupTitle("Found on this trip")
    Card2 {
        Text(tr("{0} found · {1} new", sum.found, sum.new), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        for (f in WarFound.sorted(trip.found.values, WarFound.Order.NEWEST).take(3)) FoundRow(f, f.addr !in trip.before)
        OutlinedButton(onClick = onAll, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(tr("See all {0} and statistics", sum.found), maxLines = 1) }
    }
}

@Composable
private fun RowScope.Stat(value: String, label: String) {
    Column(Modifier.weight(1f).clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer).padding(vertical = 12.dp, horizontal = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(value, style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold, maxLines = 1)
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** War driving > Found on this trip: the statistics and every repeater found, sorted as you choose. */
@Composable
fun WarFoundPage() {
    val trip by Mapping.state.collectAsState()
    val context = LocalContext.current
    LaunchedEffect(Unit) { KnownNodes.refresh(context) }
    var order by remember { mutableStateOf(WarFound.Order.NEWEST) }
    if (trip.found.isEmpty()) { Hint("Nothing found yet. Start war driving and drive: the repeaters your radio hears are listed here."); return }
    val sum = WarFound.summary(trip.found.values, trip.before)
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Stat(sum.found.toString(), tr("Repeaters found")); Stat(sum.new.toString(), tr("New to you")); Stat(sum.points.toString(), tr("Points"))
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Stat(WarFound.db(sum.bestSnr), tr("Best signal")); Stat(WarFound.km(sum.farthestM), tr("Farthest heard"))
            Stat("%.1f km".format(trip.distanceM / 1000), tr("Driven"))
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((o, label) in listOf(WarFound.Order.NEWEST to "Newest", WarFound.Order.STRONGEST to "Strongest", WarFound.Order.FARTHEST to "Farthest"))
                FilterChip(order == o, { order = o }, { Text(label) })
        }
    }
    Spacer(Modifier.padding(top = 8.dp))
    Card2 {
        for (f in WarFound.sorted(trip.found.values, order)) FoundRow(f, f.addr !in trip.before)
    }
    Text("NEW means this is the first time this phone has heard it on a trip.", Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
