package app.dynisland

import android.content.Context
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

object ModelStore {
    val files = listOf("stt_encoder.onnx", "stt_decoder.onnx", "stt_joiner.onnx", "stt_tokens.txt", "mt_encoder_int8.onnx", "mt_decoder_int8.onnx", "mt_vocab.json")

    private fun dirs(c: Context) = listOfNotNull(c.getExternalFilesDir("models"), File(c.filesDir, "models"))

    fun dir(c: Context): File? = dirs(c).firstOrNull { d -> files.all { File(d, it).let { f -> f.exists() && f.length() > 0 } } }

    fun ready(c: Context) = dir(c) != null

    fun download(c: Context, base: String, onP: (Int) -> Unit, onD: (String?) -> Unit) {
        Thread {
            try {
                if (base.isBlank()) throw IllegalStateException("No model URL. Copy the 8 model files into Android/data/app.dynisland/files/models/")
                val d = File(c.filesDir, "models").apply { mkdirs() }
                files.forEachIndexed { i, n ->
                    val f = File(d, n)
                    if (f.exists() && f.length() > 0) {
                        onP(((i + 1) * 100) / files.size)
                        return@forEachIndexed
                    }
                    val tmp = File(d, "$n.part")
                    val cn = (URL("$base/$n").openConnection() as HttpURLConnection).apply {
                        connectTimeout = 15000
                        readTimeout = 30000
                        instanceFollowRedirects = true
                    }
                    if (cn.responseCode != 200) throw IllegalStateException("HTTP ${cn.responseCode} for $n")
                    val total = cn.contentLengthLong
                    var got = 0L
                    cn.inputStream.use { ins ->
                        tmp.outputStream().use { out ->
                            val buf = ByteArray(65536)
                            while (true) {
                                val r = ins.read(buf)
                                if (r < 0) break
                                out.write(buf, 0, r)
                                got += r
                                if (total > 0) onP(((i + got.toFloat() / total) * 100f / files.size).toInt())
                            }
                        }
                    }
                    if (!tmp.renameTo(f)) throw IllegalStateException("rename failed for $n")
                }
                File(d, "ggml-tiny.en-q5_1.bin").delete()
                onD(null)
            } catch (e: Exception) {
                onD(e.message ?: "download failed")
            }
        }.start()
    }
}
