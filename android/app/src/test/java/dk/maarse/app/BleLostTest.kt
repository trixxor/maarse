package dk.maarse.app

import android.bluetooth.BluetoothDevice
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BleLostTest {
    private val forget = "The radio no longer accepts this phone's pairing (was its Bluetooth code changed?). " +
        "Forget Maarse-b002 in the phone's Bluetooth settings, then connect again"

    /** Seen on a Galaxy S25 after the code was changed over USB: status 5, again and again. */
    @Test
    fun `a paired radio that refuses the pairing says what to do`() {
        for (status in listOf(5, 137)) assertEquals(forget, bleLostText("Maarse-b002", status, paired = true))
    }

    @Test
    fun `a bond that goes from pairing back to none is a failed pairing`() {
        assertTrue(pairingBroke(before = BluetoothDevice.BOND_BONDING, now = BluetoothDevice.BOND_NONE))
        assertFalse(pairingBroke(before = BluetoothDevice.BOND_BONDING, now = BluetoothDevice.BOND_BONDED))
        assertFalse(pairingBroke(before = BluetoothDevice.BOND_NONE, now = BluetoothDevice.BOND_BONDING))
        // Forgetting a paired radio in the phone's settings is not a pairing that failed.
        assertFalse(pairingBroke(before = BluetoothDevice.BOND_BONDED, now = BluetoothDevice.BOND_NONE))
    }

    @Test
    fun `any other lost connection only gives its status`() {
        assertEquals("Bluetooth connection lost (status 5)", bleLostText("Maarse-b002", 5, paired = false))
        assertEquals("Bluetooth connection lost (status 8)", bleLostText("Maarse-b002", 8, paired = true))
        assertEquals("Bluetooth connection lost (status 19)", bleLostText("Maarse-b002", 19, paired = true))
    }
}
