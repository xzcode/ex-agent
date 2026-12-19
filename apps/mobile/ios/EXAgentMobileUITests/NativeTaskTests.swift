import XCTest

final class NativeTaskTests: XCTestCase {
    func testAuthenticatedTaskInTheActualApplication() throws {
        continueAfterFailure = false
        let resource = try XCTUnwrap(Bundle(for: NativeTaskTests.self).url(forResource: "NativeFixture", withExtension: "json"))
        let fixture = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: resource)) as? [String: String])
        let origin = try XCTUnwrap(fixture["origin"])
        let token = try XCTUnwrap(fixture["token"])
        XCTAssertTrue(origin.hasPrefix("https://127.0.0.1:"))
        let app = XCUIApplication()
        app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        addUIInterruptionMonitor(withDescription: "Owned fixture local network permission") { alert in
            guard alert.label.lowercased().contains("local network"), alert.buttons["Allow"].exists else { return false }
            alert.buttons["Allow"].tap()
            return true
        }
        app.launch()
        let name = app.textFields["connection-name"]
        XCTAssertTrue(name.waitForExistence(timeout: 30))
        name.tap()
        name.typeText("Native iOS")
        let address = app.textFields["connection-address"]
        address.tap()
        address.typeText(origin)
        app.buttons["save-connect"].tap()

        let web = app.webViews.firstMatch
        XCTAssertTrue(web.waitForExistence(timeout: 30))
        let credential = web.secureTextFields.firstMatch
        XCTAssertTrue(credential.waitForExistence(timeout: 30))
        credential.tap()
        credential.typeText(token)
        let connect = web.buttons["Connect workspace"].firstMatch
        XCTAssertTrue(connect.waitForExistence(timeout: 10))
        connect.tap()

        let newConversation = web.buttons["New conversation"].firstMatch
        XCTAssertTrue(newConversation.waitForExistence(timeout: 30))
        newConversation.tap()
        let create = web.buttons["Create conversation"].firstMatch
        XCTAssertTrue(create.waitForExistence(timeout: 15))
        create.tap()
        let promptLabel = "Describe the task you want to complete…"
        let textView = web.textViews[promptLabel].firstMatch
        let textField = web.textFields[promptLabel].firstMatch
        let prompt = textView.waitForExistence(timeout: 15) ? textView : textField
        XCTAssertTrue(prompt.waitForExistence(timeout: 15))
        prompt.tap()
        prompt.typeText("/chain")
        let send = web.buttons["Send task"].firstMatch
        XCTAssertTrue(send.waitForExistence(timeout: 10))
        send.tap()
        let complete = web.staticTexts["Completed"].firstMatch
        XCTAssertTrue(complete.waitForExistence(timeout: 60))
        XCTAssertTrue(web.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "600")).firstMatch.waitForExistence(timeout: 15))
        XCTAssertTrue(web.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "/chain")).firstMatch.exists)
        let screenshot = app.screenshot()
        let attachment = XCTAttachment(screenshot: screenshot)
        attachment.name = "EX Agent authenticated native task"
        attachment.lifetime = .keepAlways
        add(attachment)
        let documents = try XCTUnwrap(FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first)
        try screenshot.pngRepresentation.write(to: documents.appendingPathComponent("ios-task.png"), options: .atomic)
        let result = ["status": "passed", "authenticated_native_task": "passed", "result": "600", "revision": fixture["revision"] ?? ""]
        try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted]).write(to: documents.appendingPathComponent("native-task-result.json"), options: .atomic)
    }
}
