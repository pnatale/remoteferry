package com.remoteferry.android.core

import org.json.JSONObject

/** The events the app uses (see `crates/mobile/src/lib.rs`). */
sealed interface CoreEvent {
    data class Status(val state: String) : CoreEvent
    data class Offer(val session: String, val target: String, val hostName: String, val hostOs: String) : CoreEvent
    data class Failed(val target: String, val reason: String, val retryAfter: Int) : CoreEvent
    data class Closed(val session: String, val reason: String) : CoreEvent
    data class PeerState(val session: String, val state: String) : CoreEvent
    data class ChannelOpen(val session: String) : CoreEvent
    data class Control(val session: String, val msg: JSONObject) : CoreEvent
    data class Presence(val online: Set<String>) : CoreEvent

    companion object {
        /** Device IDs travel as numbers; the app keeps them as 9 digits. */
        fun id(n: Long): String = "%09d".format(n)

        fun parse(json: String): CoreEvent? {
            val o = runCatching { JSONObject(json) }.getOrNull() ?: return null
            val session = o.optString("session")
            return when (o.optString("type")) {
                "status" -> Status(o.optString("state", "offline"))
                "viewer_offer" -> Offer(session, id(o.optLong("target")), o.optString("host_name"), o.optString("host_os"))
                "viewer_failed" -> Failed(id(o.optLong("target")), o.optString("reason", "server_error"), o.optInt("retry_after_secs"))
                "viewer_closed" -> Closed(session, o.optString("reason", "closed"))
                "peer_state" -> PeerState(session, o.optString("state"))
                "channel_open" -> ChannelOpen(session)
                "control" -> o.optJSONObject("msg")?.let { Control(session, it) }
                "presence" -> {
                    val list = o.optJSONArray("online")
                    Presence((0 until (list?.length() ?: 0)).map { id(list!!.optLong(it)) }.toSet())
                }
                else -> null
            }
        }
    }
}
