package app.dynisland

interface SubListener {
    fun onSubtitle(en: String, fil: String, fin: Boolean, id: Long)
    fun onStatus(s: String)
}

object Native {
    init {
        System.loadLibrary("onnxruntime_mt")
        System.loadLibrary("islandcore")
    }

    @JvmStatic external fun nativeInit(enc: String, dec: String, vocab: String, threads: Int, l: SubListener): Long
    @JvmStatic external fun nativeText(h: Long, uid: Long, text: String, fin: Boolean)
    @JvmStatic external fun nativeSetTranslate(h: Long, t: Boolean)
    @JvmStatic external fun nativeStop(h: Long)
}
