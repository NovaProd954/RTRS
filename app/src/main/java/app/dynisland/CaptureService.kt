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
import java.io.File

class CaptureService : Service(), SubListener {
    private val main = Handler(Looper.getMainLooper())
    private var proj: MediaProjection? = null
    private var rec: AudioRecord? = null
    private var island: Island? = null
    private var th: Thread? = null
    private var pcb: MediaProjection.Callback? = null
    @Volatile private var h = 0L
    @Volatile private var live = false

    override fun onBind(i: Intent?): IBinder? = null

    override fun onStartCommand(i: Intent?, f: Int, id: Int): Int {
        if (i?.action == "STOP") {
            stopSelf()
            return START_NOT_STICKY
        }
        val code = i?.getIntExtra("code", 0) ?: 0
        val data: Intent? = if (Build.VERSION.SDK_INT >= 33) i?.getParcelableExtra("data", Intent::class.java)
        else @Suppress("DEPRECATION") i?.getParcelableExtra("data")
        val md = ModelStore.dir(this)
        if (data == null || md == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        teardown()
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
            override fun onPause(p: Boolean) = Native.nativeSetPaused(h, p)
            override fun onMode(m: Int) = Native.nativeSetTranslate(h, m != 2)
            override fun onClose() {
                stopSelf()
            }
        }).also {
            try {
                it.show()
                it.setStatus("Loading models…")
            } catch (e: Exception) {
                stopSelf()
            }
        }
        val cores = Runtime.getRuntime().availableProcessors().coerceIn(2, 4)
        h = Native.nativeInit(
            File(md, "ggml-tiny.en-q5_1.bin").path, File(md, "mt_encoder_int8.onnx").path,
            File(md, "mt_decoder_int8.onnx").path, File(md, "mt_vocab.json").path, r.sampleRate, cores, this
        )
        Native.nativeSetTranslate(h, getSharedPreferences("s", 0).getInt("mode", 0) != 2)
        live = true
        r.startRecording()
        th = Thread {
            val buf = ShortArray(3840)
            var zero = 0
            var flagged = false
            while (live) {
                val k = r.read(buf, 0, buf.size)
                if (k <= 0) continue
                Native.nativePush(h, buf, k, 2)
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

    override fun onSubtitle(en: String, fil: String, fin: Boolean) {
        main.post { island?.onSub(en, fil, fin) }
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
        try { rec?.stop() } catch (_: Exception) {}
        th?.join(500)
        th = null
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
