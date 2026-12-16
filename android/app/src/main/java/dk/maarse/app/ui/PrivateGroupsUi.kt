package dk.maarse.app.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text as RawText
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dk.maarse.app.GroupOp
import dk.maarse.app.Node
import dk.maarse.app.PrivateGroups

/** Names a new private group. `onDone` gets the conversation, or null. */
@Composable
internal fun NewGroupDialog(onDone: (String?) -> Unit) {
    var name by remember { mutableStateOf("") }
    val owned = Node.hasMemberGroups()
    AlertDialog(
        onDismissRequest = { onDone(null) },
        title = { Text("New private group") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(name, { name = it.take(24) }, Modifier.fillMaxWidth(), label = { Text("Group name") }, singleLine = true)
                Text(if (owned) "You own the group: you let people in and can remove them again." else "Only those you give the invitation to can read and write in the group.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = {
            TextButton(onClick = {
                // The node makes a group with members; it opens when it has arrived (Node.madeGroup).
                if (owned) { Node.createMemberGroup(name.trim()); onDone(null) } else onDone("ch:" + Node.createPrivate(name.trim()))
            }, enabled = name.isNotBlank()) { Text("Create") }
        },
        dismissButton = { TextButton(onClick = { onDone(null) }) { Text("Cancel") } },
    )
}

/** Joins from a pasted or scanned invitation. */
@Composable
internal fun JoinInvitationDialog(onDone: (String?) -> Unit) {
    var text by remember { mutableStateOf("") }
    val invite = PrivateGroups.parse(text)
    val ask = PrivateGroups.parseAsk(text)
    val possible = invite != null || (ask != null && Node.hasMemberGroups())
    val scan = rememberLauncherForActivityResult(com.journeyapps.barcodescanner.ScanContract()) { r -> r.contents?.let { text = it } }
    AlertDialog(
        onDismissRequest = { onDone(null) },
        title = { Text("Join with an invitation") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), label = { Text("Invitation") }, singleLine = true,
                    supportingText = {
                        if (text.isNotBlank() && invite == null && ask == null) Text("This is not a valid invitation.")
                        else if (ask != null && !Node.hasMemberGroups()) Text("Groups with members need the phone or maarse-host as the node.")
                    })
                OutlinedButton(onClick = {
                    scan.launch(com.journeyapps.barcodescanner.ScanOptions().setPrompt("Scan the invitation").setBeepEnabled(false).setOrientationLocked(false))
                }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Scan a QR code") }
                (invite?.name ?: ask?.name)?.let { RawText(it, fontWeight = FontWeight.SemiBold) }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (ask != null) onDone(Node.askToJoin(ask)) else invite?.let { onDone("ch:" + Node.joinPrivate(it.name, it.key)) }
            }, enabled = possible) { Text("Join") }
        },
        dismissButton = { TextButton(onClick = { onDone(null) }) { Text("Cancel") } },
    )
}

/** The invitation of the group `addr`: as a QR code, a link or a direct message; and forgetting the group. */
@Composable
internal fun InviteDialog(addr: String, onForgot: () -> Unit, onDone: () -> Unit) {
    val link = remember(addr) { Node.inviteLink(addr) } ?: return
    var forget by remember { mutableStateOf(false) }
    if (forget) {
        AlertDialog(
            onDismissRequest = { forget = false },
            title = { Text("Forget the group?") },
            text = { Text("The key and the messages are removed from this phone. To get back in you need a new invitation.") },
            confirmButton = { TextButton(onClick = { Node.forgetPrivate(addr); onForgot() }) { Text("Forget") } },
            dismissButton = { TextButton(onClick = { forget = false }) { Text("Cancel") } },
        )
        return
    }
    AlertDialog(
        onDismissRequest = onDone,
        title = { Text("Invitation") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text("Everyone with the invitation can read and write in the group.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                ShareInvitation(link)
                TextButton(onClick = { forget = true }) { Text("Forget the group") }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Close") } },
    )
}

/** The invitation `link` as a QR code, a link to copy and a message to people. */
@Composable
private fun ShareInvitation(link: String) {
    val ctx = LocalContext.current
    val nodes by Node.nodes.collectAsState()
    val nicknames by Node.nicknames.collectAsState()
    val me by Node.me.collectAsState()
    var sentTo by remember(link) { mutableStateOf(emptySet<String>()) }
    val people = remember(nodes, nicknames, me) {
        nodes.values.filter { it.addr != me?.addr && (!it.name.isNullOrBlank() || nicknames.containsKey(it.addr)) }.sortedByDescending { it.lastHeard }.take(12)
    }
    val bmp = remember(link) { qrBitmap(link) }
    Image(bmp.asImageBitmap(), "QR code of the invitation", Modifier.size(200.dp))
    OutlinedButton(onClick = { ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Invitation", link)) },
        Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text("Copy link") }
    if (people.isNotEmpty()) Text("Send as a message to", Modifier.fillMaxWidth(), style = MaterialTheme.typography.labelLarge)
    people.forEach { n ->
        val sent = n.addr in sentTo
        // A button of its own: a tap on a name must not send anything.
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            RawText(friendlyName(Node.label(n.addr)), Modifier.weight(1f))
            if (sent) Text("Sent", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
            else TextButton(onClick = { if (Node.sendText("dm:${n.addr}", link) == null) sentTo = sentTo + n.addr }) { Text("Send") }
        }
    }
}

/** What a group with members is to us, in a few words. */
internal fun memberGroupState(g: Node.MemberGroup): String = when (g.state) {
    0 -> "Waiting to be let in"
    2 -> "You are no longer in this group"
    else -> "Private group"
}

/** A group with members: who asks to join, the members, the invitation and leaving. */
@Composable
internal fun MembersDialog(id: String, onLeft: () -> Unit, onDone: () -> Unit) {
    val groups by Node.groups.collectAsState()
    val me by Node.me.collectAsState()
    val g = groups[id] ?: return
    var remove by remember { mutableStateOf<String?>(null) }
    var leave by remember { mutableStateOf(false) }
    // Only the owner lets in and removes.
    val manages = g.state == 1 && g.role == 2
    val members = g.members.entries.filter { it.value != 3 }.sortedByDescending { it.value }
    val asking = g.members.entries.filter { it.value == 3 }
    remove?.let { a ->
        AlertDialog(
            onDismissRequest = { remove = null },
            title = { Text("Remove from the group?") },
            text = { Text("They keep what they have already received.") },
            confirmButton = { TextButton(onClick = { Node.groupCommand(GroupOp.REMOVE, id, a); remove = null }) { Text("Remove") } },
            dismissButton = { TextButton(onClick = { remove = null }) { Text("Cancel") } },
        )
        return
    }
    if (leave) {
        AlertDialog(
            onDismissRequest = { leave = false },
            title = { Text("Leave the group?") },
            text = { Text("The messages are removed from this phone.") },
            confirmButton = { TextButton(onClick = { Node.groupCommand(GroupOp.LEAVE, id); onLeft() }) { Text("Leave") } },
            dismissButton = { TextButton(onClick = { leave = false }) { Text("Cancel") } },
        )
        return
    }
    @Composable
    fun name(a: String) = if (a == me?.addr) Text("You") else RawText(friendlyName(Node.label(a)))
    AlertDialog(
        onDismissRequest = onDone,
        title = { RawText(g.name) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                if (g.state != 1) Text(memberGroupState(g), color = MaterialTheme.colorScheme.error)
                if (asking.isNotEmpty()) Text("Asks to join", Modifier.fillMaxWidth(), style = MaterialTheme.typography.labelLarge)
                asking.forEach { (a, _) ->
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) { name(a) }
                        TextButton(onClick = { Node.groupCommand(GroupOp.LET_IN, id, a) }) { Text("Let in") }
                        TextButton(onClick = { Node.groupCommand(GroupOp.REFUSE, id, a) }) { Text("No") }
                    }
                }
                if (manages) {
                    Text("Members", Modifier.fillMaxWidth(), style = MaterialTheme.typography.labelLarge)
                    members.forEach { (a, role) ->
                        Column(Modifier.fillMaxWidth()) {
                            name(a)
                            if (role == 2) Text("Owner", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (a != me?.addr) TextButton(onClick = { remove = a }) { Text("Remove") }
                        }
                    }
                    Node.groupLink(id)?.let { link ->
                        Text("The invitation holds no key. You let each person in yourself.", style = MaterialTheme.typography.bodySmall)
                        ShareInvitation(link)
                    }
                }
                Text("A message is marked \"not confirmed\" until the sender's signature has arrived. Over radio that is at the latest every 5th message or 10 minutes later.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (g.role != 2 || members.size <= 1) TextButton(onClick = {
                    if (g.state != 1) { Node.groupCommand(GroupOp.LEAVE, id); onLeft() } else leave = true
                }) { Text(if (g.state != 1) "Remove from my chats" else if (g.role == 2) "Delete the group" else "Leave the group", color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = { TextButton(onClick = onDone) { Text("Close") } },
    )
}

/** As [InvitationBubble], for a group with members. */
@Composable
internal fun AskBubble(ask: PrivateGroups.Ask, mine: Boolean) {
    val groups by Node.groups.collectAsState()
    val state = groups[ask.id]?.state
    Column(Modifier.padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Private group invitation", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
        RawText(ask.name, fontWeight = FontWeight.SemiBold)
        if (mine) return@Column
        if (state == 0) Text("Waiting to be let in", style = MaterialTheme.typography.bodySmall)
        else if (state == 1) Text("It is in your chats", style = MaterialTheme.typography.bodySmall)
        else if (!Node.hasMemberGroups()) Text("Groups with members need the phone or maarse-host as the node.", style = MaterialTheme.typography.bodySmall)
        else OutlinedButton(onClick = { Node.askToJoin(ask) }, Modifier.heightIn(min = 40.dp)) { Text("Ask to join") }
    }
}

/** An invitation in a message: the group's name and a button, not the link with its key. */
@Composable
internal fun InvitationBubble(invite: PrivateGroups.Invite, mine: Boolean) {
    val chans by Node.channels.collectAsState()
    val member = chans.containsKey(PrivateGroups.address(invite.key))
    Column(Modifier.padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Private group invitation", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
        RawText(invite.name, fontWeight = FontWeight.SemiBold)
        if (member) { if (!mine) Text("It is in your chats", style = MaterialTheme.typography.bodySmall) }
        else OutlinedButton(onClick = { Node.joinPrivate(invite.name, invite.key) }, Modifier.heightIn(min = 40.dp)) { Text("Join") }
    }
}
