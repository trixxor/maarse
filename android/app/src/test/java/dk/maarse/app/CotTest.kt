package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The CoT that ATAK speaks, to and from Må:rse. */
class CotTest {
    private val addr = "0123456789abcdef0123456789abcdef"
    private val atak = "ANDROID-1234abcd"

    private fun chatFromAtak(to: String, text: String, id: String = "GeoChat.$atak.$to.1") =
        "<event version=\"2.0\" uid=\"$id\" type=\"b-t-f\" time=\"2026-12-05T10:00:00.000Z\" start=\"2026-12-05T10:00:00.000Z\" stale=\"2026-12-05T10:01:00.000Z\" how=\"h-g-i-g-o\">" +
            "<point lat=\"0.0\" lon=\"0.0\" hae=\"9999999.0\" ce=\"9999999.0\" le=\"9999999.0\"/>" +
            "<detail><__chat parent=\"RootContactGroup\" groupOwner=\"false\" messageId=\"m1\" chatroom=\"Bob\" id=\"$to\" senderCallsign=\"ALPHA\">" +
            "<chatgrp uid0=\"$atak\" uid1=\"$to\" id=\"$to\"/></__chat><remarks source=\"BAO.F.ATAK.$atak\" to=\"$to\" time=\"2026-12-05T10:00:00.000Z\">$text</remarks></detail></event>"

    @Test fun uidRoundTrips() {
        assertEquals(addr, Cot.addrOf(Cot.uidFor(addr)))
        assertEquals(addr, Cot.addrOf("MAARSE-" + addr.uppercase()))
        assertNull(Cot.addrOf(atak))
        assertNull(Cot.addrOf("MAARSE-short"))
        assertNull(Cot.addrOf("MAARSE-" + "z".repeat(32)))
    }

    @Test fun positionIsWellFormedAndKeepsTheEndpoint() {
        val xml = Cot.position(addr, "Anne <&> \"Ø\"", 56.1, 10.2, 0, "127.0.0.1:4243:udp", 0L)
        assertTrue(xml.contains("uid=\"MAARSE-$addr\""))
        assertTrue(xml.contains("type=\"a-f-G-U-C\""))
        assertTrue(xml.contains("lat=\"56.1\" lon=\"10.2\""))
        assertTrue(xml.contains("callsign=\"Anne &lt;&amp;&gt; &quot;Ø&quot;\""))
        assertTrue(xml.contains("endpoint=\"127.0.0.1:4243:udp\""))
        // The XML parses as XML.
        javax.xml.parsers.DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(xml.byteInputStream())
    }

    @Test fun fixedNodesAreEquipmentAndMissingPositionIsZero() {
        assertTrue(Cot.position(addr, "Hill", 56.0, 10.0, 1, "e", 0L).contains("type=\"a-f-G-E-S\""))
        val none = Cot.position(addr, "Nobody", null, null, null, "e", 0L)
        assertTrue(none.contains("lat=\"0.0\" lon=\"0.0\""))
    }

    @Test fun chatToAtakParsesAsChat() {
        val xml = Cot.chatToAtak(addr, "Anne", atak, "Hello & <welcome>", "m-1", 0L)
        javax.xml.parsers.DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(xml.byteInputStream())
        assertTrue(xml.contains(">Hello &amp; &lt;welcome&gt;</remarks>"))
        assertTrue(xml.contains("type=\"b-t-f\""))
    }

    @Test fun directChatFromAtakIsRead() {
        val c = Cot.parse(chatFromAtak(Cot.uidFor(addr), "Meet at 5 &amp; bring water")) as Cot.In.Chat
        assertEquals(addr, c.toAddr)
        assertEquals(atak, c.atakUid)
        assertEquals("ALPHA", c.atakCallsign)
        assertEquals("Meet at 5 & bring water", c.text)
    }

    @Test fun groupChatAndStrangersAreIgnored() {
        // "All Chat Rooms" is a group: not bridged.
        assertNull(Cot.parse(chatFromAtak("All Chat Rooms", "hi")))
        // A contact that is not a Må:rse contact.
        assertNull(Cot.parse(chatFromAtak("ANDROID-someoneelse", "hi")))
        // Empty text.
        assertNull(Cot.parse(chatFromAtak(Cot.uidFor(addr), "  ")))
    }

    @Test fun ownPositionFromAtakIsRead() {
        val xml = "<event version=\"2.0\" uid=\"$atak\" type=\"a-f-G-U-C\" time=\"t\" start=\"t\" stale=\"t\" how=\"m-g\">" +
            "<point lat=\"56.15\" lon=\"10.21\" hae=\"10\" ce=\"5\" le=\"5\"/><detail><contact callsign=\"ALPHA\" endpoint=\"*:-1:stcp\"/></detail></event>"
        val p = Cot.parse(xml) as Cot.In.Position
        assertEquals(atak, p.uid)
        assertEquals("ALPHA", p.callsign)
        assertEquals(56.15, p.lat, 1e-9)
        assertEquals(10.21, p.lon, 1e-9)
    }

    @Test fun ourOwnContactsAndBadPointsAreNotAtaksPosition() {
        val ours = Cot.position(addr, "Anne", 56.0, 10.0, 0, "e", 0L)
        assertNull(Cot.parse(ours))
        val nowhere = "<event uid=\"$atak\" type=\"a-f-G-U-C\"><point lat=\"0\" lon=\"0\"/></event>"
        assertNull(Cot.parse(nowhere))
        val outside = "<event uid=\"$atak\" type=\"a-f-G-U-C\"><point lat=\"95\" lon=\"10\"/></event>"
        assertNull(Cot.parse(outside))
        // Hostile or other things are not acted on.
        assertNull(Cot.parse("<event uid=\"x\" type=\"a-h-G\"><point lat=\"56\" lon=\"10\"/></event>"))
        assertNull(Cot.parse("not xml"))
        assertNull(Cot.parse("<!DOCTYPE x [<!ENTITY a \"b\">]>" + chatFromAtak(Cot.uidFor(addr), "&a;")))
        assertNull(Cot.parse(chatFromAtak(Cot.uidFor(addr), "x".repeat(Cot.MAX_INPUT))))
    }

    @Test fun numericEntitiesAreDecodedAndBadOnesDropped() {
        assertEquals("Å é", Cot.unesc("&#197; &#xE9;"))
        assertEquals("ab", Cot.unesc("a&#0;b"))
        assertEquals("ab", Cot.unesc("a&#xD800;b"))
        assertNotNull(Cot.unesc("&unknown;"))
    }

    @Test fun streamIsCutIntoEvents() {
        val a = "<event uid=\"1\"><point lat=\"1\" lon=\"2\"/></event>"
        val b = "<event uid=\"2\"></event>"
        val (ev, rest) = Cot.splitStream("<?xml version=\"1.0\"?>$a$b<ev")
        assertEquals(listOf(a, b), ev)
        assertEquals("<ev", rest)
        val (ev2, rest2) = Cot.splitStream(rest + "ent uid=\"3\"></event>")
        assertEquals(1, ev2.size)
        assertEquals("", rest2)
        // An event that never ends does not grow the buffer for ever.
        assertEquals("", Cot.splitStream("<event " + "x".repeat(Cot.MAX_INPUT + 10)).second)
    }

    private val marker = "<event version=\"2.0\" uid=\"962b2f1f-32dc\" type=\"a-h-G\" time=\"t\" start=\"t\" stale=\"t\" how=\"h-g-i-g-o\">" +
        "<point lat=\"57.27\" lon=\"9.92\" hae=\"51.9\" ce=\"9999999.0\" le=\"9999999.0\"/><detail><contact callsign=\"R.5.1\"/>%s<remarks/></detail></event>"

    @Test fun objectsAreMarkersNotPeopleOrChats() {
        assertEquals("962b2f1f-32dc" to "a-h-G", Cot.objectOf(marker.format(""), atak))
        // ATAK's own uid, our contacts and a person's live position are not objects.
        assertNull(Cot.objectOf(marker.format("").replace("962b2f1f-32dc", atak), atak))
        assertNull(Cot.objectOf(marker.format("").replace("962b2f1f-32dc", Cot.uidFor(addr)), atak))
        assertNull(Cot.objectOf(marker.format("").replace("a-h-G", "a-f-G-U-C").replace("h-g-i-g-o", "m-g"), atak))
        assertNull(Cot.objectOf(chatFromAtak(Cot.uidFor(addr), "hi"), atak))
        assertNull(Cot.objectOf("<event uid=\"x\" type=\"t-x-c-t\"/>", atak))
        assertNull(Cot.objectOf(marker.format("x".repeat(Cot.MAX_OBJECT)), atak))
    }

    @Test fun objectsSurviveCompressionAndHostileOnesAreCleaned() {
        val xml = marker.format("<fileshare filename=\"a.zip\" senderUrl=\"http://evil/x\"/><marti><dest callsign=\"A\"/></marti><color argb=\"-1\"/>")
        assertEquals(xml, Cot.unpack(Cot.pack(xml)))
        assertTrue(Cot.pack(xml).size < xml.length)
        val clean = Cot.sanitizeObject(xml, atak)!!
        assertTrue(!clean.contains("fileshare") && !clean.contains("marti") && clean.contains("<color argb=\"-1\"/>"))
        // A bomb: a few bytes that inflate beyond the limit, and plain garbage.
        assertNull(Cot.unpack(Cot.pack("a".repeat(Cot.MAX_OBJECT * 4))))
        assertNull(Cot.unpack(byteArrayOf(1, 2, 3, 4, 5)))
        // A received object may not take over ATAK's own uid.
        assertNull(Cot.sanitizeObject(marker.format("").replace("962b2f1f-32dc", atak), atak))
    }

    @Test fun everyContactGetsItsOwnStableLoopbackAddress() {
        val list = (0 until 200).map { "%04x".format(it * 311 % 65536) + "0".repeat(28) } + listOf("0000" + "1".repeat(28), "0001" + "2".repeat(28))
        val a = Cot.contactHosts(list)
        assertEquals(list.size, a.values.toSet().size)
        assertTrue(a.values.all { it.startsWith("127.0.") && it != "127.0.0.1" && it != "127.0.0.0" })
        assertEquals(a, Cot.contactHosts(list.reversed()))
    }

    @Test fun contactsToShow() {
        fun n(a: String, lat: Double?, lon: Double?, heard: Long) = NodeEntry(a, lat = lat, lon = lon, lastHeard = heard)
        val now = 100L * 3_600_000L
        val list = Cot.contactsToShow(
            listOf(
                n("a", 56.0, 10.0, now - 1000),          // placed and recent
                n("b", 56.0, 10.0, now - 7 * 3_600_000L), // placed but old
                n("c", null, null, now - 1000),           // no position
                n("d", null, null, now - 1000),           // no position, favourite
                n("e", 0.0, 0.0, now - 1000),             // zero position, nicknamed
            ),
            favourites = setOf("d"), nicknamed = setOf("e"), nowMs = now,
        )
        assertEquals(setOf("a", "d", "e"), list.map { it.addr }.toSet())
    }
}
