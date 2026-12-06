package app.dynisland

import android.animation.LayoutTransition
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.text.Spannable
import android.text.SpannableStringBuilder
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.ReplacementSpan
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

private const val LIVE = 0
private const val DONE = 1
private const val AGED = 2
private const val NONE = Int.MAX_VALUE
private const val SOFT = 0xFFD1D1D6.toInt()
private const val WHITE = 0xFFFFFFFF.toInt()
private const val GRAY = 0xFF8E8E93.toInt()
private const val PILL = 0x33FFFFFF
private const val TINT = 0x1AFFFFFF
private const val HOT_MS = 1100L
private const val AGE_MS = 1800L
private const val FADE_MS = 700L
private const val AGED_ALPHA = 0.45f

private class Pill(private val bold: Typeface, private val pad: Float, private val rad: Float) : ReplacementSpan() {
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        if (fm != null) paint.getFontMetricsInt(fm)
        val p = Paint(paint)
        p.typeface = bold
        return (p.measureText(text, start, end) + pad * 2).toInt()
    }

    override fun draw(c: Canvas, text: CharSequence, start: Int, end: Int, x: Float, top: Int, y: Int, bottom: Int, paint: Paint) {
        val oc = paint.color
        val ot = paint.typeface
        paint.typeface = bold
        val w = paint.measureText(text, start, end)
        val m = paint.fontMetrics
        paint.color = PILL
        c.drawRoundRect(RectF(x, y + m.ascent, x + w + pad * 2, y + m.descent), rad, rad, paint)
        paint.color = WHITE
        c.drawText(text, start, end, x + pad, y.toFloat(), paint)
        paint.color = oc
        paint.typeface = ot
    }
}

class Island(private val ctx: Context, private val cb: Callbacks) {
    interface Callbacks {
        fun onPause(p: Boolean)
        fun onMode(m: Int)
        fun onClose()
    }

    private class Entry(
        val id: Long, var en: String, var fil: String, var live: Boolean, var t: Long,
        val v: LinearLayout, val tf: TextView, val te: TextView, var fading: Boolean = false,
        var state: Int = LIVE, var hotEn: Int = NONE, var hotFil: Int = NONE, var tEn: Long = 0L, var tFil: Long = 0L
    )

    private val wm = ctx.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val h = Handler(Looper.getMainLooper())
    private val sp = ctx.getSharedPreferences("s", 0)
    private val d = ctx.resources.displayMetrics.density
    private val sw = ctx.resources.displayMetrics.widthPixels
    private val sh = ctx.resources.displayMetrics.heightPixels
    private val sans = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    private val bold = Typeface.create("sans-serif", Typeface.BOLD)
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

    private fun newEntry(id: Long): Entry {
        val tf = TextView(ctx).apply { setTextColor(Color.WHITE); typeface = sans }
        val te = TextView(ctx).apply { setTextColor(Color.WHITE); typeface = sans }
        val v = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(2), 0, dp(2))
            addView(tf)
            addView(te)
        }
        return Entry(id, "", "", true, System.currentTimeMillis(), v, tf, te)
    }

    private fun words(s: String) = s.split(' ').filter { it.isNotEmpty() }

    private fun styled(t: String, hot: Int, e: Entry, fil: Boolean): CharSequence {
        if (t.isEmpty()) return t
        val sb = SpannableStringBuilder(t)
        val base = when (e.state) {
            AGED -> GRAY
            DONE -> WHITE
            else -> SOFT
        }
        sb.setSpan(ForegroundColorSpan(base), 0, t.length, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE)
        if (e.state == LIVE && hot != NONE) {
            var i = 0
            var wi = 0
            while (i < t.length) {
                if (t[i] == ' ') {
                    i++
                    continue
                }
                var j = i
                while (j < t.length && t[j] != ' ') j++
                if (wi >= hot) {
                    if (fil) {
                        sb.setSpan(ForegroundColorSpan(WHITE), i, j, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE)
                        sb.setSpan(BackgroundColorSpan(TINT), i, j, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE)
                    } else {
                        sb.setSpan(Pill(bold, dp(3).toFloat(), dp(6).toFloat()), i, j, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE)
                    }
                }
                wi++
                i = j
            }
        }
        return sb
    }

    var direct = false

    private fun render(e: Entry) {
        e.tf.text = if (e.fil.isBlank()) (if (mode == 1) "…" else "") else styled(e.fil, e.hotFil, e, true)
        e.te.text = styled(e.en, e.hotEn, e, false)
        e.tf.visibility = if (mode == 2 || (mode == 0 && e.fil.isBlank())) View.GONE else View.VISIBLE
        e.te.visibility = if (mode == 1 || (direct && mode == 0)) View.GONE else View.VISIBLE
        e.tf.textSize = if (mode == 1) 17f else 16f
        e.te.textSize = if (mode == 2) 17f else 12.5f
        e.te.alpha = if (mode == 0 && e.state != LIVE) 0.8f else 1f
    }

    private fun age(e: Entry) {
        if (e.state == AGED || e.fading) return
        e.state = AGED
        e.live = false
        e.hotEn = NONE
        e.hotFil = NONE
        render(e)
        e.v.animate().cancel()
        e.v.animate().alpha(AGED_ALPHA).setDuration(350).start()
    }

    fun onSub(en: String, fil: String, fin: Boolean, id: Long) {
        val now = System.currentTimeMillis()
        var e = entries.lastOrNull { it.id == id }
        if (e == null) {
            if (en.isBlank()) return
            e = newEntry(id)
            entries.forEach { age(it) }
            entries.add(e)
            col.addView(e.v)
            if (entries.size > 3) {
                val o = entries.removeAt(0)
                o.v.animate().cancel()
                col.removeView(o.v)
            }
        }
        val last = e === entries.last()
        if (en.isNotBlank()) {
            val ow = words(e.en)
            val nw = words(en)
            var p = 0
            while (p < ow.size && p < nw.size && ow[p] == nw[p]) p++
            if (p < nw.size) {
                e.hotEn = max(p, nw.size - 4)
                e.tEn = now
            }
            val of = words(e.fil)
            val nf = words(fil)
            var q = 0
            while (q < of.size && q < nf.size && of[q] == nf[q]) q++
            if (q < nf.size) {
                e.hotFil = max(q, nf.size - 4)
                e.tFil = now
            }
            e.en = en
            e.fil = fil
        }
        if (last) {
            e.t = now
            if (e.fading || e.state == AGED) {
                e.fading = false
                e.state = LIVE
                e.v.animate().cancel()
                e.v.animate().alpha(1f).setDuration(150).start()
            }
            if (fin) {
                e.live = false
                e.state = DONE
                e.hotEn = NONE
                e.hotFil = NONE
            }
        } else if (fin) {
            e.live = false
        }
        render(e)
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
                if (e.fading) continue
                val limit = hold + (if (e.live) 10000 else 0)
                val a = now - e.t
                if (a > limit) {
                    e.fading = true
                    e.state = AGED
                    e.v.animate().cancel()
                    e.v.animate().alpha(0f).setDuration(FADE_MS).withEndAction {
                        entries.remove(e)
                        col.removeView(e.v)
                        if (entries.isEmpty()) idle.visibility = View.VISIBLE
                    }.start()
                } else if (e.state != AGED && a > limit - AGE_MS) {
                    age(e)
                } else if (e.state == LIVE) {
                    var ch = false
                    if (e.hotEn != NONE && now - e.tEn > HOT_MS) {
                        e.hotEn = NONE
                        ch = true
                    }
                    if (e.hotFil != NONE && now - e.tFil > HOT_MS) {
                        e.hotFil = NONE
                        ch = true
                    }
                    if (ch) render(e)
                }
            }
            if (entries.isNotEmpty()) h.postDelayed(this, 250) else ticking = false
        }
    }
}
