package com.exzone.agent.mobile

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

data class SavedConnection(val id: String, val name: String, val address: ConnectionAddress)

/** Names and HTTPS origins only. Authentication stays inside WebView's cookie store. */
class ConnectionStore(context: Context) {
    private val preferences = context.getSharedPreferences("connections", Context.MODE_PRIVATE)
    val ownership = SessionOwnership(
        { preferences.getString("cookieOrigin", null) },
        { origin ->
            val editor = preferences.edit()
            if (origin == null) editor.remove("cookieOrigin") else editor.putString("cookieOrigin", origin)
            editor.commit()
        }
    )

    fun all(): List<SavedConnection> = try {
        val values = JSONArray(preferences.getString("profiles", "[]") ?: "[]")
        (0 until values.length()).mapNotNull { index ->
            val item = values.getJSONObject(index)
            val address = ConnectionAddress.parse(item.optString("origin")) ?: return@mapNotNull null
            val id = item.optString("id")
            val name = item.optString("name")
            if (id.isBlank() || name.isBlank()) null else SavedConnection(id, name, address)
        }.distinctBy { it.address.origin }
    } catch (_: Exception) { emptyList() }

    fun save(name: String, address: ConnectionAddress): SavedConnection {
        val existing = all()
        val saved = SavedConnection(existing.find { it.address == address }?.id ?: UUID.randomUUID().toString(), name.trim(), address)
        write(listOf(saved) + existing.filterNot { it.id == saved.id })
        return saved
    }

    fun remove(id: String) = write(all().filterNot { it.id == id })

    private fun write(profiles: List<SavedConnection>) {
        val value = JSONArray()
        profiles.forEach { value.put(JSONObject().put("id", it.id).put("name", it.name).put("origin", it.address.origin)) }
        preferences.edit().putString("profiles", value.toString()).apply()
    }
}
