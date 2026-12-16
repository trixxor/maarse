package dk.maarse.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PrivateGroupsTest {
    private val key = ByteArray(32) { it.toByte() }
    private val link = "maarse:channel?name=Boat%20club&key=AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQTCQKRMFYYDENBWHA5DYPQ"

    /** The same link and address as the web client makes (maarse-client inviteLink, channelAddrOf). */
    @Test fun linkAndAddressMatchTheWebClient() {
        assertEquals(link, PrivateGroups.link("Boat club", key))
        assertEquals("630dcd2966c4336691125448bbb25b4f", PrivateGroups.address(key))
    }

    @Test fun anInvitationIsReadBack() {
        val i = PrivateGroups.parse("  $link \n")!!
        assertEquals("Boat club", i.name)
        assertArrayEquals(key, i.key)
    }

    @Test fun anInvitationInsideAMessageIsFound() {
        assertEquals("Boat club", PrivateGroups.parse("Join us: $link see you")!!.name)
    }

    @Test fun somethingElseIsNotAnInvitation() {
        assertNull(PrivateGroups.parse("maarse:contact?addr=00&key=AAAA"))
        assertNull(PrivateGroups.parse("maarse:channel?name=x&key=AAAA"))
        assertNull(PrivateGroups.parse("hello"))
    }
}
