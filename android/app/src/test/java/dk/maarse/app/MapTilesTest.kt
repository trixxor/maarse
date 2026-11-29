package dk.maarse.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the map comes from, and what is accepted when the map file is downloaded. */
class MapTilesTest {
    @Test fun theDownloadedFileWinsThenTheOnlineMapThenTheGrid() {
        assertEquals(MapTiles.Source.FILE, MapTiles.source(installed = true, onlineOn = true, internet = true))
        assertEquals(MapTiles.Source.FILE, MapTiles.source(installed = true, onlineOn = false, internet = false))
        assertEquals(MapTiles.Source.ONLINE, MapTiles.source(installed = false, onlineOn = true, internet = true))
        assertEquals(MapTiles.Source.GRID, MapTiles.source(installed = false, onlineOn = false, internet = true))
        assertEquals(MapTiles.Source.GRID, MapTiles.source(installed = false, onlineOn = true, internet = false))
    }

    @Test fun theOfflineStyleReadsTheFileAndTheAppsOwnFontsAndSymbols() {
        val template = """{"glyphs":"{{ORIGIN}}/map/fonts/{fontstack}/{range}.pbf","sprite":"{{ORIGIN}}/map/sprite/light",""" +
            """"sources":{"protomaps":{"url":"pmtiles://{{ORIGIN}}/map/denmark.pmtiles","maxzoom":14}},"layers":[{"maxzoom":12}]}"""
        val style = MapTiles.offlineStyle(template, "/data/user/0/dk.maarse.app/files/map/denmark.pmtiles", maxZoom = 10)
        assertEquals(
            """{"glyphs":"asset://map/fonts/{fontstack}/{range}.pbf","sprite":"asset://map/sprite/light",""" +
                """"sources":{"protomaps":{"url":"pmtiles://file:///data/user/0/dk.maarse.app/files/map/denmark.pmtiles","maxzoom":10}},"layers":[{"maxzoom":12}]}""",
            style,
        )
    }

    private val manifest = """{"schema":1,"build":"20261123","files":[
        {"level":"overview","name":"denmark-overview.pmtiles","bytes":22495666,"sha256":"${"a".repeat(64)}","minzoom":0,"maxzoom":10},
        {"level":"detailed","name":"denmark-detailed.pmtiles","bytes":194000000,"sha256":"${"b".repeat(64)}","minzoom":0,"maxzoom":13}]}"""

    @Test fun theManifestListsTheLevelsThatCanBeDownloaded() {
        val m = MapTiles.manifest(manifest)!!
        assertEquals("20261123", m.build)
        assertEquals(listOf("overview", "detailed"), m.files.map { it.level })
        assertEquals(22495666L, m.files[0].bytes)
    }

    @Test fun aManifestThatCouldWriteElsewhereOrCannotBeCheckedIsRefused() {
        assertNull(MapTiles.manifest("not json"))
        assertNull(MapTiles.manifest("""{"schema":2,"build":"1","files":[]}"""))
        assertTrue(MapTiles.manifest(manifest.replace("denmark-overview.pmtiles", "../x.pmtiles"))!!.files.map { it.level } == listOf("detailed"))
        assertTrue(MapTiles.manifest(manifest.replace("a".repeat(64), "abc"))!!.files.map { it.level } == listOf("detailed"))
    }

    @Test fun aFileLiesNextToItsManifest() {
        assertEquals(
            "https://github.com/trixxor/maarse/releases/download/map-dk/denmark-overview.pmtiles",
            MapTiles.fileUrl(MapTiles.MANIFEST_URL, "denmark-overview.pmtiles"),
        )
    }

    @Test fun onlyACompleteFileWithTheRightChecksumIsInstalled() {
        val dir = java.nio.file.Files.createTempDirectory("map").toFile()
        val part = java.io.File(dir, "x.part")
        val target = java.io.File(dir, "denmark.pmtiles").apply { writeText("old") }
        // The SHA-256 of the three bytes "abc".
        val want = MapTiles.MapFile("overview", "x.pmtiles", 3, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", 10)
        part.writeText("ab")
        assertEquals(MapTiles.Install.INCOMPLETE, MapTiles.install(part, want, target))
        assertTrue(part.exists()) // kept, so the download can carry on
        part.writeText("abd")
        assertEquals(MapTiles.Install.WRONG, MapTiles.install(part, want, target))
        assertTrue(!part.exists())
        assertEquals("old", target.readText())
        part.writeText("abc")
        assertEquals(MapTiles.Install.DONE, MapTiles.install(part, want, target))
        assertEquals("abc", target.readText())
        dir.deleteRecursively()
    }

    @Test fun theMapZoomMatchesTheMetresPerPixel() {
        // At the equator the whole world is 512 pixels wide at zoom 0 on a screen of density 1.
        assertEquals(0.0, MapTiles.zoom(40_075_016.686 / 512, lat = 0.0, density = 1f), 1e-6)
        assertEquals(1.0, MapTiles.zoom(40_075_016.686 / 1024, lat = 0.0, density = 1f), 1e-6)
        // Twice as many screen pixels per map pixel: one zoom step less.
        assertEquals(0.0, MapTiles.zoom(40_075_016.686 / 1024, lat = 0.0, density = 2f), 1e-6)
        // Away from the equator the same ground length is drawn longer.
        assertEquals(-1.0, MapTiles.zoom(40_075_016.686 / 512, lat = 60.0, density = 1f), 1e-6)
    }

    @Test fun metresPerPixelIsTheZoomTurnedAround() {
        val z = MapTiles.zoom(12.5, lat = 56.0, density = 2.75f)
        assertEquals(12.5, MapTiles.metresPerPixel(z, lat = 56.0, density = 2.75f), 1e-9)
    }
}
