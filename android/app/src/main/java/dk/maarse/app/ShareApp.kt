package dk.maarse.app

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.content.FileProvider
import java.io.File
import java.security.MessageDigest

/**
 * Passing the installed app to another phone without internet (the share sheet offers Quick Share and Bluetooth).
 * The pure parts (file name, fingerprint grouping, size) are separate so they can be tested.
 */
object ShareApp {
    const val MIME = "application/vnd.android.package-archive"
    private const val DIR = "share"

    /** "Maarse-0.9.15.apk": only letters, digits, dot and dash survive, so any app can save the file. */
    fun fileName(versionName: String?): String {
        val v = (versionName ?: "").map { if (it.isLetterOrDigit() || it == '.' || it == '-') it else '-' }.joinToString("").trim('-', '.')
        return if (v.isEmpty()) "Maarse.apk" else "Maarse-$v.apk"
    }

    /** "AB12 CD34 ..." in lines of [perLine] groups of four, easy to read aloud and compare. */
    fun groupFingerprint(hex: String, perLine: Int = 4): String {
        val groups = hex.filter { it.isLetterOrDigit() }.uppercase().chunked(4)
        return groups.chunked(perLine).joinToString("\n") { it.joinToString(" ") }
    }

    /** The size in whole megabytes (0 for a small file), for "about {0} MB". */
    fun megabytes(bytes: Long): Long = (bytes + 500_000) / 1_000_000

    fun sha256Hex(bytes: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    /** SHA-256 of the signing certificate, as 64 hex characters, or null when Android does not tell. */
    @Suppress("DEPRECATION")
    fun certFingerprint(ctx: Context): String? = runCatching {
        val info = ctx.packageManager.getPackageInfo(ctx.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
        val signer = info.signingInfo?.apkContentsSigners?.firstOrNull() ?: return null
        sha256Hex(signer.toByteArray())
    }.getOrNull()

    /** The whole APK the Play bundle carries, for a copy that is installed in parts. */
    private const val BUNDLED = "share/maarse.apk"

    private fun inParts(ctx: Context) = !ctx.applicationInfo.splitSourceDirs.isNullOrEmpty()

    private fun bundledSize(ctx: Context): Long? = runCatching { ctx.assets.openFd(BUNDLED).use { it.length } }.getOrNull()

    /** True when what is passed on is the bundled file (signed with another key than a store copy). */
    fun sharesBundled(ctx: Context) = inParts(ctx) && bundledSize(ctx) != null

    /** The signing certificate of the file that is passed on: what the other phone will show. */
    @Suppress("DEPRECATION")
    fun sharedFingerprint(ctx: Context): String? {
        if (!sharesBundled(ctx)) return certFingerprint(ctx)
        return runCatching {
            val file = File(ctx.cacheDir, "bundled.apk")
            ctx.assets.open(BUNDLED).use { input -> file.outputStream().use { input.copyTo(it) } }
            val info = ctx.packageManager.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNING_CERTIFICATES)
            file.delete()
            info?.signingInfo?.apkContentsSigners?.firstOrNull()?.let { sha256Hex(it.toByteArray()) }
        }.getOrNull()
    }

    /** Null when the app can be passed on as one file; otherwise a plain reason. */
    fun cannotShare(ctx: Context): String? {
        val info = ctx.applicationInfo
        if (sharesBundled(ctx)) return null
        if (inParts(ctx)) return "This copy of Må:rse was installed in several parts (for example from a store), so it is not one file that can be passed on."
        if (!File(info.sourceDir).canRead()) return "Android does not let Må:rse read its own file here."
        return null
    }

    fun apkSize(ctx: Context): Long = bundledSize(ctx)?.takeIf { inParts(ctx) } ?: File(ctx.applicationInfo.sourceDir).length()

    /** Copies the installed app to the cache (old copies removed) and returns the file. */
    fun prepare(ctx: Context): File {
        val dir = File(ctx.cacheDir, DIR)
        dir.deleteRecursively()
        dir.mkdirs()
        val name = fileName(ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName)
        val out = File(dir, name)
        if (sharesBundled(ctx)) ctx.assets.open(BUNDLED).use { input -> out.outputStream().use { input.copyTo(it) } }
        else File(ctx.applicationInfo.sourceDir).copyTo(out, overwrite = true)
        return out
    }

    /** The share sheet for the copied app; read permission is granted to whichever app the person picks. */
    fun chooser(ctx: Context, file: File): Intent {
        val uri = FileProvider.getUriForFile(ctx, ctx.packageName + ".files", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = MIME
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return Intent.createChooser(send, "Send the app").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
}
