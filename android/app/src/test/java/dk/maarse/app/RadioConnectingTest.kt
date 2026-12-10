package dk.maarse.app

import org.json.JSONObject
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RadioConnectingTest {
    private fun host(vararg devices: String) = JSONObject("{\"devices\":[" + devices.joinToString(",") + "]}")
    private fun radio(board: Int, state: Int, kind: String = "ble-modem") = "{\"kind\":\"$kind\",\"board\":$board,\"state\":$state}"

    @Test
    fun `a radio that has not answered yet is connecting`() {
        assertTrue(radioConnecting(host(radio(board = 0, state = 255)), expected = false))
    }

    @Test
    fun `this phone's own radio that has not reached the host is connecting`() {
        assertTrue(radioConnecting(host(), expected = true))
        assertFalse(radioConnecting(host(), expected = false))
    }

    @Test
    fun `a radio that answered is not connecting`() {
        assertFalse(radioConnecting(host(radio(board = 3, state = 0)), expected = true))
        // A radio that cannot be updated over the air has answered too.
        assertFalse(radioConnecting(host(radio(board = 0, state = 5)), expected = true))
        assertFalse(radioConnecting(host(radio(board = 3, state = 0), radio(board = 0, state = 255, kind = "usb-modem")), expected = true))
    }

    @Test
    fun `a Wi-Fi radio does not count`() {
        assertFalse(radioConnecting(host(radio(board = 0, state = 255, kind = "wifi-modem")), expected = false))
        assertFalse(radioConnecting(null, expected = true))
    }
}
