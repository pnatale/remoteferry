package com.remoteferry.android.model

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** A device in Recent / Address book. */
data class Contact(
    val id: String,               // 9 digits, no spaces
    val name: String,
    val favorite: Boolean = false,
    val saved: Boolean = false,   // in the address book (added or starred), not only recent
    val lastUsed: Long? = null,   // epoch millis
    val connections: Int = 0,
)

/** Contacts and recents, kept as JSON in the app's private files. */
class ContactStore(context: Context) {
    private val file = File(context.filesDir, "contacts.json")

    fun load(): List<Contact> = runCatching {
        val a = JSONArray(file.readText())
        (0 until a.length()).map { i ->
            val o = a.getJSONObject(i)
            Contact(
                id = o.getString("id"),
                name = o.optString("name"),
                favorite = o.optBoolean("favorite"),
                saved = o.optBoolean("saved"),
                lastUsed = if (o.has("lastUsed")) o.getLong("lastUsed") else null,
                connections = o.optInt("connections"),
            )
        }
    }.getOrDefault(emptyList())

    fun save(contacts: List<Contact>) {
        val a = JSONArray()
        contacts.forEach { c ->
            a.put(JSONObject().apply {
                put("id", c.id)
                put("name", c.name)
                put("favorite", c.favorite)
                put("saved", c.saved)
                c.lastUsed?.let { put("lastUsed", it) }
                put("connections", c.connections)
            })
        }
        runCatching {
            val tmp = File(file.parentFile, "contacts.json.tmp")
            tmp.writeText(a.toString())
            tmp.renameTo(file)
        }
    }
}

/**
 * Remembered passwords, encrypted with an AES key that never leaves the
 * Android Keystore (this device only; the app is excluded from backups).
 */
class PasswordVault(context: Context) {
    private val prefs = context.getSharedPreferences("passwords", Context.MODE_PRIVATE)

    fun get(id: String): String? = runCatching {
        val stored = prefs.getString(id, null) ?: return null
        val (iv, data) = stored.split(":").map { Base64.decode(it, Base64.NO_WRAP) }
        val c = Cipher.getInstance(TRANSFORM)
        c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
        String(c.doFinal(data), Charsets.UTF_8)
    }.getOrNull()

    fun set(id: String, password: String) {
        runCatching {
            val c = Cipher.getInstance(TRANSFORM)
            c.init(Cipher.ENCRYPT_MODE, key())
            val data = c.doFinal(password.toByteArray(Charsets.UTF_8))
            val enc = Base64.encodeToString(c.iv, Base64.NO_WRAP) + ":" + Base64.encodeToString(data, Base64.NO_WRAP)
            prefs.edit().putString(id, enc).apply()
        }
    }

    fun remove(id: String) {
        prefs.edit().remove(id).apply()
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    private companion object {
        const val ALIAS = "remoteferry.passwords"
        const val TRANSFORM = "AES/GCM/NoPadding"
    }
}

/** Small persisted preferences (same keys and defaults as the iOS app). */
class Prefs(context: Context) {
    private val d: SharedPreferences = context.getSharedPreferences("prefs", Context.MODE_PRIVATE)

    var seenGestures: Boolean
        get() = d.getBoolean("seenGestures", false)
        set(v) = d.edit().putBoolean("seenGestures", v).apply()
    var showPointer: Boolean
        get() = d.getBoolean("showPointer", true)
        set(v) = d.edit().putBoolean("showPointer", v).apply()
    var fillScreen: Boolean
        get() = d.getBoolean("fillScreen", false)
        set(v) = d.edit().putBoolean("fillScreen", v).apply()

    /** "trackpad" (default) or "direct". */
    var touchMode: String
        get() = d.getString("touchMode", null) ?: "trackpad"
        set(v) = d.edit().putString("touchMode", v).apply()

    /** "auto", "speed" or "smooth" (same values as the desktop viewer). */
    var quality: String
        get() = d.getString("quality", null) ?: "auto"
        set(v) = d.edit().putString("quality", v).apply()
    var server: String
        get() = d.getString("server", null) ?: ""
        set(v) = d.edit().putString("server", v).apply()

    /** Clipboard sync with the remote computer (on unless turned off, like the desktop viewer). */
    var clipSync: Boolean
        get() = d.getBoolean("clipSync", true)
        set(v) = d.edit().putBoolean("clipSync", v).apply()
}
