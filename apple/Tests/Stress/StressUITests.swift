import XCTest

/// Every screen a user spends time on, at its largest realistic load. Opt-in, driven by
/// docs/scripts/stress-ui.sh, which injects a main-thread monitor and cuts its log by the
/// marks written here. Asserts only that each screen was reached.
@MainActor
final class StressUITests: XCTestCase {
    private var app: XCUIApplication!
    private var marks: FileHandle?
    private let environment = ProcessInfo.processInfo.environment

    override func setUp() async throws {
        try XCTSkipUnless(environment["STRESS_OUT"] != nil, "Opt-in: run docs/scripts/stress-ui.sh.")
        continueAfterFailure = false
        let path = (environment["STRESS_OUT"] ?? "") + "/marks.tsv"
        if !FileManager.default.fileExists(atPath: path) {
            FileManager.default.createFile(atPath: path, contents: nil)
        }
        marks = FileHandle(forWritingAtPath: path)
        try marks?.seekToEnd()
    }

    /// Six accounts: what most people have, and the baseline for idle CPU.
    func test1SmallList() {
        launch(["-store-demo", "list"])
        phase("small-idle", settle: 65) {}
    }

    /// 500 accounts in 10 groups. The first launch also seeds them.
    func test2LargeList() {
        launch(["-store-demo", "groups-stress"])
        XCTAssertTrue(app.staticTexts["Service0"].waitForExistence(timeout: 30)
            || app.navigationBars["MFA"].waitForExistence(timeout: 30))
        app.terminate()
        launch()
        XCTAssertTrue(app.navigationBars["MFA"].waitForExistence(timeout: 30))
        phase("large-idle", settle: 65) {}
        phase("scroll") {
            for _ in 0..<20 { app.swipeUp(velocity: .fast) }
            for _ in 0..<20 { app.swipeDown(velocity: .fast) }
        }
        phase("search") {
            let field = app.searchFields.firstMatch
            field.tap()
            for character in "service12" { field.typeText(String(character)) }
        }
        phase("search-idle", settle: 20) {}
    }

    /// Each screen opened repeatedly over the large list, to see what stays behind.
    func test3Screens() {
        launch(["-store-demo", "groups-stress"])
        XCTAssertTrue(app.navigationBars["MFA"].waitForExistence(timeout: 30))
        for round in 1...2 {
            phase("copy-\(round)") { for _ in 0..<15 { row.tap() } }
            phase("edit-\(round)") {
                for _ in 0..<8 {
                    row.swipeRight()
                    app.buttons["Edit"].firstMatch.tap()
                    app.buttons["Cancel"].firstMatch.tap()
                }
            }
            phase("groups-\(round)") {
                for _ in 0..<8 {
                    more("Groups")
                    app.buttons["Done"].firstMatch.tap()
                }
            }
            phase("settings-\(round)") {
                for _ in 0..<8 {
                    more("Settings")
                    app.buttons["Done"].firstMatch.tap()
                }
            }
        }
        phase("idle-after", settle: 30) {}
        // Once: with the menu open XCTest waits a minute for the countdown rings to stop.
        phase("qr") {
            row.press(forDuration: 1)
            app.buttons["Show QR code…"].firstMatch.tap()
            app.buttons["Show the code"].firstMatch.tap()
            enterPasscode()
            sleep(3)
        }
    }

    func test4Backup() {
        launch(["-store-demo", "groups-stress"])
        XCTAssertTrue(app.navigationBars["MFA"].waitForExistence(timeout: 30))
        more("Settings")
        app.swipeUp()
        app.buttons["Backup"].firstMatch.tap()
        for (index, field) in [app.secureTextFields["Backup password"], app.secureTextFields["Password again"]].enumerated() {
            XCTAssertTrue(field.waitForExistence(timeout: 10), "field \(index)")
            field.tap()
            field.typeText("correct horse")
        }
        phase("export", settle: 5) {
            app.buttons["Export…"].tap()
            enterPasscode()
        }
    }

    private var row: XCUIElement {
        app.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH 'Service' AND label CONTAINS 'code'")).firstMatch
    }

    /// The simulator has a passcode prompt and takes any passcode.
    private func enterPasscode() {
        let field = XCUIApplication(bundleIdentifier: "com.apple.springboard").secureTextFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "passcode prompt")
        field.typeText("1\n")
    }

    private func more(_ item: String) {
        let button = app.buttons[item].firstMatch
        if !button.exists { app.navigationBars.buttons["More"].firstMatch.tap() }
        XCTAssertTrue(button.waitForExistence(timeout: 10), item)
        button.tap()
        sleep(1)
    }

    // MARK: - Driving

    private func launch(_ arguments: [String] = []) {
        app = XCUIApplication()
        app.launchArguments = arguments + ["-lock-enabled", "<false/>", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launchEnvironment = [
            "DYLD_INSERT_LIBRARIES": environment["STRESS_DYLIB"] ?? "",
            "STALLMON_OUT": (environment["STRESS_OUT"] ?? "") + "/stallmon.tsv",
            "STALLMON_APP": "MFA-iOS",
        ]
        phase("launch", settle: 3) { app.launch() }
    }

    private func phase(_ name: String, settle: UInt32 = 2, _ body: () -> Void) {
        mark(name, "begin")
        body()
        sleep(settle)
        mark(name, "end")
    }

    private func mark(_ name: String, _ edge: String) {
        marks?.write(Data("\(Date().timeIntervalSince1970)\t\(name)\t\(edge)\n".utf8))
    }
}
