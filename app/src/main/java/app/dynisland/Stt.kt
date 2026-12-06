package app.dynisland

import ai.moonshine.voice.AssetDownloader
import ai.moonshine.voice.JNI
import ai.moonshine.voice.ModelCache
import ai.moonshine.voice.ModelSpec
import android.content.Context
import java.io.File

object Stt {
    fun isTl(c: Context) = c.getSharedPreferences("s", 0).getBoolean("tl", false)

    fun arch(tl: Boolean) = if (tl) JNI.MOONSHINE_MODEL_ARCH_TINY_STREAMING else JNI.MOONSHINE_MODEL_ARCH_MEDIUM_STREAMING

    private fun spec(tl: Boolean) = ModelSpec.stt(if (tl) "tl" else "en", arch(tl), false)

    fun dir(c: Context, tl: Boolean): File = ModelCache.directoryFor(c.applicationContext, spec(tl), null)

    fun ready(c: Context, tl: Boolean): Boolean = try {
        AssetDownloader().isModelPresent(dir(c, tl), spec(tl))
    } catch (_: Throwable) {
        false
    }

    fun ensure(c: Context, tl: Boolean, onP: (Int) -> Unit): File {
        val d = dir(c, tl)
        return AssetDownloader().ensureModelPresent(d, spec(tl)) { _, i, n, got, total ->
            val f = if (total > 0) got.toFloat() / total else 0f
            onP((((i - 1) + f) * 100f / maxOf(n, 1)).toInt().coerceIn(0, 100))
        }
    }
}
