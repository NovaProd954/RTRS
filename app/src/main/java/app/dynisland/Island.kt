package app.dynisland

import android.animation.LayoutTransition
import android.content.Context
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

class Island(private val ctx: Context, private val cb: Callbacks) {
    interface Callbacks {
        fun onPause(p: Boolean)
        fun onMode(m: Int)
        fun onClose()
    }

    private class Entry(
        var en: String, var fil: String, var live: Boolean, var t: Long,
        val v: LinearLayout, val tf: TextView, val te: TextView, var fading: Boolean = false
    )

    private val wm = ctx.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val h = Handler(Looper.getMainLooper())
    private val sp = ctx.getSharedPreferences("s", 0)
    private val d = ctx.resources.displayMetrics.density
    private val sw = ctx.resources.displayMetrics.widthPixels
    private val sh = ctx.resources.displayMetrics.heightPixels
    private val sans = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    private val slop = ViewConfiguration.get(ctx).scaledTouchSlop
    private fun dp(v: Int) = (v * d).toInt()

    private val entries = ArrayList<Entry>()
    private val modes = arrayOf("EN+FIL", "FIL", "EN")
    private var mode = sp.getInt("mode", 0)
    private var paused = false
    private var expanded = sp.getBoolean("exp", false)
    private var attached = false
    private var ticking = false
    private var w = min(sp.getInt("w", min(sw - dp(24), dp(380))), sw)
    private var hc = sp.getInt("hc", dp(96))
    private var he = sp.getInt("he", dp(200))
    private fun curH() = min(if (expanded) he else hc, sh)

    private val lp = WindowManager.LayoutParams(
        w, curH(), WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
        PixelFormat.TRANSLUCENT
    ).apply {
        gravity = Gravity.TOP or Gravity.START
        x = sp.getInt("x", (sw - w) / 2).coerceIn(0, max(0, sw - w))
        y = sp.getInt("y", dp(12)).coerceIn(0, max(0, sh - curH()))
    }

    private val idle = TextView(ctx).apply {
        setTextColor(0x99FFFFFF.toInt())
        textSize = 12f
        typeface = sans
        gravity = Gravity.CENTER
    }
    private val col = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        layoutTransition = LayoutTransition().apply { setDuration(220) }
    }
    private val box = FrameLayout(ctx).apply {
        addView(col, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        addView(idle, FrameLayout.LayoutParams(-2, -2, Gravity.CENTER))
    }
    private val ctrl = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER
        visibility = View.GONE
    }
    private val hideCtrl = Runnable { ctrl.visibility = View.GONE }

    private fun btn(t: String, f: (TextView) -> Unit): TextView = TextView(ctx).apply {
        text = t
        setTextColor(Color.WHITE)
        textSize = 13f
        typeface = sans
        setPadding(dp(12), dp(6), dp(12), dp(6))
        background = GradientDrawable().apply {
            setColor(0x1FFFFFFF)
            cornerRadius = dp(14).toFloat()
        }
        layoutParams = LinearLayout.LayoutParams(-2, -2).apply {
            marginStart = dp(4)
            marginEnd = dp(4)
        }
        setOnClickListener {
            f(this)
            arm()
        }
    }

    private val pauseB = btn("❚❚") {
        paused = !paused
        it.text = if (paused) "▶" else "❚❚"
        cb.onPause(paused)
        if (entries.isEmpty()) setStatus(if (paused) "Paused" else "Listening…")
    }
    private val modeB = btn(modes[mode]) {
        mode = (mode + 1) % 3
        it.text = modes[mode]
        sp.edit().putInt("mode", mode).apply()
        cb.onMode(mode)
        entries.forEach { e -> render(e) }
    }
    private val expB = btn(if (expanded) "⤡" else "⤢") {
        expanded = !expanded
        it.text = if (expanded) "⤡" else "⤢"
        lp.height = curH()
        lp.y = lp.y.coerceIn(0, max(0, sh - lp.height))
        upd()
        save()
    }
    private val closeB = btn("✕") { cb.onClose() }

    private val handle = TextView(ctx).apply {
        text = "◢"
        textSize = 12f
        setTextColor(0x55FFFFFF)
        gravity = Gravity.CENTER
    }

    private val root = FrameLayout(ctx).apply {
        background = GradientDrawable().apply {
            setColor(Color.BLACK)
            cornerRadius = dp(28).toFloat()
            setStroke(max(1, dp(1)), 0x33FFFFFF)
        }
        val m = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(10), dp(16), dp(8))
            addView(box, LinearLayout.LayoutParams(-1, 0, 1f))
            addView(ctrl, LinearLayout.LayoutParams(-1, -2))
        }
        addView(m, FrameLayout.LayoutParams(-1, -1))
        addView(handle, FrameLayout.LayoutParams(dp(28), dp(28), Gravity.BOTTOM or Gravity.END))
    }

    private var dx = 0f
    private var dy = 0f
    private var ox = 0
    private var oy = 0
    private var moved = false
    private var rx = 0f
    private var ry = 0f
    private var rw = 0
    private var rh = 0

    init {
        ctrl.addView(pauseB)
        ctrl.addView(modeB)
        ctrl.addView(expB)
        ctrl.addView(closeB)
        root.setOnTouchListener { _, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    dx = ev.rawX; dy = ev.rawY; ox = lp.x; oy = lp.y; moved = false
                }
                MotionEvent.ACTION_MOVE -> {
                    val mx = ev.rawX - dx
                    val my = ev.rawY - dy
                    if (!moved && (abs(mx) > slop || abs(my) > slop)) moved = true
                    if (moved) {
                        lp.x = (ox + mx).toInt().coerceIn(0, max(0, sw - lp.width))
                        lp.y = (oy + my).toInt().coerceIn(0, max(0, sh - lp.height))
                        upd()
                    }
                }
                MotionEvent.ACTION_UP -> if (moved) save() else toggleCtrl()
            }
            true
        }
        handle.setOnTouchListener { _, ev ->
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> { rx = ev.rawX; ry = ev.rawY; rw = lp.width; rh = lp.height }
                MotionEvent.ACTION_MOVE -> {
                    lp.width = (rw + ev.rawX - rx).toInt().coerceIn(min(dp(200), sw), max(dp(200), sw - lp.x))
                    lp.height = (rh + ev.rawY - ry).toInt().coerceIn(min(dp(64), sh), max(dp(64), sh - lp.y))
                    w = lp.width
                    if (expanded) he = lp.height else hc = lp.height
                    upd()
                }
                MotionEvent.ACTION_UP -> save()
            }
            true
        }
    }

    private fun upd() {
        if (attached) wm.updateViewLayout(root, lp)
    }

    private fun save() {
        sp.edit().putInt("x", lp.x).putInt("y", lp.y).putInt("w", w).putInt("hc", hc).putInt("he", he).putBoolean("exp", expanded).apply()
    }

    private fun toggleCtrl() {
        if (ctrl.visibility == View.VISIBLE) {
            ctrl.visibility = View.GONE
            h.removeCallbacks(hideCtrl)
        } else {
            ctrl.visibility = View.VISIBLE
            arm()
        }
    }

    private fun arm() {
        h.removeCallbacks(hideCtrl)
        h.postDelayed(hideCtrl, 4000)
    }

    fun show() {
        wm.addView(root, lp)
        attached = true
    }

    fun hide() {
        h.removeCallbacksAndMessages(null)
        if (attached) {
            try { wm.removeView(root) } catch (_: Exception) {}
            attached = false
        }
    }

    fun setStatus(s: String) {
        idle.text = s
    }

    private fun newEntry(): Entry {
        val tf = TextView(ctx).apply { setTextColor(Color.WHITE); typeface = sans }
        val te = TextView(ctx).apply { setTextColor(Color.WHITE); typeface = sans }
        val v = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(2), 0, dp(2))
            addView(tf)
            addView(te)
        }
        return Entry("", "", true, System.currentTimeMillis(), v, tf, te)
    }

    private fun render(e: Entry) {
        e.tf.text = if (mode == 1 && e.fil.isBlank()) "…" else e.fil
        e.te.text = e.en
        e.tf.visibility = if (mode == 2 || (mode == 0 && e.fil.isBlank())) View.GONE else View.VISIBLE
        e.te.visibility = if (mode == 1) View.GONE else View.VISIBLE
        e.tf.textSize = if (mode == 1) 17f else 16f
        e.te.textSize = if (mode == 2) 17f else 12.5f
        e.te.alpha = if (mode == 0) 0.7f else 1f
    }

    fun onSub(en: String, fil: String, fin: Boolean) {
        var e = entries.lastOrNull()?.takeIf { it.live }
        if (e == null) {
            if (en.isBlank()) return
            e = newEntry()
            entries.add(e)
            col.addView(e.v)
            if (entries.size > 3) {
                val o = entries.removeAt(0)
                col.removeView(o.v)
            }
        }
        if (e.fading) {
            e.fading = false
            e.v.animate().cancel()
            e.v.alpha = 1f
        }
        if (en.isNotBlank()) {
            e.en = en
            e.fil = fil
            render(e)
        }
        e.t = System.currentTimeMillis()
        if (fin) e.live = false
        idle.visibility = View.GONE
        if (!ticking) {
            ticking = true
            h.postDelayed(tick, 250)
        }
    }

    private val tick = object : Runnable {
        override fun run() {
            val now = System.currentTimeMillis()
            val hold = sp.getInt("hold", 5000)
            for (e in entries.toList()) {
                if (!e.fading && now - e.t > hold + (if (e.live) 10000 else 0)) {
                    e.fading = true
                    e.v.animate().alpha(0f).setDuration(700).withEndAction {
                        entries.remove(e)
                        col.removeView(e.v)
                        if (entries.isEmpty()) idle.visibility = View.VISIBLE
                    }.start()
                }
            }
            if (entries.isNotEmpty()) h.postDelayed(this, 250) else ticking = false
        }
    }
}
