import XCTest

@testable import NBEShell

final class ShowStateTintTests: XCTestCase {
    /// The 2026-12-01 ruling: LOADING is grey, like READY and LOADED, never
    /// the default colour, and never red.
    func testLoadingIsGrey() {
        XCTAssertEqual(ShowStateTint.of("LOADING"), .gray)
        XCTAssertEqual(ShowStateTint.of("LOADED"), .gray)
        XCTAssertEqual(ShowStateTint.of("READY"), .gray)
    }

    func testRunningAndErrorAreRedAndUnknownIsNeutral() {
        XCTAssertEqual(ShowStateTint.of("RUNNING"), .red)
        XCTAssertEqual(ShowStateTint.of("ERROR"), .red)
        XCTAssertEqual(ShowStateTint.of(nil), .neutral)
        XCTAssertEqual(ShowStateTint.of("SOMETHING_NEW"), .neutral)
    }
}
