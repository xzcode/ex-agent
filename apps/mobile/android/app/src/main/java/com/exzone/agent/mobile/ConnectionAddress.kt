package com.exzone.agent.mobile

import java.net.URI
import java.util.Locale

/** Only an explicit HTTPS origin is stored. Web navigation uses the same parsed origin check. */
data class ConnectionAddress private constructor(val origin: String, val host: String, val port: Int) {
    val entryUrl: String get() = "$origin/"

    fun allows(value: String): Boolean = originOf(value)?.origin == origin

    /** Restore a display route on refresh, never an arbitrary path, query or fragment. */
    fun reloadUrl(current: String?): String {
        val uri = current?.takeIf { allows(it) }?.let { parseUri(it) } ?: return entryUrl
        if (uri.rawQuery != null || uri.rawPath !in listOf("", "/", "/index.html")) return entryUrl
        val fragment = uri.rawFragment ?: return entryUrl
        val route = Regex("session=[A-Za-z0-9_-]{1,128}(&view=(conversation|details|activity|results|changes))?")
        return if (route.matches(fragment)) "$entryUrl#$fragment" else entryUrl
    }

    companion object {
        fun parse(value: String): ConnectionAddress? {
            val text = value.trim()
            val uri = parseUri(text) ?: return null
            if (uri.rawQuery != null || uri.rawFragment != null || uri.rawPath !in listOf("", "/", "/index.html")) return null
            return originOf(text)
        }

        fun isExternalHttps(value: String): Boolean = originOf(value) != null

        private fun parseUri(value: String): URI? {
            if (value.length !in 1..4096 || value.any { it.code <= 32 || it.code >= 127 || it == '\\' }) return null
            return try { URI(value) } catch (_: IllegalArgumentException) { null } catch (_: java.net.URISyntaxException) { null }
        }

        private fun originOf(value: String): ConnectionAddress? {
            val uri = parseUri(value) ?: return null
            if (!"https".equals(uri.scheme, ignoreCase = true) || uri.isOpaque || uri.rawUserInfo != null) return null
            val rawHost = uri.host ?: return null
            val host = rawHost.removePrefix("[").removeSuffix("]").lowercase(Locale.ROOT)
            if (host.isEmpty() || host.endsWith('.') || '%' in host || uri.rawAuthority?.endsWith(':') == true) return null
            if (':' !in host && host.split('.').any { it.isEmpty() || it.startsWith('-') || it.endsWith('-') || !it.all { c -> c.isLetterOrDigit() || c == '-' } }) return null
            val port = if (uri.port == -1) 443 else uri.port
            if (port !in 1..65535) return null
            val authorityHost = if (':' in host) "[$host]" else host
            val authority = authorityHost + if (port == 443) "" else ":$port"
            return ConnectionAddress("https://$authority", host, port)
        }
    }
}
