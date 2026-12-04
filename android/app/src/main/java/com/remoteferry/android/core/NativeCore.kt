package com.remoteferry.android.core

import android.os.Handler
import android.os.Looper
import org.json.JSONObject

/**
 * Bridge to the Rust viewer core (`crates/android` over `crates/mobile`, the
 * same core as the iOS app). One per process.
 *
 * Events arrive on background threads: they are parsed here and delivered on
 * the main thread. Video frames go straight to [frameSink] on the core's
 * thread (the decoder is thread-safe) to keep latency low.
 */
object NativeCore {
    const val DEFAULT_SERVER = "wss://connect.remoteferry.com/ws"

    /** Main thread: engine events. */
    var eventSink: ((CoreEvent) -> Unit)? = null

    /** Core thread: one H.264 access unit (Annex-B) for a session. */
    @Volatile
    var frameSink: ((session: String, data: ByteArray, rtpTs: Int, keyframe: Boolean) -> Unit)? = null

    private val main = Handler(Looper.getMainLooper())
    private var started = false

    init {
        System.loadLibrary("rf_android")
    }

    fun start(server: String, dataDir: String, deviceName: String) {
        if (started) return
        started = true
        nStart(server, dataDir, deviceName)
    }

    fun connect(id: String, password: String): Boolean = nConnect(id, password) == 0

    fun send(session: String, message: JSONObject) = send(session, message.toString())

    /** Ask which devices are online; the answer comes as [CoreEvent.Presence]. */
    fun presence(ids: Collection<String>): Boolean = ids.isNotEmpty() && nPresence(ids.joinToString(",")) == 1

    /** `123456789` -> `123 456 789`; null if not a valid ID. */
    fun format(id: String): String? = nFormatId(id)

    // --- JNI (crates/android/src/lib.rs) ---

    @JvmStatic private external fun nStart(server: String, dataDir: String, deviceName: String): Int
    @JvmStatic private external fun nConnect(id: String, password: String): Int
    @JvmStatic external fun send(session: String, json: String)
    @JvmStatic external fun requestKeyframe(session: String)
    @JvmStatic external fun close(session: String)
    @JvmStatic private external fun nPresence(ids: String): Int
    @JvmStatic private external fun nFormatId(id: String): String?

    @JvmStatic
    fun onEvent(json: String) {
        val event = CoreEvent.parse(json) ?: return
        main.post { eventSink?.invoke(event) }
    }

    @JvmStatic
    fun onFrame(session: String, data: ByteArray, rtpTs: Int, keyframe: Boolean) {
        frameSink?.invoke(session, data, rtpTs, keyframe)
    }
}
