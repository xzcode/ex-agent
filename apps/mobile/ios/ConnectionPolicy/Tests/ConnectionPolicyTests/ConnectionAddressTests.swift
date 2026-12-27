import XCTest
@testable import ConnectionPolicy

final class ConnectionAddressTests: XCTestCase {
    func testCanonicalHTTPSOrigins() {
        XCTAssertEqual(ConnectionAddress(" HTTPS://Pilot.Example:443/index.html ")?.origin, "https://pilot.example")
        XCTAssertEqual(ConnectionAddress("https://192.0.2.10:7443")?.entryURL.absoluteString, "https://192.0.2.10:7443/")
        XCTAssertEqual(ConnectionAddress("https://[2001:db8::1]:7443/")?.origin, "https://[2001:db8::1]:7443")
    }

    func testConnectionRejectsCredentialsAndUnrelatedRoutes() {
        for value in ["http://pilot.example", "https://name:secret@pilot.example", "https://@pilot.example",
                      "https://pilot.example?token=secret", "https://pilot.example/#token", "https://pilot.example/api/v1",
                      "https://pilot.example/%2f", "file:///etc/passwd", "javascript:alert(1)", "https://pilot.example:0",
                      "https://pilot.example:65536", "https://pilot.example:", "https://pilot.example\\@evil.example",
                      "https://pilot.example\n.evil", "https://pilot.example./", "https://%70ilot.example", "https://[fe80::1%25en0]"] {
            XCTAssertNil(ConnectionAddress(value), value)
        }
    }

    func testExactOriginNavigation() throws {
        let selected = try XCTUnwrap(ConnectionAddress("https://pilot.example:7443"))
        XCTAssertTrue(selected.allows("https://PILOT.example:7443/api/v1/runs?limit=50#task"))
        for value in ["https://pilot.example", "http://pilot.example:7443", "https://pilot.example.evil:7443",
                      "https://evil@pilot.example:7443", "https://pilot.example:7443@evil.example",
                      "https://evil.example/?next=https://pilot.example:7443", "intent://pilot.example:7443",
                      "data:text/html,hello", "content://pilot.example:7443", "file://pilot.example:7443"] {
            XCTAssertFalse(selected.allows(value), value)
        }
    }

    func testRefreshKeepsOnlyCanonicalWorkspaceDisplayRoutes() throws {
        let selected = try XCTUnwrap(ConnectionAddress("https://pilot.example:7443"))
        XCTAssertEqual(selected.reloadURL(URL(string: "https://PILOT.example:7443/index.html#session=session-1&view=details")).absoluteString, "https://pilot.example:7443/#session=session-1&view=details")
        XCTAssertEqual(selected.reloadURL(URL(string: "https://pilot.example:7443/#session=abc_123")).absoluteString, "https://pilot.example:7443/#session=abc_123")
        for value in ["https://evil.example/#session=a", "http://pilot.example:7443/#session=a",
                      "https://pilot.example:7443/api/v1/sessions#session=a", "https://pilot.example:7443/?token=test#session=a",
                      "https://pilot.example:7443/#session=a&view=approve", "https://pilot.example:7443/#session=..%2fprivate",
                      "https://pilot.example:7443/#session=a&token=test", "https://pilot.example:7443/#view=changes",
                      "https://pilot.example:7443/#session=" + String(repeating: "a", count: 129)] {
            XCTAssertEqual(selected.reloadURL(URL(string: value)), selected.entryURL, value)
        }
        XCTAssertEqual(selected.reloadURL(nil), selected.entryURL)
    }

    func testExternalLinksRemainHTTPSWithoutUserinfo() throws {
        XCTAssertTrue(ConnectionAddress.isExternalHTTPS(try XCTUnwrap(URL(string: "https://docs.example/path?q=search#heading"))))
        XCTAssertFalse(ConnectionAddress.isExternalHTTPS(try XCTUnwrap(URL(string: "https://secret@docs.example/path"))))
        XCTAssertFalse(ConnectionAddress.isExternalHTTPS(try XCTUnwrap(URL(string: "mailto:somebody@example.com"))))
        XCTAssertFalse(ConnectionAddress.isExternalHTTPS(try XCTUnwrap(URL(string: "//docs.example/path"))))
    }
}
