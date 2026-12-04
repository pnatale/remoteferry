package com.remoteferry.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.os.SystemClock
import android.text.InputType
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import android.view.VelocityTracker
import android.view.ViewConfiguration
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import com.remoteferry.android.model.KeyMap
import com.remoteferry.android.model.Prefs
import com.remoteferry.android.model.RemoteSession
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * The remote screen: video, the remote pointer, touch gestures, mouse and
 * keyboards (on-screen and hardware).
 *
 * Touch, as on iOS: tap = click, two-finger tap or long press = right click,
 * one finger moves the pointer (trackpad) or clicks where it touches
 * (direct), two fingers scroll, pinch zooms.
 */
@SuppressLint("ViewConstructor")
class RemoteScreenView(context: Context, val session: RemoteSession, private val prefs: Prefs) : FrameLayout(context) {
    private val texture = TextureView(context)
    private var surface: Surface? = null
    private val density = resources.displayMetrics.density
    private val slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()

    private var zoom = 1f
    private var offsetX = 0f
    private var offsetY = 0f
    private val content = RectF()
    private val matrix = Matrix()

    private val trackpad get() = prefs.touchMode != "direct"

    init {
        setBackgroundColor(Color.BLACK)
        isFocusable = true
        isFocusableInTouchMode = true
        setWillNotDraw(false)
        addView(texture, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        texture.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
            override fun onSurfaceTextureAvailable(st: SurfaceTexture, w: Int, h: Int) {
                val s = Surface(st)
                surface = s
                session.decoder.setSurface(s)
                layoutContent()
            }

            override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, w: Int, h: Int) = layoutContent()

            override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                session.decoder.setSurface(null)
                surface?.release()
                surface = null
                return true
            }

            override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
        }
    }

    // --- Layout ---

    /** Called by Compose when anything shown here changes. */
    fun refresh() {
        layoutContent()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        layoutContent()
    }

    private fun layoutContent() {
        val bw = width.toFloat()
        val bh = height.toFloat()
        if (bw <= 0 || bh <= 0) return
        val vw = session.videoWidth.toFloat()
        val vh = session.videoHeight.toFloat()
        var baseW = bw
        var baseH = bh
        if (vw > 0 && vh > 0) {
            val s = if (session.fill) max(bw / vw, bh / vh) else min(bw / vw, bh / vh)
            baseW = vw * s
            baseH = vh * s
        }
        val w = baseW * zoom
        val h = baseH * zoom
        clampOffset(w, h)
        content.set((bw - w) / 2 + offsetX, (bh - h) / 2 + offsetY, (bw - w) / 2 + offsetX + w, (bh - h) / 2 + offsetY + h)
        // The texture fills the view; the matrix puts the picture in `content`.
        matrix.setScale(w / bw, h / bh)
        matrix.postTranslate(content.left, content.top)
        texture.setTransform(matrix)
        texture.invalidate()
        invalidate()
    }

    /** Keep the content covering the view where it is larger than the view. */
    private fun clampOffset(w: Float, h: Float) {
        val maxX = max(0f, (w - width) / 2)
        val maxY = max(0f, (h - height) / 2)
        offsetX = offsetX.coerceIn(-maxX, maxX)
        offsetY = offsetY.coerceIn(-maxY, maxY)
    }

    fun resetZoom() {
        zoom = 1f
        offsetX = 0f
        offsetY = 0f
        layoutContent()
    }

    /** When zoomed (or filling), slide the view so the pointer stays visible. */
    private fun follow() {
        layoutContent()
        val px = content.left + session.pointerX * content.width()
        val py = content.top + session.pointerY * content.height()
        val margin = 40 * density
        var dx = 0f
        var dy = 0f
        if (px < margin) dx = margin - px else if (px > width - margin) dx = width - margin - px
        if (py < margin) dy = margin - py else if (py > height - margin) dy = height - margin - py
        if (dx != 0f || dy != 0f) {
            offsetX += dx
            offsetY += dy
            layoutContent()
        }
    }

    private fun normalized(x: Float, y: Float): Pair<Float, Float>? {
        if (content.width() <= 0 || !content.contains(x, y)) return null
        return (x - content.left) / content.width() to (y - content.top) / content.height()
    }

    private fun pointAt(x: Float, y: Float): Boolean {
        val (nx, ny) = normalized(x, y) ?: return false
        session.move(nx, ny)
        invalidate()
        return true
    }

    // --- Pointer drawing ---

    private val arrow = Path().apply {
        moveTo(1f, 1f); lineTo(1f, 20f); lineTo(6f, 15f); lineTo(9.5f, 22f)
        lineTo(12.5f, 20.6f); lineTo(9.1f, 13.8f); lineTo(16f, 13.8f); close()
    }
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE; style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.BLACK; style = Paint.Style.STROKE; strokeWidth = 1.4f; strokeJoin = Paint.Join.ROUND
    }

    override fun dispatchDraw(canvas: Canvas) {
        super.dispatchDraw(canvas)
        if (!session.showPointer || !session.receiving || content.width() <= 0) return
        val x = content.left + session.pointerX * content.width()
        val y = content.top + session.pointerY * content.height()
        canvas.save()
        canvas.translate(x, y)
        canvas.scale(density, density)
        canvas.drawPath(arrow, fillPaint)
        canvas.drawPath(arrow, strokePaint)
        canvas.restore()
    }

    // --- Touch gestures ---

    private enum class Mode { NONE, ONE, TWO, DONE }

    private var mode = Mode.NONE
    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var downTime = 0L
    private var panning = false
    private var dragging = false
    private var longPressed = false
    private var lastTap = 0L
    private var velocity: VelocityTracker? = null

    private var twoStartX = 0f
    private var twoStartY = 0f
    private var twoLastX = 0f
    private var twoLastY = 0f
    private var twoLastSpan = 0f
    private var twoStartSpan = 0f
    private var twoMoved = false
    private var twoTime = 0L
    private var scrollRemX = 0f
    private var scrollRemY = 0f

    private val longPress = Runnable {
        if (mode != Mode.ONE || panning) return@Runnable
        longPressed = true
        if (!trackpad && !pointAt(downX, downY)) return@Runnable
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        session.click(2)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (e.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE) return onMouse(e)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                requestFocus()
                mode = Mode.ONE
                downX = e.x; downY = e.y; lastX = e.x; lastY = e.y
                downTime = SystemClock.uptimeMillis()
                panning = false
                dragging = false
                longPressed = false
                velocity?.recycle()
                velocity = VelocityTracker.obtain().apply { addMovement(e) }
                postDelayed(longPress, LONG_PRESS_MS)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                removeCallbacks(longPress)
                if (mode == Mode.ONE && e.pointerCount == 2 && !panning && !longPressed) {
                    mode = Mode.TWO
                    val (cx, cy) = centroid(e)
                    twoStartX = cx; twoStartY = cy; twoLastX = cx; twoLastY = cy
                    twoStartSpan = span(e); twoLastSpan = twoStartSpan
                    twoMoved = false
                    twoTime = SystemClock.uptimeMillis()
                    scrollRemX = 0f; scrollRemY = 0f
                } else {
                    endOne()
                    mode = Mode.DONE
                }
            }
            MotionEvent.ACTION_MOVE -> when (mode) {
                Mode.ONE -> onOneMove(e)
                Mode.TWO -> if (e.pointerCount >= 2) onTwoMove(e)
                else -> {}
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (mode == Mode.TWO) {
                    if (!twoMoved && SystemClock.uptimeMillis() - twoTime < TAP_MS) session.click(2)
                    mode = Mode.DONE
                }
            }
            MotionEvent.ACTION_UP -> {
                removeCallbacks(longPress)
                if (mode == Mode.ONE) {
                    if (!panning && !longPressed) {
                        if (trackpad || pointAt(e.x, e.y)) {
                            session.click(0)
                            lastTap = SystemClock.uptimeMillis()
                        }
                    }
                    endOne()
                }
                mode = Mode.NONE
            }
            MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(longPress)
                endOne()
                mode = Mode.NONE
            }
        }
        return true
    }

    private fun onOneMove(e: MotionEvent) {
        velocity?.addMovement(e)
        if (!panning) {
            if (hypot(e.x - downX, e.y - downY) < slop) return
            if (longPressed) return
            removeCallbacks(longPress)
            panning = true
            // Trackpad: tap then drag = hold the button (select, move windows).
            // Direct: dragging always holds the button.
            dragging = if (trackpad) SystemClock.uptimeMillis() - lastTap < DRAG_AFTER_TAP_MS else pointAt(downX, downY)
            if (dragging) session.button(0, true)
            lastX = downX; lastY = downY
        }
        if (trackpad) {
            val dx = e.x - lastX
            val dy = e.y - lastY
            lastX = e.x; lastY = e.y
            if (content.width() <= 0) return
            val v = velocity?.apply { computeCurrentVelocity(1000) }
            val speed = if (v != null) hypot(v.xVelocity, v.yVelocity) / density else 0f
            val gain = min(2.6f, 1 + speed / 1400)       // gentle acceleration
            session.move(session.pointerX + dx * gain / content.width(), session.pointerY + dy * gain / content.height())
            follow()
        } else {
            pointAt(e.x, e.y)
        }
    }

    private fun endOne() {
        if (dragging) session.button(0, false)
        dragging = false
        panning = false
        velocity?.recycle()
        velocity = null
    }

    private fun onTwoMove(e: MotionEvent) {
        val (cx, cy) = centroid(e)
        val sp = span(e)
        if (!twoMoved) {
            if (hypot(cx - twoStartX, cy - twoStartY) < slop && abs(sp - twoStartSpan) < slop) return
            twoMoved = true
        }
        // Two-finger scroll (natural direction, like iOS).
        scrollRemX += -(cx - twoLastX)
        scrollRemY += -(cy - twoLastY)
        val step = 18 * density
        val nx = (scrollRemX / step).toInt()
        val ny = (scrollRemY / step).toInt()
        scrollRemX -= nx * step
        scrollRemY -= ny * step
        session.wheel(nx, ny)
        // Pinch: zoom around the fingers.
        if (twoLastSpan > 0 && sp > 0) {
            val old = zoom
            zoom = (zoom * sp / twoLastSpan).coerceIn(1f, 5f)
            val k = zoom / old
            val centerX = width / 2f + offsetX
            val centerY = height / 2f + offsetY
            offsetX += (cx - centerX) * (1 - k)
            offsetY += (cy - centerY) * (1 - k)
            layoutContent()
        }
        twoLastX = cx; twoLastY = cy; twoLastSpan = sp
    }

    private fun centroid(e: MotionEvent): Pair<Float, Float> = ((e.getX(0) + e.getX(1)) / 2) to ((e.getY(0) + e.getY(1)) / 2)

    private fun span(e: MotionEvent): Float = hypot(e.getX(0) - e.getX(1), e.getY(0) - e.getY(1))

    // --- Mouse (USB / Bluetooth, Chromebooks): the pointer maps directly onto the screen ---

    private fun mouseButton(b: Int): Int? = when (b) {
        MotionEvent.BUTTON_PRIMARY -> 0
        MotionEvent.BUTTON_TERTIARY -> 1
        MotionEvent.BUTTON_SECONDARY -> 2
        else -> null
    }

    private fun onMouse(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> requestFocus()
            MotionEvent.ACTION_MOVE, MotionEvent.ACTION_HOVER_MOVE -> pointAt(e.x, e.y)
            MotionEvent.ACTION_BUTTON_PRESS -> {
                pointAt(e.x, e.y)
                mouseButton(e.actionButton)?.let { session.button(it, true) }
            }
            MotionEvent.ACTION_BUTTON_RELEASE -> mouseButton(e.actionButton)?.let { session.button(it, false) }
            MotionEvent.ACTION_SCROLL -> {
                scrollRemX += e.getAxisValue(MotionEvent.AXIS_HSCROLL)
                scrollRemY += -e.getAxisValue(MotionEvent.AXIS_VSCROLL)
                val nx = scrollRemX.toInt()
                val ny = scrollRemY.toInt()
                scrollRemX -= nx
                scrollRemY -= ny
                session.wheel(nx, ny)
            }
        }
        return true
    }

    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        if (e.isFromSource(InputDevice.SOURCE_CLASS_POINTER)) {
            if (e.actionMasked == MotionEvent.ACTION_HOVER_MOVE && e.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE) return false
            return onMouse(e)
        }
        return super.onGenericMotionEvent(e)
    }

    // --- Keyboards ---

    fun setKeyboard(visible: Boolean) {
        val imm = context.getSystemService(InputMethodManager::class.java) ?: return
        if (visible) {
            requestFocus()
            imm.showSoftInput(this, 0)
        } else {
            imm.hideSoftInputFromWindow(windowToken, 0)
        }
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(info: EditorInfo): InputConnection {
        info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_ACTION_NONE
        info.initialSelStart = 0
        info.initialSelEnd = 0
        return KeyInput()
    }

    /**
     * The on-screen keyboard: committed text is typed on the host, deletions
     * become Backspace. Keyboards that compose words anyway get the
     * composition retyped as it changes.
     */
    private inner class KeyInput : BaseInputConnection(this@RemoteScreenView, false) {
        private var composing = ""

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            replaceComposing("")
            session.type(text.toString())
            return true
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            replaceComposing(text.toString())
            return true
        }

        override fun finishComposingText(): Boolean {
            composing = ""
            return true
        }

        private fun replaceComposing(text: String) {
            val common = composing.commonPrefixWith(text).length
            repeat(composing.length - common) { session.tap("Backspace") }
            if (text.length > common) session.type(text.substring(common))
            composing = text
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            repeat(beforeLength.coerceAtMost(64)) { session.tap("Backspace") }
            repeat(afterLength.coerceAtMost(64)) { session.tap("Delete") }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action != KeyEvent.ACTION_DOWN) return true
            when (event.keyCode) {
                KeyEvent.KEYCODE_DEL -> session.tap("Backspace")
                KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> session.tap("Enter")
                else -> {
                    val ch = event.unicodeChar
                    if (ch != 0) session.type(String(Character.toChars(ch)))
                    else KeyMap.code(event.keyCode)?.let { session.tap(it) }
                }
            }
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            session.tap("Enter")
            return true
        }
    }

    // Hardware keyboards send real key codes, held and released as pressed.
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val code = KeyMap.code(keyCode) ?: return super.onKeyDown(keyCode, event)
        if (event.repeatCount == 0 || code !in MODIFIERS) session.key(code, true)
        return true
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        val code = KeyMap.code(keyCode) ?: return super.onKeyUp(keyCode, event)
        session.key(code, false)
        return true
    }

    private companion object {
        const val LONG_PRESS_MS = 500L
        const val TAP_MS = 300L
        const val DRAG_AFTER_TAP_MS = 350L
        val MODIFIERS = setOf("ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight")
    }
}
