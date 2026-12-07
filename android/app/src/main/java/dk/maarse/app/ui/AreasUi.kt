package dk.maarse.app.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text as RawText
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dk.maarse.app.Areas
import dk.maarse.app.RegionLookup
import dk.maarse.app.tr

/** The shown name of an area: "Everywhere" for none, a translated name for the built-in areas, else as typed. */
@Composable
fun areaTitle(scope: String): String = when (scope) {
    "" -> tr("Everywhere")
    "?" -> tr("Other area")
    else -> Areas.titleKey(scope).let { if (it == scope) scope else tr(it) }
}

/** The area chip in a channel header. MeshCore uses the violet marker colour. */
@Composable
fun AreaChip(scope: String, meshcore: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val bg = if (meshcore) Mc.container else MaterialTheme.colorScheme.surfaceContainerHigh
    val fg = if (meshcore) Mc.onContainer else MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier.heightIn(min = 32.dp).widthIn(max = 150.dp).clip(RoundedCornerShape(16.dp)).background(bg).clickable(onClick = onClick).padding(start = 10.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RawText(areaTitle(scope), style = MaterialTheme.typography.labelMedium, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        Icon(Icons.Default.ArrowDropDown, tr("Area"), tint = fg)
    }
}

/** The muted area label on a received message; nothing for "No area". */
@Composable
fun AreaLabel(scope: String) {
    if (scope.isEmpty()) return
    RawText(areaTitle(scope), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/**
 * "Who gets your messages?": Everywhere, Your area (when the phone's position is known), Denmark and more areas with
 * a free text field. [onPick] gets the scope ("" = everywhere).
 */
@Composable
fun AreaSheet(current: String, meshcore: Boolean, onPick: (String) -> Unit, onDismiss: () -> Unit) {
    val ctx = LocalContext.current
    val position = rememberPhonePosition()
    val yours = position?.let { RegionLookup.regionOf(ctx, it.latitude, it.longitude) }
    var typed by remember { mutableStateOf("") }
    val typedOk = typed.isEmpty() || Areas.valid(typed.trim().lowercase())
    EditSheet(tr("Who gets your messages?"), onDismiss) {
        @Composable
        fun option(scope: String, label: String) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp)).clickable { onPick(scope) },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(current == scope, onClick = { onPick(scope) }, colors = if (meshcore) androidx.compose.material3.RadioButtonDefaults.colors(selectedColor = Mc.color) else androidx.compose.material3.RadioButtonDefaults.colors())
                RawText(label, style = MaterialTheme.typography.bodyLarge)
            }
        }
        option("", tr("Everywhere"))
        if (yours != null) option(yours, tr("Your area: {0}", areaTitle(yours)))
        if (yours != "dk") option("dk", areaTitle("dk"))
        SectionLabel("More areas", meshcore = meshcore)
        for (name in Areas.DANISH.filter { it != "dk" && it != yours }) option(name, areaTitle(name))
        // An area typed earlier stays visible and selected.
        if (current.isNotEmpty() && current != yours && current !in Areas.DANISH) option(current, areaTitle(current))
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                typed, { typed = it.take(24) }, Modifier.weight(1f), singleLine = true, isError = !typedOk,
                label = { RawText(tr("Other area name"), maxLines = 1) },
                supportingText = if (typedOk) null else ({ RawText(tr("Use up to 24 letters, digits or -.")) }),
            )
            TextButton(onClick = { onPick(typed.trim().lowercase()) }, enabled = typed.isNotBlank() && typedOk) { RawText(tr("Save")) }
        }
        RawText(
            tr("Only repeaters in this area pass your messages on. You still receive messages from everywhere your radio hears."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 4.dp),
        )
    }
}

/** Filter chips above the messages: All, each area, No area, Other area. [selected] null = All, "" = No area, "?" = Other area. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AreaFilterRow(options: List<String>, selected: String?, onSelect: (String?) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(selected == null, { onSelect(null) }, label = { RawText(tr("All"), maxLines = 1) })
        for (o in options) FilterChip(selected == o, { onSelect(o) }, label = { RawText(if (o.isEmpty()) tr("No area") else areaTitle(o), maxLines = 1) })
    }
}
