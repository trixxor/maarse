package dk.maarse.app

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update

/**
 * Radio tones: the tunes of the buzzer on a WisMesh Tag (maarse-core/src/tones.rs; the web client has
 * the same rules in maarse-client/index.html). A tune is a list of notes: MIDI note (0 = pause) and length.
 */
object ToneRules {
    data class Note(val pitch: Int, val ms: Int)
    data class Grid(val step: Int, val cells: List<Int>)
    data class Tune(val name: String, val notes: List<Note>)

    const val MAX_MS = 5000
    const val MAX_NOTES = 64
    const val SLOTS = 8
    /** Tone id of the first own slot; 1.. are built in, 0 is silent. */
    const val OWN = 16
    const val PAGE = 8
    /** PlayTone with this kind plays the notes sent with it. */
    const val PLAY_NOTES = 255
    const val MAX_NAME_BYTES = 16
    /** The rows of the simple grid, highest first. */
    val ROWS = listOf(96, 95, 93, 91, 89, 88, 86, 84)
    val SPEEDS = listOf("Slow" to 250, "Normal" to 160, "Fast" to 100)
    val KINDS = listOf(
        "Direct message" to "Someone writes to you",
        "You are mentioned" to "Your name in a chat",
        "Private group" to "",
        "Channel" to "Public and shared channels",
        "Sensor alarm" to "From your own sensors",
        "Official warning" to "Severe alerts",
        "Are you OK?" to "A check-in is waiting",
        "MeshCore message" to "The other network",
    )
    const val KIND_CHECK_IN = 6
    const val KIND_MESHCORE = 7

    fun total(notes: List<Note>) = notes.sumOf { it.ms }

    fun bytes(notes: List<Note>): ByteArray {
        val out = ByteArray(notes.size * 2)
        notes.forEachIndexed { i, n ->
            val v = (n.pitch and 127) or ((n.ms / 10) shl 7)
            out[2 * i] = v.toByte()
            out[2 * i + 1] = (v shr 8).toByte()
        }
        return out
    }

    fun notes(b: ByteArray): List<Note> = (0 until b.size / 2).map {
        val v = (b[2 * it].toInt() and 255) or ((b[2 * it + 1].toInt() and 255) shl 8)
        Note(v and 127, (v shr 7) * 10)
    }

    /** The squares of a tune, or null if the simple grid cannot show it exactly. */
    fun toGrid(notes: List<Note>): Grid? {
        if (total(notes) > MAX_MS) return null
        val step = listOf(160, 100, 250).firstOrNull { s -> notes.all { it.ms % s == 0 && (it.pitch == 0 || it.pitch in ROWS) } } ?: return null
        return Grid(step, notes.flatMap { n -> List(n.ms / step) { n.pitch } })
    }

    /** Squares side by side in one row are one longer note. */
    fun fromCells(cells: List<Int>, step: Int): List<Note> {
        val out = mutableListOf<Note>()
        for (p in cells.dropLastWhile { it == 0 }) {
            val last = out.lastOrNull()
            if (last != null && last.pitch == p) out[out.lastIndex] = Note(p, last.ms + step) else out.add(Note(p, step))
        }
        return out
    }

    /** Notes outside the radio's range move by whole octaves; the tune is cut at 5 s and 64 notes. */
    fun fit(notes: List<Note>): List<Note> {
        val out = mutableListOf<Note>()
        var total = 0
        for (n in notes) {
            var p = n.pitch
            if (p != 0) {
                while (p < 72) p += 12
                while (p > 107) p -= 12
            }
            val ms = minOf((n.ms + 5) / 10 * 10, MAX_MS - total)
            if (ms < 10) continue
            if (out.size >= MAX_NOTES) break
            out.add(Note(p, ms))
            total += ms
        }
        return out
    }

    /** Ringtone text (RTTTL): "name:d=4,o=6,b=63:c,e,g". */
    fun rtttl(text: String): Tune? {
        val parts = text.trim().split(":")
        if (parts.size != 3) return null
        val def = mutableMapOf("d" to 4, "o" to 6, "b" to 63)
        for (kv in parts[1].split(",")) {
            val s = kv.trim().lowercase().split("=")
            val v = s.getOrNull(1)?.toIntOrNull() ?: continue
            if (s[0] in def && v > 0) def[s[0]] = v
        }
        val pattern = Regex("""^(\d*)([a-hp])(#?)(\.?)(\d?)(\.?)$""")
        val notes = parts[2].split(",").map { raw ->
            val m = pattern.find(raw.trim().lowercase()) ?: return null
            val (len, name, sharp, dot, octave, dot2) = m.destructured
            var ms = 240000.0 / def.getValue("b") / (len.toIntOrNull()?.takeIf { it > 0 } ?: def.getValue("d"))
            if (dot.isNotEmpty() || dot2.isNotEmpty()) ms *= 1.5
            val semi = mapOf("c" to 0, "d" to 2, "e" to 4, "f" to 5, "g" to 7, "a" to 9, "b" to 11, "h" to 11)[name]
            val pitch = if (semi == null) 0 else 12 * ((octave.toIntOrNull() ?: def.getValue("o")) + 1) + semi + sharp.length
            Note(pitch, maxOf(10, Math.round(ms).toInt()))
        }
        return fit(notes).takeIf { it.isNotEmpty() }?.let { Tune(parts[0].trim().ifEmpty { "My tune" }, it) }
    }

    private data class MidiEvent(val tick: Long, val tempo: Long, val note: Int, val on: Boolean)

    /** A MIDI file: the highest note sounding at each moment, the drum channel left out. */
    fun midi(b: ByteArray): Tune? {
        fun byte(o: Int) = if (o < b.size) b[o].toInt() and 255 else 0
        fun word(o: Int, n: Int): Long { var v = 0L; for (i in 0 until n) v = v * 256 + byte(o + i); return v }
        fun tag(o: Int) = (0 until 4).joinToString("") { byte(o + it).toChar().toString() }
        if (tag(0) != "MThd") return null
        val division = word(12, 2)
        if (division == 0L || division and 0x8000L != 0L) return null
        val events = mutableListOf<MidiEvent>()
        var at = 8 + word(4, 4)
        while (at + 8 <= b.size) {
            val start = at.toInt()
            val end = minOf(b.size.toLong(), at + 8 + word(start + 4, 4)).toInt()
            at = end.toLong()
            if (tag(start) != "MTrk") continue
            var o = start + 8
            var tick = 0L
            var status = 0
            fun vlq(): Long { var v = 0L; var c: Int; do { c = byte(o++); v = v * 128 + (c and 127) } while (c and 128 != 0 && o < end); return v }
            while (o < end) {
                tick += vlq()
                var s = byte(o)
                if (s and 128 != 0) o++ else s = status
                if (s == 0xff) {
                    val type = byte(o++)
                    val n = vlq()
                    if (type == 0x51) events.add(MidiEvent(tick, word(o, 3), 0, false))
                    o += minOf(n, b.size.toLong()).toInt()
                    continue
                }
                if (s == 0xf0 || s == 0xf7) { val n = vlq(); o += minOf(n, b.size.toLong()).toInt(); continue }
                if (s < 128) break
                status = s
                val kind = s shr 4
                val note = byte(o)
                val value = byte(o + 1)
                o += if (kind == 0xc || kind == 0xd) 1 else 2
                if ((kind == 8 || kind == 9) && s and 15 != 9) events.add(MidiEvent(tick, 0, note, kind == 9 && value > 0))
            }
        }
        // Tempo changes first, then note ends, then note starts of the same moment.
        events.sortWith(compareBy({ it.tick }, { if (it.tempo > 0) 0 else if (it.on) 2 else 1 }))
        val notes = mutableListOf<Pair<Int, Double>>()
        val held = sortedMapOf<Int, Int>()
        var ms = 0.0
        var tick = 0L
        var tempo = 500000L
        var started = false
        for (e in events) {
            val dt = (e.tick - tick) * tempo.toDouble() / division / 1000
            tick = e.tick
            val top = if (held.isEmpty()) 0 else held.lastKey()
            if (dt > 0 && (started || top > 0)) {
                started = true
                ms += dt
                val last = notes.lastOrNull()
                if (last != null && last.first == top && !e.on) notes[notes.lastIndex] = top to last.second + dt else notes.add(top to dt)
                if (ms >= MAX_MS) break
            }
            if (e.tempo > 0) tempo = e.tempo
            else if (e.on) held[e.note] = (held[e.note] ?: 0) + 1
            else held[e.note]?.let { if (it > 1) held[e.note] = it - 1 else held.remove(e.note) }
        }
        return fit(notes.map { Note(it.first, Math.round(it.second).toInt()) }).takeIf { it.isNotEmpty() }?.let { Tune("My tune", it) }
    }

    /** A name that fits the radio's 16 bytes. */
    fun name(s: String): String {
        var out = s.trim().ifEmpty { "My tone" }
        while (out.toByteArray().size > MAX_NAME_BYTES) out = out.dropLast(1)
        return out
    }
}

/** The connected radio's tones, and listening to them on this phone. */
object Tones {
    data class Tone(val id: Int, val name: String, val notes: List<ToneRules.Note>)
    /** [kinds] is null until a radio with a buzzer has answered. */
    data class State(val tones: Map<Int, Tone> = emptyMap(), val kinds: List<Int>? = null)
    /** The tune heard now: whose progress bar it is, and when it started. */
    data class Playing(val key: String, val start: Long, val ms: Int)

    val state = MutableStateFlow(State())
    val playing = MutableStateFlow<Playing?>(null)
    private val next = sortedMapOf<Int, Tone>()
    private var asked = 0L
    private var track: AudioTrack? = null
    /** Where every play button sounds: the radio's beeper, or this phone. The screen keeps the choice. */
    var onRadio = false

    /** Asks the radio for its tones; one without a buzzer does not answer. */
    fun ask(force: Boolean = false) {
        val now = SystemClock.elapsedRealtime()
        if (!force && (state.value.kinds != null || now - asked < 20_000)) return
        asked = now
        Node.send(Cmd.getTones())
    }

    fun reset() {
        next.clear()
        asked = 0
        state.value = State()
        stop()
    }

    fun onTone(id: Int, name: String, notes: ByteArray) {
        next[id] = Tone(id, name, ToneRules.notes(notes))
    }

    /** Ends a list of tones, or confirms a new choice. */
    fun onKinds(kinds: List<Int>) {
        val list = if (next.isEmpty()) null else next.toMap()
        next.clear()
        state.update { State(list ?: it.tones, kinds) }
    }

    /** Lets the radio ring for something only this app knows of; the host and the node ring for the rest. */
    fun ring(kind: Int) {
        if (state.value.kinds != null) Node.send(Cmd.playTone(kind, byteArrayOf()))
    }

    fun choose(kind: Int, id: Int) {
        val kinds = state.value.kinds?.toMutableList() ?: return
        kinds[kind] = id
        state.update { it.copy(kinds = kinds) }
        Node.send(Cmd.setToneKinds(kinds))
        state.value.tones[id]?.let { play(it.notes, "ev:$kind") }
    }

    /** Stores a tone: in place of the own tone [id], else in a free slot. False when all are taken. */
    fun save(id: Int?, name: String, notes: List<ToneRules.Note>): Int? {
        val slot = if (id != null && id >= ToneRules.OWN) id - ToneRules.OWN
        else (0 until ToneRules.SLOTS).firstOrNull { ToneRules.OWN + it !in state.value.tones } ?: return null
        Node.send(Cmd.setTone(slot, ToneRules.name(name), ToneRules.bytes(notes)))
        return ToneRules.OWN + slot
    }

    fun delete(id: Int) {
        state.update { it.copy(tones = it.tones - id) }
        Node.send(Cmd.setTone(id - ToneRules.OWN, "", byteArrayOf()))
    }

    /** Stops what was started from the screen, also on the radio. */
    fun hush() {
        if (onRadio && playing.value != null) Node.send(Cmd.playTone(ToneRules.PLAY_NOTES, byteArrayOf()))
        stop()
    }

    fun stop() {
        runCatching { track?.stop(); track?.release() }
        track = null
        playing.value = null
    }

    /** Plays a tune where [onRadio] says: on the radio, or here as a square wave; [key] says whose progress bar moves. */
    fun play(notes: List<ToneRules.Note>, key: String? = null) {
        stop()
        val rate = 22050
        val total = ToneRules.total(notes)
        if (total <= 0) return
        if (onRadio) Node.send(Cmd.playTone(ToneRules.PLAY_NOTES, ToneRules.bytes(notes))) else sound(notes, total, rate)
        if (key != null) playing.value = Playing(key, SystemClock.elapsedRealtime(), total)
    }

    private fun sound(notes: List<ToneRules.Note>, total: Int, rate: Int) {
        val pcm = ShortArray(total * rate / 1000)
        var at = 0
        for (n in notes) {
            val count = minOf(n.ms * rate / 1000, pcm.size - at)
            if (n.pitch != 0) {
                val half = rate / (2 * 440.0 * Math.pow(2.0, (n.pitch - 69) / 12.0))
                for (i in 0 until count) pcm[at + i] = if ((i / half).toInt() % 2 == 0) 3000 else -3000
            }
            at += count
        }
        runCatching {
            val t = AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                .setTransferMode(AudioTrack.MODE_STATIC)
                .setBufferSizeInBytes(pcm.size * 2)
                .build()
            t.write(pcm, 0, pcm.size)
            t.play()
            track = t
        }
    }
}
