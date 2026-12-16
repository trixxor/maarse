package dk.maarse.app

import android.content.Context
import android.hardware.GeomagneticField
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.os.SystemClock
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File
import kotlin.math.roundToInt

/** The parts of Sight that touch the phone: compass, camera angle and the bearings kept on this device. */
object Sight {
    // ---------- saved bearings (this device only) ----------

    val bearings = MutableStateFlow<List<SightRules.Bearing>>(emptyList())
    private const val KEEP = 50

    private fun file(context: Context) = File(context.applicationContext.filesDir, "sight-bearings.json")

    fun load(context: Context) {
        bearings.value = runCatching { SightRules.parseSaved(file(context).readText()) }.getOrDefault(emptyList())
    }

    private fun keep(context: Context, list: List<SightRules.Bearing>) {
        bearings.value = list
        runCatching { file(context).writeText(SightRules.savedJson(list)) }
    }

    fun add(context: Context, b: SightRules.Bearing) = keep(context, (bearings.value + b).takeLast(KEEP))
    fun delete(context: Context, at: Long) = keep(context, bearings.value.filter { it.at != at })

    // ---------- compass ----------

    /** [heading] is the way the phone faces from true north, [pitch] how far the camera looks up. */
    data class Facing(val heading: Double, val pitch: Double, val poor: Boolean, val errorDeg: Double?)

    fun hasCompass(context: Context): Boolean {
        val m = context.getSystemService(SensorManager::class.java) ?: return false
        return m.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) != null && m.getDefaultSensor(Sensor.TYPE_MAGNETIC_FIELD) != null
    }

    /** Listens to the rotation vector sensor while Sight is open. */
    class Compass(context: Context, private val screenRotation: () -> Int = { 0 }) : SensorEventListener {
        val facing = MutableStateFlow<Facing?>(null)
        private val manager = context.getSystemService(SensorManager::class.java)
        private val smoother = SightRules.Smoother()
        private val matrix = FloatArray(9)
        private var status: Int? = null
        private var declination = 0f

        /** Magnetic north is not true north: how far off depends on where we are. */
        fun setPosition(at: CarMap.Geo) {
            declination = GeomagneticField(at.lat.toFloat(), at.lon.toFloat(), 0f, System.currentTimeMillis()).declination
        }

        fun start() {
            val rotation = manager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR) ?: return
            manager.registerListener(this, rotation, SensorManager.SENSOR_DELAY_UI)
            // Only for its accuracy: the rotation vector does not always report one.
            manager.getDefaultSensor(Sensor.TYPE_MAGNETIC_FIELD)?.let { manager.registerListener(this, it, SensorManager.SENSOR_DELAY_NORMAL) }
        }

        fun stop() {
            manager.unregisterListener(this)
            SignalTools.heading = null
        }

        override fun onSensorChanged(event: SensorEvent) {
            if (event.sensor.type != Sensor.TYPE_ROTATION_VECTOR) return
            SensorManager.getRotationMatrixFromVector(matrix, event.values)
            val magnetic = SightRules.headingFromMatrix(matrix, screenRotation()) ?: return
            val heading = smoother.add(SightRules.norm(magnetic + declination), SystemClock.elapsedRealtime())
            val error = event.values.getOrNull(4)?.takeIf { it >= 0 }?.let { Math.toDegrees(it.toDouble()) }
            SignalTools.heading = heading
            // A new value only when it moved a degree: the screen need not be drawn more often.
            val next = Facing(heading.roundToInt().toDouble(), SightRules.pitchFromMatrix(matrix).roundToInt().toDouble(),
                SightRules.compassPoor(status, error), error?.roundToInt()?.toDouble())
            if (next != facing.value) facing.value = next
        }

        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {
            if (sensor.type == Sensor.TYPE_MAGNETIC_FIELD) status = accuracy
        }
    }

    // ---------- camera ----------

    private const val DEFAULT_FOV = 55.0

    /** The angle the back camera shows across a view of [aspect] (width / height). */
    fun cameraFov(context: Context, aspect: Double): Double = runCatching {
        val manager = context.getSystemService(CameraManager::class.java)
        val back = manager.cameraIdList.map { manager.getCameraCharacteristics(it) }
            .first { it.get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK }
        val size = back.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)!!
        val focal = back.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)!!.first()
        SightRules.horizontalFov(minOf(size.width, size.height).toDouble(), maxOf(size.width, size.height).toDouble(), focal.toDouble(), aspect)
    }.getOrDefault(DEFAULT_FOV)
}
