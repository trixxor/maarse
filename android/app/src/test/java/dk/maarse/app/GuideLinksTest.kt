package dk.maarse.app

import dk.maarse.app.ui.guideLinkOffers
import org.junit.Assert.assertEquals
import org.junit.Test

/** The set-up guide's connection choices per role (the same table as the web client's browser test). */
class GuideLinksTest {
    @Test fun repeaterAndRelayAreNeverOfferedAsAnAntennaForThePhone() {
        for (role in listOf("repeater", "relay")) {
            assertEquals(listOf("wifi", "none"), guideLinkOffers(role, true))
            assertEquals(listOf("none"), guideLinkOffers(role, false))
        }
    }

    @Test fun ownRadioRecommendsTheAntennaForThePhone() {
        assertEquals(listOf("here", "wifi", "none"), guideLinkOffers("own", true))
        assertEquals(listOf("here", "none"), guideLinkOffers("own", false))
    }
}
