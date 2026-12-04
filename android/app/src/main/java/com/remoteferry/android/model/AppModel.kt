package com.remoteferry.android.model

import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.remoteferry.android.R
import com.remoteferry.android.core.CoreEvent
import com.remoteferry.android.core.NativeCore
import java.io.File

/**
 * App state: connection status, contacts, the password request and the
 * running session. One per process, main thread only.
 */
class AppModel(private val context: Context) {
    val prefs = Prefs(context)
    private val store = ContactStore(context)
    private val vault = PasswordVault(context)
    private val main = Handler(Looper.getMainLooper())

    var status by mutableStateOf("connecting")          // connecting | online | offline
        private set
    var contacts by mutableStateOf(store.load())
        private set
    var passwordRequest by mutableStateOf<PasswordRequest?>(null)
    var session by mutableStateOf<RemoteSession?>(null)
        private set
    var alert by mutableStateOf<String?>(null)
    var showGestures by mutableStateOf(!prefs.seenGestures)

    /** IDs known to be online; null when the server cannot tell. */
    var online by mutableStateOf<Set<String>?>(null)
        private set

    /** The connect attempt waiting for the host. */
    private var connecting: PasswordRequest? = null

    data class PasswordRequest(
        val id: String,             // device ID, digits only
        val name: String,
        val password: String = "",
        val remember: Boolean = true,
        val busy: Boolean = false,
        val error: String? = null,
    )

    // Read from the frame thread: the decoder is set once per session.
    private val decoders = java.util.concurrent.ConcurrentHashMap<String, com.remoteferry.android.video.VideoDecoder>()

    private val presenceTick = object : Runnable {
        override fun run() {
            refreshPresence()
            main.postDelayed(this, PRESENCE_INTERVAL)
        }
    }

    init {
        NativeCore.eventSink = { handle(it) }
        NativeCore.frameSink = { session, data, _, key -> decoders[session]?.decode(data, key) }
        val server = prefs.server.ifBlank { NativeCore.DEFAULT_SERVER }
        val dir = File(context.noBackupFilesDir, "RemoteFerry").apply { mkdirs() }
        NativeCore.start(server, dir.absolutePath, deviceName())
        main.postDelayed(presenceTick, PRESENCE_INTERVAL)
    }

    private fun deviceName(): String {
        val user = runCatching { Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) }.getOrNull()
        return user?.takeIf { it.isNotBlank() } ?: "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}"
    }

    // --- Connecting ---

    fun name(id: String): String = contacts.firstOrNull { it.id == id }?.name ?: (NativeCore.format(id) ?: id)

    /** Start a connection: always through the password sheet (prefilled when saved). */
    fun requestConnect(input: String) {
        val id = normalize(input) ?: run {
            alert = context.getString(R.string.error_id_digits)
            return
        }
        passwordRequest = PasswordRequest(id, name(id), vault.get(id) ?: "", remember = true)
    }

    fun submitPassword() {
        val req = passwordRequest ?: return
        if (req.password.isEmpty() || req.busy) return
        val busy = req.copy(busy = true, error = null)
        passwordRequest = busy
        connecting = busy
        if (!NativeCore.connect(req.id, req.password)) {
            passwordRequest = busy.copy(busy = false, error = context.getString(R.string.error_id_invalid))
            connecting = null
        }
    }

    fun cancelPassword() {
        passwordRequest = null
        connecting = null
    }

    // --- Presence ---

    /** Ask the server which contacts are online (also every 30 s). */
    fun refreshPresence() {
        if (session != null || inBackground) return
        if (!NativeCore.presence(contacts.map { it.id }) && contacts.isNotEmpty()) online = null
    }

    // --- Contacts ---

    fun toggleFavorite(id: String) = update(id) { it.copy(favorite = !it.favorite, saved = it.saved || !it.favorite) }

    fun addContact(input: String, name: String): Boolean {
        val id = normalize(input) ?: return false
        val trimmed = name.trim()
        if (contacts.any { it.id == id }) {
            update(id) { it.copy(saved = true, name = trimmed.ifEmpty { it.name }) }
        } else {
            save(contacts + Contact(id, trimmed.ifEmpty { NativeCore.format(id) ?: id }, saved = true))
        }
        refreshPresence()
        return true
    }

    fun remove(id: String) {
        vault.remove(id)
        save(contacts.filter { it.id != id })
    }

    fun rename(id: String, name: String) {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return
        update(id) { it.copy(name = trimmed, saved = true) }
    }

    private fun recordRecent(id: String, hostName: String) {
        val now = System.currentTimeMillis()
        if (contacts.any { it.id == id }) {
            update(id) { c ->
                // Keep a name the user chose; replace only the bare ID.
                val name = if (c.name == NativeCore.format(id) && hostName.isNotEmpty()) hostName else c.name
                c.copy(lastUsed = now, connections = c.connections + 1, name = name)
            }
        } else {
            save(contacts + Contact(id, hostName.ifEmpty { NativeCore.format(id) ?: id }, lastUsed = now, connections = 1))
        }
    }

    private fun update(id: String, change: (Contact) -> Contact) = save(contacts.map { if (it.id == id) change(it) else it })

    private fun save(list: List<Contact>) {
        contacts = list
        store.save(list)
    }

    // --- Session ---

    fun endSession() {
        val s = session ?: return
        s.releaseAll()
        NativeCore.close(s.id)
        finish(s.id)
    }

    private fun finish(sessionId: String) {
        val s = session ?: return
        if (s.id != sessionId) return
        decoders.remove(sessionId)
        s.stop()
        session = null
        refreshPresence()
    }

    // --- Background ---

    private var inBackground = false
    /** A session lost while in the background: reconnect when the app is back. */
    private var reconnectTarget: String? = null

    fun onBackground() {
        inBackground = true
    }

    fun onForeground() {
        inBackground = false
        refreshPresence()
        val target = reconnectTarget ?: return
        reconnectTarget = null
        val pw = vault.get(target)
        if (pw != null) {
            connecting = PasswordRequest(target, name(target), pw)
            NativeCore.connect(target, pw)
        } else {
            requestConnect(target)
        }
    }

    fun gesturesSeen() {
        prefs.seenGestures = true
        showGestures = false
    }

    // --- Events ---

    private fun handle(event: CoreEvent) {
        when (event) {
            is CoreEvent.Status -> {
                status = event.state
                if (event.state == "online") refreshPresence()
            }
            is CoreEvent.Presence -> online = event.online
            is CoreEvent.Offer -> {
                val id = event.target
                connecting?.takeIf { it.id == id }?.let { req ->
                    if (req.remember) vault.set(id, req.password) else vault.remove(id)
                }
                connecting = null
                passwordRequest = null
                recordRecent(id, event.hostName)
                session?.let { finish(it.id) }
                val s = RemoteSession(context, prefs, event.session, id, name(id), event.hostOs)
                decoders[event.session] = s.decoder
                session = s
            }
            is CoreEvent.Failed -> {
                val text = failureText(event.reason, event.retryAfter)
                val req = passwordRequest
                if (req != null && req.id == event.target) {
                    passwordRequest = req.copy(
                        busy = false,
                        error = text,
                        password = if (event.reason == "wrong_password") "" else req.password,
                    )
                } else {
                    alert = text
                }
                connecting = null
            }
            is CoreEvent.Closed -> {
                val s = session ?: return
                if (s.id != event.session) return
                finish(event.session)
                if (inBackground && event.reason != "closed_by_viewer" && event.reason != "closed_by_host") {
                    reconnectTarget = s.target
                    return
                }
                when (event.reason) {
                    "closed_by_viewer" -> {}
                    "closed_by_host" -> alert = context.getString(R.string.alert_closed_by_host)
                    else -> alert = context.getString(R.string.alert_connection_lost)
                }
            }
            is CoreEvent.PeerState -> {
                val s = session ?: return
                if (s.id != event.session) return
                if (event.state == "failed") {
                    NativeCore.close(event.session)
                    finish(event.session)
                    if (inBackground) reconnectTarget = s.target else alert = context.getString(R.string.alert_connection_lost)
                } else {
                    s.peerState = event.state
                }
            }
            is CoreEvent.ChannelOpen -> session?.takeIf { it.id == event.session }?.channelOpened()
            is CoreEvent.Control -> session?.takeIf { it.id == event.session }?.control(event.msg)
        }
    }

    private fun failureText(reason: String, retry: Int): String = when (reason) {
        "wrong_password" -> context.getString(R.string.fail_wrong_password)
        "too_many_attempts" ->
            if (retry > 0) context.getString(R.string.fail_too_many_attempts_in, duration(retry))
            else context.getString(R.string.fail_too_many_attempts)
        "busy" -> context.getString(R.string.fail_busy)
        "rejected" -> context.getString(R.string.fail_rejected)
        "offline" -> context.getString(R.string.fail_offline)
        "rate_limited" -> context.getString(R.string.fail_rate_limited)
        "timeout" -> context.getString(R.string.fail_timeout)
        "webrtc_error" -> context.getString(R.string.fail_webrtc)
        "version_mismatch", "protocol_error" -> context.getString(R.string.fail_version)
        else -> context.getString(R.string.fail_generic)
    }

    private fun duration(s: Int): String =
        if (s < 90) context.resources.getQuantityString(R.plurals.seconds, s, s)
        else ((s + 59) / 60).let { context.resources.getQuantityString(R.plurals.minutes, it, it) }

    companion object {
        private const val PRESENCE_INTERVAL = 30_000L

        /** Normalize what the user typed or pasted; null if it is not an ID. */
        fun normalize(input: String): String? {
            val digits = input.filter { it.isDigit() }
            return if (NativeCore.format(digits) != null) digits else null
        }
    }
}
