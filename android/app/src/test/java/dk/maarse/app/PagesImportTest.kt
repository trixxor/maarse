package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The names a page import accepts (the same rules as the host's file manager) and how a USB radio is addressed. */
class PagesImportTest {
    @Test fun acceptsPagesAndPictures() {
        assertTrue(PagesImport.valid("index.mu"))
        assertTrue(PagesImport.valid("news/today.mu"))
        assertTrue(PagesImport.valid("pics/cat-1.JPG"))
    }

    @Test fun refusesOtherNamesAndTypes() {
        assertFalse(PagesImport.valid("../x.mu"))
        assertFalse(PagesImport.valid(".hidden.mu"))
        assertFalse(PagesImport.valid("a b.mu"))
        assertFalse(PagesImport.valid("script.html"))
        assertFalse(PagesImport.valid("noextension"))
        assertFalse(PagesImport.valid(""))
    }

    @Test fun usbAddressesAreTold() {
        assertTrue(UsbRadio.isUsb("usb:303a:7a6e"))
        assertFalse(UsbRadio.isUsb("CD:26:EF:FE:39:01"))
        assertFalse(UsbRadio.isUsb(null))
        assertEquals("usb:", UsbRadio.PREFIX)
    }
}
