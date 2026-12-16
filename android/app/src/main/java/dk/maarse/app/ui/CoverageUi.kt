package dk.maarse.app.ui

import android.content.Context
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import dk.maarse.app.Coverage
import dk.maarse.app.tr

/** The chosen layer of the coverage map, the same on the war driving map and the ordinary one. */
internal object MapLayer {
    var current by mutableStateOf(Coverage.Layer.BEST)
}

private val Violet = Color(0xFFA25CFF)

@Composable
internal fun coverageColor(fill: Coverage.Fill, node: String? = null): Color {
    val cs = MaterialTheme.colorScheme
    return when (fill) {
        Coverage.Fill.STRONG, Coverage.Fill.TODAY -> cs.primary
        Coverage.Fill.MEDIUM, Coverage.Fill.WEEK -> cs.primary.copy(alpha = 0.45f)
        Coverage.Fill.WEAK, Coverage.Fill.MONTH -> Violet
        Coverage.Fill.NONE -> cs.outline
        Coverage.Fill.OLD -> Color(0xFFC08A2E)
        Coverage.Fill.NODE -> Color.hsl(Coverage.hue(node.orEmpty()).toFloat(), 0.55f, 0.5f)
    }
}

/** A chip that opens the list of layers. */
@Composable
internal fun LayerChip() {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("map", Context.MODE_PRIVATE) }
    var open by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { MapLayer.current = Coverage.Layer.entries.firstOrNull { it.name == prefs.getString("layer", null) } ?: Coverage.Layer.BEST }
    Box {
        FilterChip(MapLayer.current != Coverage.Layer.BEST, { open = true }, { Text(tr(MapLayer.current.label) + " ▾") })
        DropdownMenu(open, { open = false }) {
            for (layer in Coverage.Layer.entries) DropdownMenuItem(text = { Text(layer.label) }, onClick = {
                MapLayer.current = layer
                prefs.edit().putString("layer", layer.name).apply()
                open = false
            })
        }
    }
}

/** What the colours of the chosen layer mean. */
internal fun layerKeys(layer: Coverage.Layer): List<Pair<Coverage.Fill, String>> = when (layer) {
    Coverage.Layer.BEST, Coverage.Layer.UP -> listOf(Coverage.Fill.STRONG to "Strong · 0 dB or more", Coverage.Fill.MEDIUM to "Medium · 0 to -10 dB",
        Coverage.Fill.WEAK to "Weak · below -10 dB", Coverage.Fill.NONE to "No coverage")
    Coverage.Layer.REPEATER -> listOf(Coverage.Fill.NONE to "No coverage")
    Coverage.Layer.DEAD -> listOf(Coverage.Fill.NONE to "No coverage")
    Coverage.Layer.AGE -> listOf(Coverage.Fill.TODAY to "Today", Coverage.Fill.WEEK to "This week", Coverage.Fill.MONTH to "This month", Coverage.Fill.OLD to "Older")
}
