import UIKit
import XCTest

final class ClipboardTests: XCTestCase {

    /// A code is for signing in from this phone: Universal Clipboard would hand
    /// it to every other device on the same Apple Account.
    @MainActor
    func testACopiedCodeStaysOnThisDeviceAndExpires() {
        let expiry = Date(timeIntervalSinceNow: 30)

        let options = Clipboard.pasteboardOptions(expiring: expiry)

        XCTAssertEqual(options[.localOnly] as? Bool, true)
        XCTAssertEqual(options[.expirationDate] as? Date, expiry)
    }
}
