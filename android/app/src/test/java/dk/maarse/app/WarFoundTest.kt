package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WarFoundTest {
    @Test fun `points add up, the best signal and the farthest distance are kept, the first time stays`() {
        var all = WarFound.record(emptyMap(), "a", -5, 1000.0, 100L)
        all = WarFound.record(all, "a", 8, 4200.0, 200L)
        all = WarFound.record(all, "a", 2, 900.0, 300L)
        val a = all.getValue("a")
        assertEquals(3, a.points); assertEquals(8, a.bestSnr); assertEquals(4200.0, a.farthestM!!, 0.0); assertEquals(100L, a.firstAt)
    }

    @Test fun `a repeater heard only in passing is found but has no point`() {
        val all = WarFound.record(emptyMap(), "a", 3, null, 5L, point = false)
        assertEquals(0, all.getValue("a").points); assertNull(all.getValue("a").farthestM)
    }

    @Test fun `sorting and the summary`() {
        var all = WarFound.record(emptyMap(), "a", -9, 11400.0, 30L)
        all = WarFound.record(all, "b", 11, 4200.0, 10L)
        all = WarFound.record(all, "c", 2, 6200.0, 20L)
        all = WarFound.record(all, "b", 11, 4200.0, 40L)
        assertEquals(listOf("a", "c", "b"), WarFound.sorted(all.values, WarFound.Order.NEWEST).map { it.addr })
        assertEquals(listOf("b", "c", "a"), WarFound.sorted(all.values, WarFound.Order.STRONGEST).map { it.addr })
        assertEquals(listOf("a", "c", "b"), WarFound.sorted(all.values, WarFound.Order.FARTHEST).map { it.addr })
        val sum = WarFound.summary(all.values, before = setOf("c"))
        assertEquals(3, sum.found); assertEquals(2, sum.new); assertEquals(4, sum.points); assertEquals(11, sum.bestSnr); assertEquals(11400.0, sum.farthestM!!, 0.0)
    }

    @Test fun `distances and signals are written plainly`() {
        assertEquals("850 m", WarFound.km(850.0)); assertEquals("%.1f km".format(4.2), WarFound.km(4200.0)); assertEquals("–", WarFound.km(null))
        assertEquals("+11 dB", WarFound.db(11)); assertEquals("-6 dB", WarFound.db(-6)); assertEquals("–", WarFound.db(null))
    }
}
