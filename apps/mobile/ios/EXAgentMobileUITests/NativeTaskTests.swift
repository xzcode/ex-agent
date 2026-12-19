import XCTest

final class NativeTaskTests: XCTestCase {
    private func editableFields(in web: XCUIElement) -> [XCUIElement] {
        (web.textViews.allElementsBoundByIndex + web.textFields.allElementsBoundByIndex)
            .filter { $0.exists && $0.isEnabled && $0.isHittable }
    }

    private func waitUntil(timeout: TimeInterval, _ condition: @escaping () -> Bool) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in condition() }, object: nil)
        return XCTWaiter.wait(for: [expectation], timeout: timeout) == .completed
    }

    func testAuthenticatedTaskInTheActualApplication() throws {
        continueAfterFailure = false
        let resource = try XCTUnwrap(Bundle(for: NativeTaskTests.self).url(forResource: "NativeFixture", withExtension: "json"))
        let fixture = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: resource)) as? [String: String])
        let origin = try XCTUnwrap(fixture["origin"])
        let token = try XCTUnwrap(fixture["token"])
        XCTAssertTrue(origin.hasPrefix("https://127.0.0.1:"))
        let app = XCUIApplication()
        let web = app.webViews.firstMatch
        addTeardownBlock {
            // Capture before XCTest terminates the app. Never retain field text,
            // labels, identifiers or secure input values in the public evidence.
            let documents = try XCTUnwrap(FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first)
            try app.screenshot().pngRepresentation.write(to: documents.appendingPathComponent("native-auth-state.png"), options: .atomic)
            let fields = web.exists ? web.textViews.allElementsBoundByIndex + web.textFields.allElementsBoundByIndex : []
            let controls: [String: Any] = [
                "webviews": app.webViews.count,
                "buttons": web.exists ? web.buttons.count : 0,
                "secureFields": web.exists ? web.secureTextFields.count : 0,
                "editableFields": fields.map { field -> [String: Any] in
                    ["type": field.elementType.rawValue, "enabled": field.isEnabled,
                     "hittable": field.isHittable, "valueEmpty": (field.value as? String ?? "").isEmpty]
                },
            ]
            try JSONSerialization.data(withJSONObject: controls, options: [.prettyPrinted]).write(to: documents.appendingPathComponent("native-auth-controls.json"), options: .atomic)
        }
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
        XCTAssertTrue(waitUntil(timeout: 10) { create.isEnabled && create.isHittable }, "The actual create control did not become available")
        let createPoint = create.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        let createFrame = create.frame
        let webFrame = web.frame
        let point = createPoint.screenPoint
        let documentsBeforeCreate = try XCTUnwrap(FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first)
        try app.screenshot().pngRepresentation.write(to: documentsBeforeCreate.appendingPathComponent("native-create-before.png"), options: .atomic)
        let createGeometry: [String: Any] = [
            "button": ["x": createFrame.minX, "y": createFrame.minY, "width": createFrame.width, "height": createFrame.height],
            "webview": ["x": webFrame.minX, "y": webFrame.minY, "width": webFrame.width, "height": webFrame.height],
            "tap": ["x": point.x, "y": point.y],
            "keyboards": app.keyboards.count,
            "pickerWheels": app.pickerWheels.count,
            "menus": app.menus.count,
        ]
        try JSONSerialization.data(withJSONObject: createGeometry, options: [.prettyPrinted]).write(to: documentsBeforeCreate.appendingPathComponent("native-create-geometry.json"), options: .atomic)
        XCTAssertTrue(createFrame.width > 0 && createFrame.height > 0 && webFrame.contains(point) && app.frame.contains(point), "The actual create control is outside the visible application")
        // Tap the centre of the matched visible button once. Retain its actual
        // geometry and the pre-tap screen to diagnose native input overlays.
        createPoint.tap()
        XCTAssertTrue(waitUntil(timeout: 15) { !create.exists || !create.isHittable }, "The conversation creation dialog did not close")
        let send = web.buttons["Send task"].firstMatch
        XCTAssertTrue(send.waitForExistence(timeout: 10))
        // WKWebView may expose the textarea without its HTML aria-label. The
        // closed dialog and send control scope this to the actual task composer.
        XCTAssertTrue(waitUntil(timeout: 15) { self.editableFields(in: web).count == 1 }, "Expected one enabled, hittable task editor in the current WebView")
        let candidates = editableFields(in: web)
        XCTAssertEqual(candidates.count, 1)
        let prompt = try XCTUnwrap(candidates.first)
        prompt.tap()
        prompt.typeText("/chain")
        XCTAssertTrue(waitUntil(timeout: 10) { (prompt.value as? String) == "/chain" }, "The actual task editor did not retain the exact input")
        XCTAssertTrue(waitUntil(timeout: 10) { send.isEnabled && send.isHittable }, "The actual send control did not become available")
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
