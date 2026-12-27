package com.exzone.agent.mobile

import org.junit.Assert.*
import org.junit.Test

class ConnectionAddressTest {
    @Test fun canonicalizesOnlyTheSelectedHttpsOrigin() {
        assertEquals("https://pilot.example", ConnectionAddress.parse(" HTTPS://Pilot.Example:443/index.html ")?.origin)
        assertEquals("https://192.0.2.10:7443/", ConnectionAddress.parse("https://192.0.2.10:7443")?.entryUrl)
        assertEquals("https://[2001:db8::1]:7443", ConnectionAddress.parse("https://[2001:db8::1]:7443/")?.origin)
    }

    @Test fun refusesCredentialsDowngradeAndUnrelatedRoutesAtConnectionTime() {
        listOf("http://pilot.example", "https://name:secret@pilot.example", "https://@pilot.example", "https://pilot.example?token=secret", "https://pilot.example/#token", "https://pilot.example/api/v1", "https://pilot.example/%2f", "file:///etc/passwd", "javascript:alert(1)", "https://pilot.example:0", "https://pilot.example:65536", "https://pilot.example:", "https://pilot.example\\@evil.example", "https://pilot.example\n.evil", "https://pilot.example./", "https://%70ilot.example", "https://[fe80::1%25en0]").forEach {
            assertNull(it, ConnectionAddress.parse(it))
        }
    }

    @Test fun navigationComparesSchemeHostAndEffectivePortInsteadOfPrefixes() {
        val selected = ConnectionAddress.parse("https://pilot.example:7443")!!
        assertTrue(selected.allows("https://PILOT.example:7443/api/v1/runs?limit=50#task"))
        listOf("https://pilot.example", "http://pilot.example:7443", "https://pilot.example.evil:7443", "https://evil@pilot.example:7443", "https://pilot.example:7443@evil.example", "https://evil.example/?next=https://pilot.example:7443", "intent://pilot.example:7443", "data:text/html,hello", "content://pilot.example:7443", "file://pilot.example:7443").forEach { assertFalse(it, selected.allows(it)) }
    }

    @Test fun refreshKeepsOnlyCanonicalWorkspaceDisplayRoutes() {
        val selected = ConnectionAddress.parse("https://pilot.example:7443")!!
        assertEquals("https://pilot.example:7443/#session=session-1&view=details", selected.reloadUrl("https://PILOT.example:7443/index.html#session=session-1&view=details"))
        assertEquals("https://pilot.example:7443/#session=abc_123", selected.reloadUrl("https://pilot.example:7443/#session=abc_123"))
        listOf(null, "https://evil.example/#session=a", "http://pilot.example:7443/#session=a", "https://pilot.example:7443/api/v1/sessions#session=a", "https://pilot.example:7443/?token=test#session=a", "https://pilot.example:7443/#session=a&view=approve", "https://pilot.example:7443/#session=..%2fprivate", "https://pilot.example:7443/#session=a&token=test", "https://pilot.example:7443/#view=changes", "https://pilot.example:7443/#session=" + "a".repeat(129)).forEach {
            assertEquals(it, selected.entryUrl, selected.reloadUrl(it))
        }
    }

    @Test fun externalOpeningStillRequiresAnAbsoluteHttpsUrlWithoutUserinfo() {
        assertTrue(ConnectionAddress.isExternalHttps("https://docs.example/path?q=search#heading"))
        assertFalse(ConnectionAddress.isExternalHttps("https://secret@docs.example/path"))
        assertFalse(ConnectionAddress.isExternalHttps("mailto:somebody@example.com"))
        assertFalse(ConnectionAddress.isExternalHttps("//docs.example/path"))
    }
}
