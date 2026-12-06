package app.dynisland

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.view.Gravity
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat

class MainActivity : ComponentActivity() {
    private val h = Handler(Looper.getMainLooper())
    private lateinit var ovS: TextView
    private lateinit var ovB: Button
    private lateinit var miS: TextView
    private lateinit var miB: Button
    private lateinit var baS: TextView
    private lateinit var baB: Button
    private lateinit var noS: TextView
    private lateinit var noB: Button
    private lateinit var mdS: TextView
    private lateinit var mdB: Button
    private lateinit var bar: ProgressBar
    private lateinit var startB: Button
    private var dl = false
    private lateinit var lgS: TextView
    private lateinit var lgB: Button

    private val micReq = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        if (!ok) appSettings()
        refresh()
    }
    private val notReq = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        if (!ok) appSettings()
        refresh()
    }
    private val projReq = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val d = r.data
        if (r.resultCode == RESULT_OK && d != null) {
            ContextCompat.startForegroundService(
                this, Intent(this, CaptureService::class.java).putExtra("code", r.resultCode).putExtra("data", d)
            )
            moveTaskToBack(true)
        }
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    private fun round(c: Int, r: Int) = GradientDrawable().apply {
        setColor(c)
        cornerRadius = r.toFloat()
    }

    private fun tv(t: String, sz: Float, c: Int, bold: Boolean = false) = TextView(this).apply {
        text = t
        textSize = sz
        setTextColor(c)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun button(t: String) = Button(this).apply {
        text = t
        isAllCaps = false
        setTextColor(Color.WHITE)
        background = round(0x26FFFFFF, dp(14))
    }

    private fun row(p: LinearLayout, title: String, desc: String): Pair<TextView, Button> {
        val c = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(14), dp(16), dp(14))
            background = round(0xFF111111.toInt(), dp(18))
        }
        val s = tv("", 13f, Color.GRAY)
        val b = button("Grant")
        c.addView(tv(title, 16f, Color.WHITE, true))
        c.addView(tv(desc, 12f, 0xFF9A9A9A.toInt()))
        c.addView(s)
        c.addView(b)
        p.addView(c, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(10) })
        return Pair(s, b)
    }

    private fun appSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
    }

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        val sp = getSharedPreferences("s", 0)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(18), dp(40), dp(18), dp(30))
        }
        col.addView(tv("IslandSub", 28f, Color.WHITE, true))
        col.addView(tv("Live EN → Filipino subtitles from device audio, fully offline.", 13f, 0xFF9A9A9A.toInt()))
        col.addView(tv("", 6f, Color.BLACK))
        row(col, "Display over other apps", "Needed for the floating Dynamic Island.").also { ovS = it.first; ovB = it.second }
        row(col, "Internal audio capture", "Microphone-permission gate for capturing playback audio. The screen-capture consent prompt appears when you press Start. Apps that mark audio as DRM-protected block capture at OS level.").also { miS = it.first; miB = it.second }
        row(col, "Unrestricted battery usage", "Stops Android from throttling or killing the engine.").also { baS = it.first; baB = it.second }
        row(col, "Notifications", "Shows the foreground-service notification (Android 13+).").also { noS = it.first; noB = it.second }
        row(col, "Audio Language", "Language spoken in the audio. EN uses Moonshine Medium Streaming (245M) with en→tl translation; FIL uses Moonshine Tagalog Tiny Streaming (34M) and shows Tagalog directly. Applies on next Start.").also { lgS = it.first; lgB = it.second }
        row(col, "Offline models", "Moonshine speech model for the selected language (+ en→tl translator for EN), downloaded once on first use.").also { mdS = it.first; mdB = it.second }
        bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply { max = 100 }
        col.addView(bar, LinearLayout.LayoutParams(-1, -2).apply { bottomMargin = dp(10) })
        val holdT = tv("", 14f, Color.WHITE)
        val sk = SeekBar(this).apply {
            max = 13
            progress = sp.getInt("hold", 5000) / 1000 - 2
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(s: SeekBar?, p: Int, u: Boolean) {
                    holdT.text = "Subtitle hold after speech ends: ${p + 2}s"
                    sp.edit().putInt("hold", (p + 2) * 1000).apply()
                }
                override fun onStartTrackingTouch(s: SeekBar?) {}
                override fun onStopTrackingTouch(s: SeekBar?) {}
            })
        }
        holdT.text = "Subtitle hold after speech ends: ${sk.progress + 2}s"
        col.addView(holdT)
        col.addView(sk)
        startB = button("Start subtitles").apply { setTextColor(Color.BLACK); background = round(Color.WHITE, dp(22)) }
        col.addView(startB, LinearLayout.LayoutParams(-1, dp(56)).apply { topMargin = dp(16) })
        val stopB = button("Stop")
        col.addView(stopB, LinearLayout.LayoutParams(-1, dp(48)).apply { topMargin = dp(8) })
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.BLACK); addView(col) })

        ovB.setOnClickListener { startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName"))) }
        miB.setOnClickListener { micReq.launch(Manifest.permission.RECORD_AUDIO) }
        baB.setOnClickListener {
            try {
                startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
            } catch (e: Exception) {
                startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
            }
        }
        noB.setOnClickListener { if (Build.VERSION.SDK_INT >= 33) notReq.launch(Manifest.permission.POST_NOTIFICATIONS) }
        lgB.setOnClickListener {
            if (!dl) {
                sp.edit().putBoolean("tl", !Stt.isTl(this)).apply()
                refresh()
            }
        }
        mdB.setOnClickListener { startDownload() }
        startB.setOnClickListener { projReq.launch(getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent()) }
        stopB.setOnClickListener { startService(Intent(this, CaptureService::class.java).setAction("STOP")) }
    }

    private fun mark(s: TextView, b: Button, ok: Boolean) {
        s.text = if (ok) "✓ Granted" else "Not granted"
        s.setTextColor(if (ok) 0xFF30D158.toInt() else 0xFFFF9F0A.toInt())
        b.visibility = if (ok) android.view.View.GONE else android.view.View.VISIBLE
    }

    private fun startDownload() {
        if (dl) return
        dl = true
        mdB.isEnabled = false
        mdS.text = "Downloading…"
        ModelStore.download(this, BuildConfig.MODEL_BASE, Stt.isTl(this), { p -> h.post { bar.progress = p } }) { err ->
            h.post {
                dl = false
                mdB.isEnabled = true
                if (err != null) mdS.text = "Failed: $err"
                refresh()
            }
        }
    }

    private fun refresh() {
        mark(ovS, ovB, Settings.canDrawOverlays(this))
        val mic = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        mark(miS, miB, mic)
        mark(baS, baB, getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName))
        mark(noS, noB, Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)
        val tl = Stt.isTl(this)
        lgS.text = if (tl) "Audio Language: FIL (Tiny)" else "Audio Language: EN (Medium)"
        lgS.setTextColor(0xFF30D158.toInt())
        lgB.text = if (tl) "Switch to EN (Medium)" else "Switch to FIL (Tiny)"
        lgB.isEnabled = !dl
        val md = ModelStore.ready(this, tl)
        if (md) {
            mark(mdS, mdB, true)
            bar.progress = 100
        } else if (!dl) {
            mdS.text = if (mdS.text.startsWith("Failed")) mdS.text else "Not downloaded"
            mdS.setTextColor(0xFFFF9F0A.toInt())
            mdB.visibility = android.view.View.VISIBLE
            bar.progress = 0
            startDownload()
        }
        startB.isEnabled = Settings.canDrawOverlays(this) && mic && md
        startB.alpha = if (startB.isEnabled) 1f else 0.4f
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }
}
