import Foundation
import XCTest
@testable import ConnectionPolicy

final class SessionOriginStoreTests: XCTestCase {
    func testColdStartReusesOnlyThePersistedOrigin() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("origin.json")
        let first = try XCTUnwrap(ConnectionAddress("https://first.example"))
        let second = try XCTUnwrap(ConnectionAddress("https://second.example"))
        XCTAssertFalse(SessionOriginStore(file: file).canReuse(first))
        try SessionOriginStore(file: file).claimEmptyJar(first)
        XCTAssertTrue(SessionOriginStore(file: file).canReuse(first))
        XCTAssertFalse(SessionOriginStore(file: file).canReuse(second))
    }

    func testInterruptedClearingHasNoReusableOwnerInANewProcess() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("origin.json")
        let first = try XCTUnwrap(ConnectionAddress("https://first.example"))
        let second = try XCTUnwrap(ConnectionAddress("https://second.example"))
        try SessionOriginStore(file: file).claimEmptyJar(first)
        try SessionOriginStore(file: file).invalidateBeforeClearing()
        XCTAssertFalse(SessionOriginStore(file: file).canReuse(first))
        XCTAssertFalse(SessionOriginStore(file: file).canReuse(second))
        try SessionOriginStore(file: file).claimEmptyJar(second)
        XCTAssertFalse(SessionOriginStore(file: file).canReuse(first))
        XCTAssertTrue(SessionOriginStore(file: file).canReuse(second))
    }

    func testFailedMarkerWriteAndCorruptDataFailClosed() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try Data("not-a-directory".utf8).write(to: directory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let first = try XCTUnwrap(ConnectionAddress("https://first.example"))
        let blocked = SessionOriginStore(file: directory.appendingPathComponent("origin.json"))
        XCTAssertThrowsError(try blocked.invalidateBeforeClearing())
        XCTAssertThrowsError(try blocked.claimEmptyJar(first))
        XCTAssertFalse(blocked.canReuse(first))
        XCTAssertFalse(SessionOriginStore(file: directory).canReuse(first))
    }
}
