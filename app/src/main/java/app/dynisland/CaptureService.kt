package app.dynisland

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import ai.moonshine.voice.Transcriber
import ai.moonshine.voice.TranscriptEvent
import ai.moonshine.voice.TranscriptLine
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class CaptureService : Service(), SubListener {
    private val main = Handler(Looper.getMainLooper())
    private var proj: MediaProjection? = null
    private var rec: AudioRecord? = null
    private var island: Island? = null
    private var th: Thread? = null
    private var pcb: MediaProjection.Callback? = null
    @Volatile private var h = 0L
    @Volatile private var live = false
    @Volatile private var paused = false
    private var worker: Thread? = null
    @Volatile private var gen = 0
    private var tl = false
    private val q = LinkedBlockingQueue<FloatArray>()

    override fun onBind(i: Intent?): IBinder? = null

    override fun onStartCommand(i: Intent?, f: Int, id: Int): Int {
        if (i?.action == "STOP") {
            stopSelf()
            return START_NOT_STICKY
        }
        val code = i?.getIntExtra("code", 0) ?: 0
        val data: Intent? = if (Build.VERSION.SDK_INT >= 33) i?.getParcelableExtra("data", Intent::class.java)
        else @Suppress("DEPRECATION") i?.getParcelableExtra("data")
        val lang = Stt.isTl(this)
        if (data == null || !ModelStore.ready(this, lang)) {
            stopSelf()
            return START_NOT_STICKY
        }
        teardown()
        tl = lang
        paused = false
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel("cap", "Live subtitles", NotificationManager.IMPORTANCE_LOW))
        val stop = PendingIntent.getService(this, 1, Intent(this, CaptureService::class.java).setAction("STOP"), PendingIntent.FLAG_IMMUTABLE)
        @Suppress("DEPRECATION")
        val n = Notification.Builder(this, "cap")
            .setContentTitle("Live subtitles running")
            .setContentText("Capturing device audio")
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(0, "Stop", stop).build())
            .build()
        startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        val p = getSystemService(MediaProjectionManager::class.java).getMediaProjection(code, data)
        proj = p
        val cb = object : MediaProjection.Callback() {
            override fun onStop() {
                main.post { stopSelf() }
            }
        }
        pcb = cb
        p.registerCallback(cb, main)
        val cfg = AudioPlaybackCaptureConfiguration.Builder(p)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
            .build()
        val fmt = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(48000)
            .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
            .build()
        val minBuf = AudioRecord.getMinBufferSize(48000, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT)
        val r = try {
            AudioRecord.Builder().setAudioFormat(fmt).setBufferSizeInBytes(maxOf(minBuf, 48000 * 4 / 2)).setAudioPlaybackCaptureConfig(cfg).build()
        } catch (e: Exception) {
            stopSelf()
            return START_NOT_STICKY
        }
        rec = r
        island = Island(this, object : Island.Callbacks {
            override fun onPause(p: Boolean) {
                paused = p
            }
            override fun onMode(m: Int) = Native.nativeSetTranslate(h, m != 2)
            override fun onClose() {
                stopSelf()
            }
        }).also {
            try {
                it.direct = tl
                it.show()
                it.setStatus("Loading models…")
            } catch (e: Exception) {
                stopSelf()
            }
        }
        val md = ModelStore.dir(this)
        if (!tl && md != null) {
            h = Native.nativeInit(
                File(md, "mt_encoder_int8.onnx").path, File(md, "mt_decoder_int8.onnx").path,
                File(md, "mt_vocab.json").path, Runtime.getRuntime().availableProcessors().coerceIn(1, 2), this
            )
            Native.nativeSetTranslate(h, getSharedPreferences("s", 0).getInt("mode", 0) != 2)
        }
        val rate = r.sampleRate
        live = true
        q.clear()
        val my = ++gen
        worker = Thread { sttLoop(rate, my) }.also { it.start() }
        r.startRecording()
        th = Thread {
            val buf = ShortArray(3840)
            var zero = 0
            var flagged = false
            while (live) {
                val k = r.read(buf, 0, buf.size)
                if (k <= 0) continue
                if (q.size < 400) {
                    val m = FloatArray(k / 2)
                    for (j in m.indices) m[j] = (buf[2 * j] + buf[2 * j + 1]) / 65536f
                    q.offer(m)
                }
                var nz = false
                for (j in 0 until k) if (buf[j].toInt() != 0) { nz = true; break }
                if (nz) {
                    zero = 0
                    if (flagged) {
                        flagged = false
                        main.post { island?.setStatus("Listening…") }
                    }
                } else {
                    zero += 40
                    if (zero >= 10000 && !flagged) {
                        flagged = true
                        main.post { island?.setStatus("No audio detected (DRM apps may block capture)") }
                    }
                }
            }
        }.also { it.start() }
        return START_NOT_STICKY
    }

    private fun sttLoop(rate: Int, my: Int) {
        var t: Transcriber? = null
        try {
            val d = Stt.ensure(this, tl) { }
            val tr = Transcriber()
            t = tr
            tr.loadFromFiles(d.absolutePath, Stt.arch(tl))
            tr.addListener { ev ->
                when (ev) {
                    is TranscriptEvent.LineStarted -> line(ev.line, false)
                    is TranscriptEvent.LineTextChanged -> line(ev.line, false)
                    is TranscriptEvent.LineCompleted -> line(ev.line, true)
                    else -> {}
                }
            }
            tr.start()
            q.clear()
            var on = true
            main.post { island?.setStatus("Listening…") }
            while (live && my == gen) {
                if (paused) {
                    if (on) {
                        tr.stop()
                        on = false
                    }
                    q.clear()
                    Thread.sleep(20)
                    continue
                }
                if (!on) {
                    tr.start()
                    on = true
                }
                val a = q.poll(100, TimeUnit.MILLISECONDS) ?: continue
                tr.addAudio(a, rate)
            }
        } catch (_: InterruptedException) {
        } catch (e: Throwable) {
            main.post { island?.setStatus("error: stt ${e.message ?: e.javaClass.simpleName}") }
        } finally {
            try { t?.stop() } catch (_: Throwable) {}
            try { t?.close() } catch (_: Throwable) {}
        }
    }

    private fun line(l: TranscriptLine, fin: Boolean) {
        val x = l.text?.trim().orEmpty()
        if (x.isEmpty()) return
        if (tl) onSubtitle(x, x, fin, l.id) else Native.nativeText(h, l.id, x, fin)
    }

    override fun onSubtitle(en: String, fil: String, fin: Boolean, id: Long) {
        main.post { island?.onSub(en, fil, fin, id) }
    }

    override fun onStatus(s: String) {
        main.post {
            island?.setStatus(
                when {
                    s == "loading" -> "Loading models…"
                    s == "ready" -> "Listening…"
                    else -> s
                }
            )
        }
    }

    private fun teardown() {
        live = false
        gen++
        try { rec?.stop() } catch (_: Exception) {}
        th?.join(500)
        th = null
        worker?.interrupt()
        worker?.join(1500)
        worker = null
        q.clear()
        try { rec?.release() } catch (_: Exception) {}
        rec = null
        val hh = h
        h = 0
        if (hh != 0L) Thread { Native.nativeStop(hh) }.start()
        island?.hide()
        island = null
        try { pcb?.let { proj?.unregisterCallback(it) }; proj?.stop() } catch (_: Exception) {}
        pcb = null
        proj = null
    }

    override fun onDestroy() {
        teardown()
        super.onDestroy()
    }
}
