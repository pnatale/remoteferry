package com.remoteferry.android.video

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log
import android.view.Surface
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Decodes the host's H.264 stream (Annex-B access units from the Rust core)
 * with MediaCodec in hardware, straight onto a [Surface].
 *
 * [decode] is called on the core's network thread; all codec work happens on
 * a private thread. The codec is created from the first keyframe (its SPS
 * gives the size) and created again when the SPS changes (another monitor,
 * another resolution) or the surface comes back.
 */
class VideoDecoder {
    /** Main thread: the stream's pixel size changed (first frame, monitor switch). */
    var onSize: ((Int, Int) -> Unit)? = null
    /** Main thread: the first picture is on screen. */
    var onFirstFrame: (() -> Unit)? = null
    /** Any thread: the decoder lost track and needs a keyframe. */
    var onNeedKeyframe: (() -> Unit)? = null

    private val thread = HandlerThread("rf.video", android.os.Process.THREAD_PRIORITY_DISPLAY).apply { start() }
    private val handler = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())

    // All below: decoder thread only.
    private var surface: Surface? = null
    private var codec: MediaCodec? = null
    private var sps: ByteArray? = null
    private var size = 0 to 0
    private var waitingForKeyframe = true
    private var shown = false
    private val pending = ArrayDeque<ByteArray>()
    private val inputs = ArrayDeque<Int>()

    fun decode(au: ByteArray, keyframe: Boolean) {
        handler.post { process(au, keyframe) }
    }

    /** The surface to draw on, or null while there is none (app in the background). */
    fun setSurface(s: Surface?) {
        val done = CountDownLatch(1)
        handler.post {
            stopCodec()
            surface = s
            waitingForKeyframe = true
            if (s != null) onNeedKeyframe?.invoke()
            done.countDown()
        }
        // The surface must not go away while the codec still draws on it.
        done.await(500, TimeUnit.MILLISECONDS)
    }

    /** Start clean on the next keyframe (after a pause, or "refresh"). */
    fun reset() {
        handler.post {
            stopCodec()
            waitingForKeyframe = true
            onNeedKeyframe?.invoke()
        }
    }

    fun release() {
        handler.post {
            stopCodec()
            surface = null
            thread.quitSafely()
        }
    }

    private fun process(au: ByteArray, keyframe: Boolean) {
        if (waitingForKeyframe && !keyframe) return
        if (keyframe) {
            val newSps = H264.nals(au).firstOrNull { it.isNotEmpty() && (it[0].toInt() and 0x1f) == 7 }
            if (newSps != null && (codec == null || !newSps.contentEquals(sps))) {
                stopCodec()
                sps = newSps
                startCodec(newSps)
            }
        }
        val c = codec ?: run {
            waitingForKeyframe = true
            return
        }
        waitingForKeyframe = false
        pending.addLast(au)
        if (pending.size > 30) {
            // The decoder fell far behind: drop the backlog and start over from a keyframe.
            Log.w(TAG, "decoder backlog, waiting for a keyframe")
            pending.clear()
            waitingForKeyframe = true
            onNeedKeyframe?.invoke()
            return
        }
        feed(c)
    }

    private fun feed(c: MediaCodec) {
        while (pending.isNotEmpty() && inputs.isNotEmpty()) {
            val index = inputs.removeFirst()
            val au = pending.removeFirst()
            try {
                val buf = c.getInputBuffer(index) ?: continue
                if (au.size > buf.capacity()) {
                    c.queueInputBuffer(index, 0, 0, 0, 0)
                    failed("frame too large: ${au.size}")
                    return
                }
                buf.clear()
                buf.put(au)
                c.queueInputBuffer(index, 0, au.size, System.nanoTime() / 1000, 0)
            } catch (e: Exception) {
                failed("queue: $e")
                return
            }
        }
    }

    private fun startCodec(sps: ByteArray) {
        val s = surface ?: return
        val (w, h) = H264.size(sps) ?: (1920 to 1080)
        if ((w to h) != size) {
            size = w to h
            main.post { onSize?.invoke(w, h) }
        }
        try {
            val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, maxOf(w * h, 1 shl 20))
                setInteger(MediaFormat.KEY_PRIORITY, 0) // real time
                if (Build.VERSION.SDK_INT >= 30) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            }
            val c = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            c.setCallback(object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(mc: MediaCodec, index: Int) {
                    if (mc !== codec) return
                    inputs.addLast(index)
                    feed(mc)
                }

                override fun onOutputBufferAvailable(mc: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                    if (mc !== codec) return
                    try {
                        mc.releaseOutputBuffer(index, true)
                    } catch (e: Exception) {
                        return
                    }
                    if (!shown && info.size >= 0) {
                        shown = true
                        main.post { onFirstFrame?.invoke() }
                    }
                }

                override fun onError(mc: MediaCodec, e: MediaCodec.CodecException) {
                    if (mc === codec) failed("codec: ${e.diagnosticInfo}")
                }

                override fun onOutputFormatChanged(mc: MediaCodec, format: MediaFormat) {
                    if (mc !== codec) return
                    val cw = if (format.containsKey("crop-right")) format.getInteger("crop-right") - format.getInteger("crop-left") + 1
                    else format.getInteger(MediaFormat.KEY_WIDTH)
                    val ch = if (format.containsKey("crop-bottom")) format.getInteger("crop-bottom") - format.getInteger("crop-top") + 1
                    else format.getInteger(MediaFormat.KEY_HEIGHT)
                    if (cw > 0 && ch > 0 && (cw to ch) != size) {
                        size = cw to ch
                        main.post { onSize?.invoke(cw, ch) }
                    }
                }
            }, handler)
            try {
                c.configure(format, s, null, 0)
            } catch (e: Exception) {
                // Some decoders refuse KEY_LOW_LATENCY: try once more without it.
                format.removeKey(MediaFormat.KEY_LOW_LATENCY)
                c.configure(format, s, null, 0)
            }
            c.start()
            codec = c
            Log.i(TAG, "decoder ${c.name} started at ${w}x$h")
        } catch (e: Exception) {
            Log.e(TAG, "cannot start the decoder: $e")
            codec = null
        }
    }

    private fun stopCodec() {
        val c = codec ?: return
        codec = null
        inputs.clear()
        pending.clear()
        runCatching { c.stop() }
        runCatching { c.release() }
    }

    private fun failed(why: String) {
        Log.w(TAG, "decoder error ($why), waiting for a keyframe")
        stopCodec()
        sps = null
        waitingForKeyframe = true
        onNeedKeyframe?.invoke()
    }

    private companion object {
        const val TAG = "RemoteFerry"
        @Suppress("unused")
        val LOW_LATENCY = MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency
    }
}

/** Just enough H.264 parsing: NAL units and the picture size in an SPS. */
object H264 {
    /** The NAL units of an Annex-B access unit (without start codes). */
    fun nals(au: ByteArray): List<ByteArray> {
        val starts = mutableListOf<Pair<Int, Int>>() // (start code position, payload position)
        var i = 0
        while (i + 2 < au.size) {
            if (au[i].toInt() == 0 && au[i + 1].toInt() == 0 && au[i + 2].toInt() == 1) {
                val at = if (i > 0 && au[i - 1].toInt() == 0) i - 1 else i
                starts.add(at to i + 3)
                i += 3
            } else {
                i++
            }
        }
        return starts.mapIndexed { n, (_, payload) ->
            val end = if (n + 1 < starts.size) starts[n + 1].first else au.size
            au.copyOfRange(payload, maxOf(payload, end))
        }
    }

    /** Width and height (after cropping) from an SPS NAL unit, header byte included. */
    fun size(sps: ByteArray): Pair<Int, Int>? = runCatching {
        val r = Bits(unescape(sps), 8)
        val profile = r.u(8)
        r.u(8)
        r.u(8)
        r.ue()
        var chroma = 1
        if (profile in setOf(100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135)) {
            chroma = r.ue()
            if (chroma == 3) r.u(1)
            r.ue()
            r.ue()
            r.u(1)
            if (r.u(1) == 1) {
                for (k in 0 until (if (chroma == 3) 12 else 8)) {
                    if (r.u(1) == 1) {
                        var last = 8
                        var next = 8
                        repeat(if (k < 6) 16 else 64) {
                            if (next != 0) next = (last + r.se() + 256) % 256
                            if (next != 0) last = next
                        }
                    }
                }
            }
        }
        r.ue()
        when (r.ue()) {
            0 -> r.ue()
            1 -> {
                r.u(1)
                r.se()
                r.se()
                repeat(r.ue()) { r.se() }
            }
        }
        r.ue()
        r.u(1)
        val wMbs = r.ue() + 1
        val hMaps = r.ue() + 1
        val frameMbsOnly = r.u(1)
        if (frameMbsOnly == 0) r.u(1)
        r.u(1)
        var w = wMbs * 16
        var h = (2 - frameMbsOnly) * hMaps * 16
        if (r.u(1) == 1) {
            val cx = if (chroma == 0) 1 else 2
            val cy = (if (chroma == 1) 2 else 1) * (2 - frameMbsOnly)
            val l = r.ue(); val rt = r.ue(); val t = r.ue(); val b = r.ue()
            w -= (l + rt) * cx
            h -= (t + b) * cy
        }
        if (w in 16..16384 && h in 16..16384) w to h else null
    }.getOrNull()

    private fun unescape(nal: ByteArray): ByteArray {
        val out = java.io.ByteArrayOutputStream(nal.size)
        var zeros = 0
        for (b in nal) {
            val v = b.toInt() and 0xff
            if (zeros >= 2 && v == 3) {
                zeros = 0
                continue
            }
            out.write(v)
            zeros = if (v == 0) zeros + 1 else 0
        }
        return out.toByteArray()
    }

    private class Bits(val data: ByteArray, var pos: Int) {
        fun u(n: Int): Int {
            var v = 0
            repeat(n) {
                val byte = data[pos shr 3].toInt() and 0xff
                v = (v shl 1) or ((byte shr (7 - (pos and 7))) and 1)
                pos++
            }
            return v
        }

        fun ue(): Int {
            var zeros = 0
            while (u(1) == 0) {
                zeros++
                require(zeros < 32)
            }
            return ((1 shl zeros) - 1) + u(zeros)
        }

        fun se(): Int {
            val k = ue()
            return if (k and 1 == 1) (k + 1) / 2 else -(k / 2)
        }
    }
}
