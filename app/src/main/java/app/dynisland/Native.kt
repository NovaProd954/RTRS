package app.dynisland

interface SubListener {
    fun onSubtitle(en: String, fil: String, fin: Boolean, id: Long)
    fun onStatus(s: String)
}

object Native {
    init {
        System.loadLibrary("onnxruntime")
        System.loadLibrary("islandcore")
    }

    @JvmStatic external fun nativeInit(stt: String, enc: String, dec: String, vocab: String, rate: Int, threads: Int, l: SubListener): Long
    @JvmStatic external fun nativePush(h: Long, pcm: ShortArray, n: Int, ch: Int)
    @JvmStatic external fun nativeSetPaused(h: Long, p: Boolean)
    @JvmStatic external fun nativeSetTranslate(h: Long, t: Boolean)
    @JvmStatic external fun nativeStop(h: Long)
}
