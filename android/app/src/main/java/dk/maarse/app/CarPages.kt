package dk.maarse.app

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.car.app.CarContext
import androidx.car.app.CarToast
import androidx.car.app.Screen
import androidx.car.app.constraints.ConstraintManager
import androidx.car.app.messaging.model.CarMessage
import androidx.car.app.messaging.model.ConversationCallback
import androidx.car.app.messaging.model.ConversationItem
import androidx.car.app.model.Action
import androidx.car.app.model.CarColor
import androidx.car.app.model.CarIcon
import androidx.car.app.model.CarText
import androidx.car.app.model.Header
import androidx.car.app.model.ItemList
import androidx.car.app.model.ListTemplate
import androidx.car.app.model.MessageTemplate
import androidx.car.app.model.Row
import androidx.car.app.model.Template
import androidx.core.graphics.drawable.IconCompat
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.launch

/** One of the app's icons as a picture: the car may remember resource numbers from before an app update. */
fun carIcon(context: CarContext, id: Int): CarIcon {
    val picture = Bitmap.createBitmap(96, 96, Bitmap.Config.ARGB_8888)
    context.getDrawable(id)?.apply { setBounds(0, 0, 96, 96); draw(Canvas(picture)) }
    return CarIcon.Builder(IconCompat.createWithBitmap(picture)).setTint(CarColor.DEFAULT).build()
}

private fun back(title: String) = Header.Builder().setStartHeaderAction(Action.BACK).setTitle(title).build()

private fun listLimit(context: CarContext) =
    context.getCarService(ConstraintManager::class.java).getContentLimit(ConstraintManager.CONTENT_LIMIT_TYPE_LIST)

/** The answers that can be sent with one touch. */
private fun quickReplies() = listOf(tr("On the road, will answer later"), tr("There in 20 minutes"), tr("I hear you fine here"))

/**
 * The conversations, unread ones first. The car adds the buttons for reading one aloud and for answering by
 * voice; ours adds the quick answers.
 */
class CarMessagesScreen(carContext: CarContext) : Screen(carContext) {
    init {
        lifecycleScope.launch {
            combine(Node.msgVersion, Node.unread, Node.nicknames, Node.channels) { v, u, n, c -> listOf(v, u, n, c) }
                .conflate().collect {
                    invalidate()
                    delay(500)
                }
        }
    }

    override fun onGetTemplate(): Template {
        val unread = Node.unread.value
        val items = ItemList.Builder().setNoItemsMessage(tr("No messages yet"))
        for (conv in CarInbox.order(Node.db.lastPerConv(), unread, listLimit(carContext))) {
            val c = CarInbox.conversation(conv, Node.convTitle(conv), Node.db.messages(conv, CarInbox.MESSAGES), unread[conv] ?: 0, Node::label)
                ?: continue
            val messages = c.lines.map { line ->
                CarMessage.Builder().setSender(CarActions.person(line, conv)).setBody(CarText.create(line.text))
                    .setReceivedTimeEpochMillis(line.ts).setRead(line.read).build()
            }
            val callback = object : ConversationCallback {
                override fun onMarkAsRead() = Node.markRead(conv)
                override fun onTextReply(replyText: String) = Node.reply(conv, replyText)
            }
            val quick = Action.Builder().setIcon(carIcon(carContext, R.drawable.ic_quick))
                .setOnClickListener { screenManager.push(CarQuickReplyScreen(carContext, conv, c.title)) }.build()
            items.addItem(
                ConversationItem.Builder(conv, CarText.create(c.title), CarActions.self(), messages, callback)
                    .setGroupConversation(c.group).addAction(quick).build()
            )
        }
        return ListTemplate.Builder().setHeader(back(tr("Chats"))).setSingleList(items.build()).build()
    }
}

internal class CarQuickReplyScreen(carContext: CarContext, private val conv: String, private val title: String) : Screen(carContext) {
    override fun onGetTemplate(): Template {
        val items = ItemList.Builder()
        quickReplies().forEach { text ->
            items.addItem(Row.Builder().setTitle(text).setOnClickListener {
                Node.reply(conv, text)
                CarToast.makeText(carContext, tr("Sending to {0}", title), CarToast.LENGTH_SHORT).show()
                screenManager.pop()
            }.build())
        }
        return ListTemplate.Builder().setHeader(back(title)).setSingleList(items.build()).build()
    }
}

/** One question before the emergency message goes out. */
internal class CarEmergencyScreen(carContext: CarContext, private val map: CarMapController) : Screen(carContext) {
    override fun onGetTemplate(): Template {
        val to = tr("To #nød and {0} favourites.", Emergency.favourites().size)
        val send = Action.Builder().setTitle(tr("Send")).setBackgroundColor(CarColor.RED).setOnClickListener {
            Emergency.send(map.car())
            CarToast.makeText(carContext, tr("Emergency message sent"), CarToast.LENGTH_LONG).show()
            screenManager.popToRoot()
        }.build()
        val cancel = Action.Builder().setTitle(tr("Cancel")).setOnClickListener { screenManager.pop() }.build()
        return MessageTemplate.Builder(Drive.emergencyText(map.car()) + "\n" + to)
            .setHeader(back(tr("Emergency message"))).addAction(send).addAction(cancel).build()
    }
}
