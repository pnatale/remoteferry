package com.remoteferry.android.model

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.remoteferry.android.R
import com.remoteferry.android.core.NativeCore
import com.remoteferry.android.video.VideoDecoder
import org.json.JSONObject
import java.util.Locale

/** One chat message in a session. */
data class ChatLine(val text: String, val mine: Boolean, val time: Long = System.currentTimeMillis(), val key: Long = nextKey++) {
    private companion object {
        var nextKey = 0L
    }
}

/**
 * One running viewer session: the control channel, input to the host and
 * what the toolbar shows. Main thread only (except the decoder).
 */
class RemoteSession(
    private val context: Context,
    private val prefs: Prefs,
    val id: String,
    val target: String,
    val name: String,
    val hostOs: String,
) {
    val decoder = VideoDecoder()
    private val main = Handler(Looper.getMainLooper())

    var peerState by mutableStateOf("connecting")
    var receiving by mutableStateOf(false)
    var videoWidth by mutableIntStateOf(0)
    var videoHeight by mutableIntStateOf(0)
    var stats by mutableStateOf("")
    var statsOk by mutableStateOf(true)
    var monitors by mutableStateOf(listOf<String>())
    var activeMonitor by mutableIntStateOf(0)
    var warning by mutableStateOf<String?>(null)
    var quality by mutableStateOf(prefs.quality)
        private set
    var showPointer by mutableStateOf(prefs.showPointer)
        private set
    var fill by mutableStateOf(prefs.fillScreen)
        private set

    /** Pointer position, normalized to the remote screen (0..1). */
    var pointerX by mutableStateOf(0.5f)
        private set
    var pointerY by mutableStateOf(0.5f)
        private set

    /** Ctrl / Alt / Cmd latched from the special keys row. */
    var latched by mutableStateOf(setOf<String>())
        private set

    /** Chat with the person at the remote computer (hosts from 0.1.6). */
    var chatAvailable by mutableStateOf(false)
    val chat = mutableStateListOf<ChatLine>()
    var chatOpen by mutableStateOf(false)
        private set
    var unread by mutableIntStateOf(0)

    /** Clipboard sync (hosts from 0.1.7 announce it with `caps.clip`). */
    var clipAvailable by mutableStateOf(false)
    var clipSync by mutableStateOf(prefs.clipSync)
        private set

    /** A short note over the session ("Text copied from the remote computer"). */
    var toast by mutableStateOf<String?>(null)
    private val hideToast = Runnable { toast = null }

    /** The host types whole strings (`tx`), announced in its `caps`. */
    private var textSupported = false
    private val pressedKeys = mutableSetOf<String>()
    private val pressedButtons = mutableSetOf<Int>()

    init {
        decoder.onSize = { w, h ->
            videoWidth = w
            videoHeight = h
        }
        decoder.onFirstFrame = { receiving = true }
        val sid = id
        decoder.onNeedKeyframe = { NativeCore.requestKeyframe(sid) }
    }

    fun stop() {
        receiving = false
        decoder.release()
        main.removeCallbacks(hideToast)
    }

    // --- Settings from the toolbar ---

    fun updateQuality(q: String) {
        quality = q
        prefs.quality = q
        send(JSONObject().put("t", "quality").put("m", q))
    }

    fun updateShowPointer(on: Boolean) {
        showPointer = on
        prefs.showPointer = on
    }

    fun updateFill(on: Boolean) {
        fill = on
        prefs.fillScreen = on
    }

    fun updateClipSync(on: Boolean) {
        clipSync = on
        prefs.clipSync = on
        if (clipAvailable) send(JSONObject().put("t", "clipsync").put("on", on))
    }

    fun updateChatOpen(open: Boolean) {
        chatOpen = open
        if (open) unread = 0
    }

    // --- Control channel ---

    fun channelOpened() {
        send(JSONObject().put("t", "hello"))
        send(JSONObject().put("t", "quality").put("m", quality))
        send(JSONObject().put("t", "kf"))
    }

    fun control(msg: JSONObject) {
        when (msg.optString("t")) {
            "stats" -> {
                val fps = msg.optInt("fps")
                val mbps = msg.optDouble("kbps", 0.0) / 1000
                val rate = String.format(Locale.getDefault(), if (mbps < 10) "%.1f" else "%.0f", mbps)
                var text = "$fps fps · $rate Mbit/s"
                if (msg.has("rtt")) {
                    val rtt = msg.optInt("rtt")
                    text += " · $rtt ms"
                    statsOk = rtt < 150
                }
                stats = text
            }
            "monitors" -> {
                val list = msg.optJSONArray("list")
                monitors = (0 until (list?.length() ?: 0)).map { i ->
                    val m = list!!.optJSONObject(i) ?: JSONObject()
                    val name = m.optString("name", "Monitor").ifEmpty { "Monitor" }
                    val w = m.optInt("width")
                    val h = m.optInt("height")
                    if (w > 0) "$name – $w×$h" else name
                }
                activeMonitor = msg.optInt("active")
            }
            "caps" -> {
                val caps = msg.optJSONObject("caps") ?: msg
                textSupported = caps.optBoolean("text")
                chatAvailable = caps.optBoolean("chat")
                clipAvailable = caps.optBoolean("clip")
                if (clipAvailable && clipSync) send(JSONObject().put("t", "clipsync").put("on", true))
            }
            "chat" -> {
                val text = msg.optString("text").trim()
                if (text.isEmpty()) return
                chatAvailable = true
                chat.add(ChatLine(text, mine = false))
                if (!chatOpen) {
                    unread += 1
                    show("$name: $text")
                }
            }
            "clip" -> {
                val text = msg.optString("text")
                if (!clipSync || text.isEmpty()) return
                val cm = context.getSystemService(ClipboardManager::class.java)
                cm?.setPrimaryClip(ClipData.newPlainText("RemoteFerry", text))
                show(context.getString(R.string.toast_clip_received))
            }
            "error" -> when (msg.optString("code")) {
                "screen_permission" -> warning = context.getString(R.string.warn_screen_permission)
                "input_permission" -> warning = context.getString(R.string.warn_input_permission)
                "capture_failed" -> warning = context.getString(R.string.warn_capture_failed)
            }
        }
    }

    // --- Chat and clipboard ---

    fun sendChat(raw: String) {
        val text = raw.trim()
        if (text.isEmpty()) return
        val capped = text.take(2000)
        send(JSONObject().put("t", "chat").put("text", capped))
        chat.add(ChatLine(capped, mine = true))
    }

    /** Puts this device's copied text on the remote computer's clipboard. */
    fun sendClipboard() {
        val cm = context.getSystemService(ClipboardManager::class.java)
        val text = cm?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
        if (text.isNullOrEmpty()) {
            show(context.getString(R.string.toast_clip_empty))
            return
        }
        if (text.toByteArray().size > 48 * 1024) {
            show(context.getString(R.string.toast_clip_too_long))
            return
        }
        send(JSONObject().put("t", "clip").put("text", text))
        show(context.getString(if (hostOs == "macos") R.string.toast_clip_sent_mac else R.string.toast_clip_sent))
    }

    fun show(text: String) {
        toast = text
        main.removeCallbacks(hideToast)
        main.postDelayed(hideToast, 3000)
    }

    fun selectMonitor(i: Int) = send(JSONObject().put("t", "mon").put("i", i))

    fun refresh() = decoder.reset()

    private fun send(msg: JSONObject) = NativeCore.send(id, msg)

    // --- Mouse ---

    fun move(x: Float, y: Float) {
        pointerX = x.coerceIn(0f, 1f)
        pointerY = y.coerceIn(0f, 1f)
        send(JSONObject().put("t", "mm").put("x", pointerX.toDouble()).put("y", pointerY.toDouble()))
    }

    /** 0 left, 1 middle, 2 right (DOM numbering, as the desktop viewer). */
    fun button(b: Int, down: Boolean) {
        if (down) pressedButtons.add(b) else pressedButtons.remove(b)
        send(JSONObject().put("t", "mb").put("b", b).put("d", down))
    }

    fun click(b: Int = 0) = withLatched {
        button(b, true)
        button(b, false)
    }

    /** In notches; positive = down / right. */
    fun wheel(dx: Int, dy: Int) {
        if (dx == 0 && dy == 0) return
        send(JSONObject().put("t", "wh").put("dx", dx).put("dy", dy))
    }

    // --- Keyboard ---

    fun key(code: String, down: Boolean) {
        if (down) pressedKeys.add(code) else pressedKeys.remove(code)
        send(JSONObject().put("t", "k").put("c", code).put("d", down))
    }

    /** Press and release, with any latched modifiers held around it. */
    fun tap(code: String, shift: Boolean = false) = withLatched {
        if (shift) key("ShiftLeft", true)
        key(code, true)
        key(code, false)
        if (shift) key("ShiftLeft", false)
    }

    fun toggleLatch(code: String) {
        latched = if (code in latched) latched - code else latched + code
    }

    /** Ctrl+Alt+Del (on a Mac host: the closest useful thing is Cmd+Opt+Esc). */
    fun ctrlAltDel() {
        val keys = if (hostOs == "macos") listOf("MetaLeft", "AltLeft", "Escape") else listOf("ControlLeft", "AltLeft", "Delete")
        keys.forEach { key(it, true) }
        keys.reversed().forEach { key(it, false) }
    }

    /**
     * Type text from the on-screen keyboard. A host that announces `text`
     * types whole strings with its own layout, accents included; older hosts
     * get one key at a time. Enter and Tab stay keys, and so does everything
     * while Ctrl/Alt/Cmd are latched (shortcuts).
     */
    fun type(text: String) {
        if (!textSupported || latched.isNotEmpty()) {
            for (ch in text) KeyMap.code(ch)?.let { (code, shift) -> tap(code, shift) }
            return
        }
        val run = StringBuilder()
        fun flush() {
            var i = 0
            while (i < run.length) {
                val end = minOf(run.length, i + 2000)
                send(JSONObject().put("t", "tx").put("s", run.substring(i, end)))
                i = end
            }
            run.clear()
        }
        for (ch in text) {
            when (ch) {
                '\n', '\r' -> { flush(); tap("Enter") }
                '\t' -> { flush(); tap("Tab") }
                else -> run.append(ch)
            }
        }
        flush()
    }

    private fun withLatched(body: () -> Unit) {
        val mods = latched.sorted()
        mods.forEach { key(it, true) }
        body()
        mods.reversed().forEach { key(it, false) }
        if (mods.isNotEmpty()) latched = emptySet()
    }

    fun releaseAll() {
        pressedKeys.toList().forEach { send(JSONObject().put("t", "k").put("c", it).put("d", false)) }
        pressedButtons.toList().forEach { send(JSONObject().put("t", "mb").put("b", it).put("d", false)) }
        pressedKeys.clear()
        pressedButtons.clear()
        latched = emptySet()
    }
}
