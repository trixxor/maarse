package dk.maarse.app

import android.app.Presentation
import android.content.Context
import android.graphics.Canvas
import android.hardware.display.DisplayManager
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import androidx.car.app.CarContext
import androidx.car.app.SurfaceContainer

/**
 * A virtual screen on the car's surface: the map tiles at the bottom and the app's own drawing on top.
 * [paint] draws that top layer.
 */
class CarDisplay private constructor(
    private val virtual: android.hardware.display.VirtualDisplay,
    private val presentation: Presentation,
    val map: MapBackground,
    private val overlay: View,
) {
    fun redraw() = overlay.invalidate()

    fun close() {
        runCatching { map.stop() }
        runCatching { presentation.dismiss() }
        runCatching { map.destroy() }
        runCatching { virtual.release() }
    }

    companion object {
        /** Null if the car's surface cannot be used this way; the screen then draws only the plain grid. */
        fun open(context: CarContext, surface: SurfaceContainer, onChanged: () -> Unit, paint: (Canvas) -> Unit): CarDisplay? = runCatching {
            val target = surface.surface ?: return null
            val virtual = context.getSystemService(Context.DISPLAY_SERVICE).let { it as DisplayManager }
                .createVirtualDisplay("maarse-map", surface.width, surface.height, surface.dpi, target, DisplayManager.VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY)
            val presentation = Presentation(context, virtual.display)
            val map = MapBackground(presentation.context, surface.dpi / 160f, onChanged)
            val overlay = object : View(presentation.context) {
                override fun onDraw(canvas: Canvas) = paint(canvas)
            }
            val frame = FrameLayout(presentation.context)
            frame.addView(map.view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            frame.addView(overlay, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            presentation.setContentView(frame)
            presentation.show()
            map.start()
            CarDisplay(virtual, presentation, map, overlay)
        }.onFailure { Node.note("Car map: ${it.message}") }.getOrNull()
    }
}
