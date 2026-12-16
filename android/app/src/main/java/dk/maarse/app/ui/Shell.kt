package dk.maarse.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.outlined.Hub
import androidx.compose.material.icons.outlined.Map
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.People
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.key
import androidx.compose.runtime.DisposableEffect
import androidx.core.view.WindowInsetsControllerCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowCompat
import androidx.compose.ui.platform.LocalView
import androidx.compose.foundation.layout.Spacer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.TextButton
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dk.maarse.app.History
import dk.maarse.app.Node
import dk.maarse.app.Sensors
import kotlinx.coroutines.delay

/** The four places in the bottom bar, as in the common chat apps. Sensors and Pages are parts of Contacts; everything
 * about me, the radio, the network and the tools is under You. */
enum class Tab(val title: String) { CHATS("Chats"), MAP("Map"), CONTACTS("Contacts"), YOU("You") }

/** Pages behind the You place. */
enum class MePage(val title: String) {
    ACCOUNT("Account and devices"), MESHCORE("MeshCore setup"), NODE("Name and position"), RADIO("Role and regions"), APP("Notifications and sounds"), ATAK("ATAK"),
    HOST("Internet and sharing"), FIRMWARE("Firmware"), FLASH("New radio by cable"), TONES("Radio tones"), WARDRIVING("War driving"), WAR_FOUND("Found on this trip"),
    EXPERIMENTAL("Tools"), RADIOHOME("Radio"), NETHOME("Network"), TROUBLE("Troubleshooting"), X_SPECTRUM("Spectrum"), X_RECORDINGS("Recordings"), X_GPS("GPS"), X_NEIGHBOURS("Signal per neighbour"), X_POWER("Battery and temperature"), X_PING("Ping test"), X_CRAWL("Network crawl"), X_DHT("DHT check"), X_SIGHT("Sight"), X_AIM("Antenna aiming"), X_WALK("Range walk"), X_FOX("Fox hunt"), X_OK("Are you OK?"), X_JOURNEY("A message's journey"),
    TRAFFIC("Traffic and debugging"), APPEARANCE("Appearance and language"),
    BATCH("Change several repeaters"),
    SHARE_PAGES("Your pages"),
    SHARE_APP("Share Må:rse with another phone"),
}

sealed interface Screen {
    data object Home : Screen
    data class Chat(val conv: String) : Screen
    data class Contact(val addr: String) : Screen
    /** Manage another node you administer: status, neighbours, radio change on trial. */
    data class Manage(val addr: String) : Screen
    /** New chat: join a channel, add by QR code or link, or pick one of your people. */
    data object NewChat : Screen
    /** The top of the You place. */
    data object Me : Screen
    data class Page(val page: MePage) : Screen
    data class Net(val page: NetPage) : Screen
    data object Welcome : Screen
    data object WelcomeAccount : Screen
    data object WelcomeShare : Screen
    data object WelcomeRadio : Screen
    /** Sensors (Nodes > Sensors): one sensor, the start page, the designer, a rule and the test-and-send page. */
    data class Sensor(val node: String) : Screen
    data object SensorStart : Screen
    data object SensorDesign : Screen
    data class SensorRule(val index: Int) : Screen
    data object SensorSend : Screen
}

/** One screen as text ("kind:argument", with ; and newlines escaped), for [Nav.save]. */
internal fun encodeScreen(s: Screen): String {
    fun e(x: String) = java.net.URLEncoder.encode(x, "UTF-8")
    return when (s) {
        Screen.Home -> "home"
        is Screen.Chat -> "chat:" + e(s.conv)
        is Screen.Contact -> "contact:" + e(s.addr)
        is Screen.Manage -> "manage:" + e(s.addr)
        Screen.NewChat -> "newchat"
        Screen.Me -> "me"
        is Screen.Page -> "page:" + s.page.name
        is Screen.Net -> "net:" + s.page.name
        is Screen.Sensor -> "sensor:" + e(s.node)
        Screen.SensorStart -> "sensorstart"
        Screen.SensorDesign -> "sensordesign"
        is Screen.SensorRule -> "sensorrule:" + s.index
        Screen.SensorSend -> "sensorsend"
        else -> "home"
    }
}

internal fun decodeScreen(t: String): Screen? {
    fun d(x: String) = java.net.URLDecoder.decode(x, "UTF-8")
    val arg = t.substringAfter(":", "")
    return when (t.substringBefore(":")) {
        "chat" -> Screen.Chat(d(arg))
        "contact" -> Screen.Contact(d(arg))
        "manage" -> Screen.Manage(d(arg))
        "newchat" -> Screen.NewChat
        "me" -> Screen.Me
        "page" -> MePage.entries.firstOrNull { it.name == arg }?.let { Screen.Page(it) }
        "net" -> NetPage.entries.firstOrNull { it.name == arg }?.let { Screen.Net(it) }
        "sensor" -> Screen.Sensor(d(arg))
        "sensorstart" -> Screen.SensorStart
        "sensordesign" -> Screen.SensorDesign
        "sensorrule" -> arg.toIntOrNull()?.let { Screen.SensorRule(it) }
        "sensorsend" -> Screen.SensorSend
        else -> null
    }
}

/**
 * Navigation: four places in a bar (Chats, Map, Contacts, You). Each place has a small stack of screens
 * (a chat, a contact, a sub-page). Sub-pages and chats have a back arrow and no bar.
 * Back: one step back; with nothing left to go back to it goes to Chats, and from Chats it leaves the app.
 * A tap on a place always shows its top; only an open chat is remembered (it is a screen of its own).
 */
class Nav(start: Screen) {
    private val stacks = Tab.entries.associateWith { mutableStateListOf<Screen>() }
    var tab by mutableStateOf(Tab.CHATS)
    var sheet by mutableStateOf(false)
    /** Wide windows: the list beside the open screen was touched last. */
    var listTouched = false
    /** The first-start screens (no bar), until they are done. */
    var welcome by mutableStateOf(start.takeIf { it == Screen.Welcome || it == Screen.WelcomeAccount || it == Screen.WelcomeShare || it == Screen.WelcomeRadio })
    val top: Screen get() = welcome ?: stacks.getValue(tab).lastOrNull() ?: Screen.Home
    /** A MeshCore conversation is open on the Chats place: it is a screen without the bar. */
    val mcChatOpen: Boolean get() = welcome == null && tab == Tab.CHATS && stacks.getValue(tab).isEmpty() && McNav.open != null
    val canGoBack get() = mcChatOpen || stacks.getValue(tab).isNotEmpty() || tab != Tab.CHATS
    fun clearChats() = stacks.getValue(Tab.CHATS).clear()
    fun go(s: Screen) {
        // Picked in the list beside an open screen: it takes that screen's place.
        if (listTouched) {
            listTouched = false
            val st = stacks.getValue(tab)
            st.clear()
        }
        when {
            s == Screen.Welcome || s == Screen.WelcomeAccount || s == Screen.WelcomeShare || s == Screen.WelcomeRadio -> welcome = s
            // Pages is a part of Nodes now.
            s == Screen.Net(NetPage.PAGES) -> { select(Tab.CONTACTS, reset = false); NodesNav.showPages() }
            s == Screen.Me -> select(Tab.YOU)
            else -> stacks.getValue(tab).add(s)
        }
    }
    fun back() {
        val st = stacks.getValue(tab)
        if (st.isNotEmpty()) st.removeAt(st.lastIndex)
        else if (mcChatOpen) { McNav.open = null; Node.mcAsk("overview") }
        else if (tab != Tab.CHATS) tab = Tab.CHATS
    }
    /** The place and the screens of every place as one string, kept across a restart of the activity (dark/light switch, rotation). */
    fun save(): String = tab.name + "\n" + Tab.entries.joinToString("\n") { t -> t.name + "=" + stacks.getValue(t).joinToString(";") { encodeScreen(it) } }
    /** Takes a [save]d state back; anything it does not understand is ignored. */
    fun restore(saved: String) {
        runCatching {
            val lines = saved.split("\n")
            val tabs = Tab.entries.associateBy { it.name }
            lines.drop(1).forEach { l ->
                val t = tabs[l.substringBefore("=")] ?: return@forEach
                val st = stacks.getValue(t)
                st.clear()
                l.substringAfter("=").split(";").filter { it.isNotEmpty() }.mapNotNull { decodeScreen(it) }.forEach { st.add(it) }
            }
            tab = tabs[lines[0]] ?: Tab.CHATS
        }
    }
    /** To a place's top (and leave the first-start screens). */
    fun home(t: Tab? = null) { welcome = null; t?.let { tab = it }; stacks.getValue(tab).clear() }
    fun select(t: Tab, reset: Boolean = true) {
        if (reset) {
            stacks.getValue(t).clear()
            if (t == Tab.CONTACTS) McNav.node = null
        }
        tab = t
    }
}

@Composable
fun AppShell(nav: Nav) {
    LaunchedEffect(Unit) {
        while (true) {
            Node.pollMeshcoreUnread()
            delay(5_000)
        }
    }
    // A spectrum recording arrived (or "View scan" was tapped): show it.
    val recShow by dk.maarse.app.RadioRec.showRequest.collectAsState()
    LaunchedEffect(recShow) {
        if (recShow > 0 && nav.top != Screen.Page(MePage.X_RECORDINGS)) nav.go(Screen.Page(MePage.X_RECORDINGS))
    }
    BackHandler(nav.welcome == null && nav.canGoBack) { nav.back() }
    PagesNav.open = { nav.select(Tab.CONTACTS, reset = false); NodesNav.showPages() }
    PagesNav.contact = { nav.go(Screen.Contact(it)) }
    // Edge to edge: lift the whole app above the keyboard, and hide the tab bar while it is open,
    // so the text field of any screen stays visible.
    @OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
    val keyboardOpen = androidx.compose.foundation.layout.WindowInsets.Companion.isImeVisible
    OwnCodeDialog()
    PairingFailedDialog()
    CheckInDialog()
    val relink by Node.relinkAsked.collectAsState()
    if (relink != null) AlertDialog(
        onDismissRequest = { Node.relinkAsked.value = null },
        title = { Text("A device asks to be linked again") },
        text = { Text("A device asks to be linked to your account again. It was removed, or linked after your backup.") },
        confirmButton = { TextButton(onClick = { Node.relinkAsked.value = null; nav.go(Screen.Page(MePage.ACCOUNT)) }) { Text("Open") } },
        dismissButton = { TextButton(onClick = { Node.relinkAsked.value = null }) { Text("Later") } },
    )
    // Asked once of those who set the app up before the question was part of the welcome.
    var askFirmware by androidx.compose.runtime.remember { mutableStateOf(!dk.maarse.app.Node.prefs.firmwareAsked) }
    if (askFirmware && nav.welcome == null && dk.maarse.app.Node.prefs.onboarded) {
        val ctx = androidx.compose.ui.platform.LocalContext.current
        fun answer(keep: Boolean) {
            dk.maarse.app.Node.prefs.keepFirmware = keep
            askFirmware = false
            if (keep) dk.maarse.app.FirmwareLibrary.update(ctx)
        }
        AlertDialog(
            onDismissRequest = { askFirmware = false },
            title = { Text("Keep radio firmware on this phone?") },
            text = { Text("About 7 MB. Then a radio can be set up by cable without internet. You find it again under New radio by cable.") },
            confirmButton = { TextButton(onClick = { answer(true) }) { Text("Keep it") } },
            dismissButton = { TextButton(onClick = { answer(false) }) { Text("No thanks") } },
        )
    }
    Surface(Modifier.fillMaxSize().imePadding(), color = MaterialTheme.colorScheme.background) {
        val s = nav.top
        if (s == Screen.Welcome) Welcome(nav)
        else if (s == Screen.WelcomeAccount) WelcomeAccount(nav)
        else if (s == Screen.WelcomeShare) WelcomeShare(nav)
        else if (s == Screen.WelcomeRadio) WelcomeRadio(nav)
        else if (PageView.full && s == Screen.Home && nav.tab == Tab.CONTACTS && NodesNav.seg == NodesNav.PAGES) FullPage()
        else if (isWide()) WideLayout(nav, keyboardOpen)
        else {
            val mcChat = nav.mcChatOpen
            // A MeshCore node page (and the repeater screens) has its own back arrow: no place title, no bar.
            val mcNode = s == Screen.Home && nav.tab == Tab.CONTACTS && McNav.node != null
            val onHome = s == Screen.Home && !mcChat && !mcNode
            Column(Modifier.fillMaxSize()) {
                // Screens without the bar keep clear of the system navigation bar themselves.
                Box(Modifier.weight(1f).then(if (onHome) Modifier else Modifier.navigationBarsPadding())) {
                    ScreenContent(nav, s, mcChat)
                }
                if (onHome && !keyboardOpen) BottomBar(nav)
            }
        }
    }
    CallOverlay()
    if (nav.sheet) ConnectionSheet(onDismiss = { nav.sheet = false })
}

/** The four places, on every top screen (not on sub-pages, chats or Settings). */
@Composable
private fun BottomBar(nav: Nav) {
    NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainer) {
        Tab.entries.forEach { t ->
            NavigationBarItem(
                selected = nav.tab == t, onClick = { nav.select(t) },
                // Short labels on one line: a label must never wrap into two lines.
                label = { Text(t.title, maxLines = 1, softWrap = false, overflow = TextOverflow.Clip) },
                colors = NavigationBarItemDefaults.colors(indicatorColor = MaterialTheme.colorScheme.primaryContainer),
                icon = { TabIcon(t) },
            )
        }
    }
}

/** A page alone on the screen; the phone's own bars come back with a swipe. */
@Composable
private fun FullPage() {
    val view = LocalView.current
    DisposableEffect(view) {
        val window = (view.context as? android.app.Activity)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        bars?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars?.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { bars?.show(WindowInsetsCompat.Type.systemBars()) }
    }
    androidx.activity.compose.BackHandler { PageView.full = false }
    Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout)) { PagesPage() }
}

/** One screen (not the first-start ones), used by both layouts. */
@Composable
private fun ScreenContent(nav: Nav, s: Screen, mcChat: Boolean) {
    if (mcChat) Box(Modifier.statusBarsPadding()) { McChatScreen(McNav.open!!, onBack = nav::back) }
    else when (s) {
        Screen.Home -> Home(nav)
        is Screen.Chat -> Box(Modifier.statusBarsPadding()) {
            ChatScreen(s.conv, onBack = nav::back, onContact = { nav.go(Screen.Contact(it)) }, onRoute = { nav.go(Screen.Page(MePage.TRAFFIC)) })
        }
        is Screen.Contact -> Box(Modifier.statusBarsPadding()) {
            ContactPage(s.addr, onBack = nav::back, onChat = { c -> nav.home(Tab.CHATS); nav.go(Screen.Chat(c)) },
                onManage = { nav.go(Screen.Manage(it)) })
        }
        is Screen.Manage -> Box(Modifier.statusBarsPadding()) { ManageNodeScreen(s.addr, onBack = nav::back) }
        Screen.NewChat -> SubPage("New chat", nav::back) {
            NewChatScreen(onOpen = { c -> nav.back(); nav.go(Screen.Chat(c)) }, onDone = { nav.back() })
        }
        Screen.Me -> MeScreen(nav)
        is Screen.Page -> SubPage(s.page.title, nav::back) {
            MePageContent(s.page, onNet = { nav.go(Screen.Net(it)) }, onConnect = { nav.sheet = true }, onRepeaterNode = { nav.select(Tab.CONTACTS, reset = false) }) { nav.go(Screen.Page(it)) }
        }
        is Screen.Net -> SubPage(s.page.title, nav::back) { NetPageContent(s.page) }
        is Screen.Sensor -> SubPage("Sensor", nav::back) {
            SensorDetailScreen(s.node, onBack = nav::back, onEdit = { Sensors.openDesign(it, "blank"); nav.go(Screen.SensorDesign) })
        }
        Screen.SensorStart -> SubPage("Set up a sensor", nav::back) {
            SensorStartScreen(onPick = { Sensors.openDesign(null, it); nav.go(Screen.SensorDesign) }, onImported = { nav.go(Screen.SensorDesign) })
        }
        Screen.SensorDesign -> SubPage("Sensor setup", nav::back) {
            SensorDesignScreen(onRule = { nav.go(Screen.SensorRule(it)) }, onSend = { nav.go(Screen.SensorSend) })
        }
        is Screen.SensorRule -> SubPage("Edit a rule", nav::back) { SensorRuleScreen(s.index, onBack = nav::back) }
        Screen.SensorSend -> SubPage("Test and send", nav::back) { SensorSendScreen() }
        else -> {}
    }

}

/** The layout follows the window, not the device: from 600 dp wide there is room for a rail and two panes. */
@Composable
fun isWide() = LocalConfiguration.current.screenWidthDp >= 600

/** A low window (a phone lying down): the title rows are left out. */
@Composable
fun isShort() = LocalConfiguration.current.screenHeightDp < 480

private val LIST_WIDTH = 300.dp

/**
 * Wide windows: the four places are a rail on the left; chats, nodes and Settings show the list and what was
 * picked side by side. Other sub-pages use the whole window.
 */
@Composable
private fun WideLayout(nav: Nav, keyboardOpen: Boolean) {
    val s = nav.top
    val mcChat = nav.mcChatOpen
    // Picking a MeshCore conversation closes the Må:rse chat beside the list.
    LaunchedEffect(McNav.open) { if (McNav.open != null) nav.clearChats() }
    val you = nav.tab == Tab.YOU
    val detail = s is Screen.Chat || s is Screen.Contact || s is Screen.Manage
    val listPlace = (nav.tab == Tab.CHATS || nav.tab == Tab.CONTACTS) && (s == Screen.Home || detail) &&
        !(nav.tab == Tab.CONTACTS && (McNav.node != null || NodesNav.seg == NodesNav.PAGES))
    Row(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal)).navigationBarsPadding()) {
        when {
            you && (s == Screen.Home || s is Screen.Page || s is Screen.Net) -> {
                Rail(nav, keyboardOpen)
                Box(Modifier.width(LIST_WIDTH).fillMaxHeight().paneTouched(nav, list = true)) { Home(nav) }
                VerticalDivider()
                Box(Modifier.weight(1f).fillMaxHeight().paneTouched(nav, list = false)) {
                    if (s != Screen.Home) key(s) { ScreenContent(nav, s, false) } else PaneHint("Choose a setting")
                }
            }
            listPlace -> {
                Rail(nav, keyboardOpen)
                Box(Modifier.width(LIST_WIDTH).fillMaxHeight().paneTouched(nav, list = true)) { Home(nav) }
                VerticalDivider()
                Box(Modifier.weight(1f).fillMaxHeight().paneTouched(nav, list = false)) {
                    // Keyed: what is typed in one chat must never show up in another.
                    if (mcChat || detail) key(if (mcChat) McNav.open else s) { ScreenContent(nav, s, mcChat) }
                    else PaneHint(if (nav.tab == Tab.CHATS) "Choose a chat" else "Choose a contact")
                }
            }
            else -> {
                if (s == Screen.Home || detail) Rail(nav, keyboardOpen)
                Box(Modifier.weight(1f).fillMaxHeight().paneTouched(nav, list = false)) { key(s) { ScreenContent(nav, s, mcChat) } }
            }
        }
    }
}

/** Remembers which pane was touched last: what is picked in the list replaces what is beside it. */
private fun Modifier.paneTouched(nav: Nav, list: Boolean) = pointerInput(list) {
    awaitPointerEventScope {
        while (true) {
            awaitPointerEvent(PointerEventPass.Initial)
            nav.listTouched = list
        }
    }
}

@Composable
private fun PaneHint(text: String) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** The four places on the left. */
@Composable
private fun Rail(nav: Nav, keyboardOpen: Boolean) {
    if (keyboardOpen && isShort()) return
    NavigationRail(containerColor = MaterialTheme.colorScheme.surfaceContainer) {
        Tab.entries.forEach { t ->
            NavigationRailItem(
                selected = nav.tab == t, onClick = { nav.select(t) },
                label = { Text(t.title, maxLines = 1, softWrap = false, overflow = TextOverflow.Clip) },
                colors = NavigationRailItemDefaults.colors(indicatorColor = MaterialTheme.colorScheme.primaryContainer),
                icon = { TabIcon(t) },
            )
        }
    }
}

/** A place's icon with its unread numbers. */
@Composable
private fun TabIcon(t: Tab) {
    val unread by Node.unread.collectAsState()
    val mc by Node.meshcoreAccess.collectAsState()
    val icon: ImageVector = when (t) {
        Tab.CHATS -> Icons.AutoMirrored.Outlined.Chat; Tab.MAP -> Icons.Outlined.Map
        Tab.CONTACTS -> Icons.Outlined.People; Tab.YOU -> Icons.Outlined.Person
    }
            // Må:rse unread in the primary colour; MeshCore unread as its own small violet badge.
            val n = if (t == Tab.CHATS) unread.values.sum() else 0
            val m = if (t == Tab.CHATS) mc.totalUnread else 0
            if (n > 0 || m > 0) BadgedBox(badge = {
                Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    if (n > 0) Badge(Modifier.border(1.5.dp, MaterialTheme.colorScheme.surfaceContainer, CircleShape), containerColor = MaterialTheme.colorScheme.primary, contentColor = MaterialTheme.colorScheme.onPrimary) { Text("$n") }
                    if (m > 0) Badge(Modifier.border(1.5.dp, MaterialTheme.colorScheme.surfaceContainer, CircleShape), containerColor = Mc.color, contentColor = Mc.onColor) { Text("$m") }
                }
            }) { Icon(icon, null) } else Icon(icon, null)
}

@Composable
private fun SubPage(title: String, onBack: () -> Unit, actions: @Composable () -> Unit = {}, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
            Text(title, Modifier.weight(1f), style = if (title.length > 22) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            actions()
        }
        Box(Modifier.weight(1f)) { content() }
    }
}

/** My picture: the person's initials, or "?" before a name is set. */
@Composable
fun MeAvatar(size: androidx.compose.ui.unit.Dp, onClick: () -> Unit) {
    val me by Node.me.collectAsState()
    val name = me?.name?.takeIf { it.isNotBlank() } ?: "?"
    Box(Modifier.clip(CircleShape).clickable(onClick = onClick)) { Avatar(name, me?.addr ?: "me", size) }
}

@Composable
private fun Home(nav: Nav) {
    if (nav.tab == Tab.CONTACTS && McNav.node != null) {
        Box(Modifier.fillMaxSize().statusBarsPadding()) {
            ContactsScreen(onContact = { nav.go(Screen.Contact(it)) }, onMeshcoreChat = { nav.select(Tab.CHATS, reset = false) })
        }
        return
    }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        // The title of the place; the avatar opens Settings (and Back returns here).
        // The war driving view has its own bar over the map.
        val coverage by History.coverageOn.collectAsState()
        dk.maarse.app.Pages.version.collectAsState().value
        val reading = nav.tab == Tab.CONTACTS && NodesNav.seg == NodesNav.PAGES && dk.maarse.app.Pages.url != null
        if (!(nav.tab == Tab.MAP && coverage) && !(isWide() && isShort() && nav.tab != Tab.YOU) && !reading) Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(nav.tab.title, Modifier.weight(1f), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, maxLines = 1)
            when (nav.tab) {
                Tab.CHATS -> ChatsMenu { nav.go(Screen.NewChat) }
                Tab.YOU -> SettingsViewMenu()
                else -> Box(Modifier.size(48.dp))
            }
        }
        ConnectionBanner { nav.sheet = true }
        Box(Modifier.weight(1f)) {
            when (nav.tab) {
                Tab.CHATS -> ChatsScreen(onOpen = { nav.go(Screen.Chat(it)) }, onAlerts = { nav.go(Screen.Net(NetPage.ALERTS)) },
                    onNew = { nav.go(Screen.NewChat) }, onSensor = { nav.go(Screen.Sensor(it)) })
                Tab.MAP -> MapScreen(onNode = { nav.go(Screen.Contact(it)) }, onSensor = { nav.go(Screen.Sensor(it)) }, onMessage = { nav.go(Screen.Chat(it)) },
                    onWarDriving = { nav.go(Screen.Page(MePage.WARDRIVING)) })
                Tab.CONTACTS -> ContactsScreen(onContact = { nav.go(Screen.Contact(it)) }, onMeshcoreChat = { nav.select(Tab.CHATS, reset = false) }, onPages = {},
                    onAnnounces = { nav.go(Screen.Net(NetPage.ANNOUNCES)) }, onSensor = { nav.go(Screen.Sensor(it)) }, onSensorNew = { nav.go(Screen.SensorStart) },
                    onAdd = { nav.go(Screen.NewChat) })
                Tab.YOU -> MeScreen(nav)
            }
        }
    }
}
