package dk.maarse.app

import dk.maarse.app.ToneRules.Note
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TonesTest {
    @Test
    fun notesAndGrid() {
        val beeps = listOf(Note(93, 70), Note(0, 40), Note(98, 110))
        assertEquals(beeps, ToneRules.notes(ToneRules.bytes(beeps)))
        assertArrayEquals(byteArrayOf(0xDD.toByte(), 0x03), ToneRules.bytes(listOf(Note(93, 70))))
        assertNull(ToneRules.toGrid(beeps))
        val grid = ToneRules.toGrid(listOf(Note(84, 160), Note(0, 160), Note(96, 320)))!!
        assertEquals(ToneRules.Grid(160, listOf(84, 0, 96, 96)), grid)
        assertEquals(listOf(Note(84, 160), Note(0, 160), Note(96, 320)), ToneRules.fromCells(grid.cells + listOf(0, 0), 160))
        assertEquals(8, ToneRules.name("æøåæøåæøåæøå").length)
    }

    @Test
    fun ringtoneAndMidi() {
        val tune = ToneRules.rtttl("Charge:d=8,o=5,b=140:g,c6,e6,4g6,e6,2g6")!!
        assertEquals("Charge", tune.name)
        assertEquals(6, tune.notes.size)
        assertEquals(79, tune.notes[0].pitch)
        assertNull(ToneRules.rtttl("hello"))
        // 480 ticks a beat at 120 bpm: C5, a rest, then E5 over C5.
        val track = intArrayOf(0, 0x90, 72, 100, 0x83, 0x60, 0x80, 72, 0, 0x83, 0x60, 0x90, 72, 100, 0, 76, 100, 0x83, 0x60, 0x80, 76, 0, 0, 72, 0, 0, 0xff, 0x2f, 0)
        val head = "MThd".map { it.code } + listOf(0, 0, 0, 6, 0, 0, 0, 1, 1, 0xe0) + "MTrk".map { it.code } + listOf(0, 0, 0, track.size)
        val file = (head + track.toList()).map { it.toByte() }.toByteArray()
        assertEquals(listOf(Note(72, 500), Note(0, 500), Note(76, 500)), ToneRules.midi(file)!!.notes)
        assertNull(ToneRules.midi(ByteArray(3)))
    }
}
