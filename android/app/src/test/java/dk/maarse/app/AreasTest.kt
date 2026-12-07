package dk.maarse.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

class AreasTest {
    /** The vectors come from maarse-core/tests/region_vectors.json (found by walking up from the working directory). */
    private fun vectors(): JSONObject {
        var d: File? = File("").absoluteFile
        while (d != null) {
            val f = File(d, "maarse-core/tests/region_vectors.json")
            if (f.exists()) return JSONObject(f.readText())
            d = d.parentFile
        }
        error("maarse-core/tests/region_vectors.json not found")
    }

    @Test fun regionIdMatchesVectors() {
        val list = vectors().getJSONArray("vectors")
        assertEquals(true, list.length() >= 8)
        for (i in 0 until list.length()) {
            val v = list.getJSONObject(i)
            assertEquals("name '${v.getString("name")}'", v.getInt("id"), Areas.regionId(v.getString("name")))
        }
    }

    @Test fun scopeResolving() {
        assertEquals("", Areas.scopeOf(0, emptyList()))
        assertEquals("nordjylland", Areas.scopeOf(Areas.regionId("nordjylland"), emptyList()))
        assertEquals("?", Areas.scopeOf(Areas.regionId("hike"), emptyList()))
        assertEquals("hike", Areas.scopeOf(Areas.regionId("hike"), listOf("hike")))
    }

    @Test fun filterOptions() {
        assertEquals(emptyList<String>(), Areas.filterOptions(listOf("dk", "dk")))
        assertEquals(listOf("dk", "nordjylland", "", "?"), Areas.filterOptions(listOf("", "?", "nordjylland", "dk")))
    }
}
