import AppKit
import Bootstrap
import CoreAudio
import Network
import XCTest
@testable import NBEPageKit
@testable import NBEProtocol
@testable import NBEShell

/// SPEC v0.4.46 row 28: what an operator types into the address field.
final class WebAddressTests: XCTestCase {
    private func opens(_ typed: String) -> String? { WebAddress.resolve(typed)?.absoluteString }

    func testAnAddressIsItselfAndASiteNameIsItsSecureAddress() {
        XCTAssertEqual(opens("https://apnews.com/article/x?y=1#z"), "https://apnews.com/article/x?y=1#z")
        XCTAssertEqual(opens("  http://example.com \n"), "http://example.com")
        XCTAssertEqual(opens("apnews.com"), "https://apnews.com")
        XCTAssertEqual(opens("www.bbc.co.uk/news?a=b"), "https://www.bbc.co.uk/news?a=b")
        XCTAssertEqual(opens("example.com:8443/x"), "https://example.com:8443/x")
        XCTAssertEqual(opens("localhost:8080"), "http://localhost:8080")
        XCTAssertEqual(opens("192.168.1.20/cam"), "http://192.168.1.20/cam")
    }

    func testWordsAreASearch() {
        XCTAssertEqual(opens("winter solstice"), "https://www.google.com/search?q=winter%20solstice")
        XCTAssertEqual(opens("solstice"), "https://www.google.com/search?q=solstice")
        XCTAssertEqual(opens("what is 3.5"), "https://www.google.com/search?q=what%20is%203.5")
        XCTAssertEqual(opens("3.5"), "https://www.google.com/search?q=3.5")
    }

    func testNothingButTheWebIsOpened() {
        for typed in ["screen:", "file:///etc/passwd", "file://localhost/etc/passwd", "javascript:alert(1)", "data:text/html,x", "ftp://example.com", "facetime:me", "x-apple.systempreferences:com.apple.preference", "http://", "https:///x", "", "   "] {
            XCTAssertNil(opens(typed), typed)
        }
        // With a number it reads as a machine's name and its port: words.
        XCTAssertEqual(opens("screen:1"), "https://www.google.com/search?q=screen:1")
    }

    func testASiteIsNamedWithoutWhatMayBePrivate() {
        XCTAssertEqual(WebAddress.site("https://me:secret@www.example.com:8443/room/k3y?token=t"), "example.com")
        XCTAssertEqual(WebAddress.site(""), "")
    }
}

/// The lines between the render node and its page helper.
final class PageWireTests: XCTestCase {
    func testOrders() {
        XCTAssertEqual(PageOrder(line: #"{"do":"open","url":"https://example.com/a"}"#), .open(URL(string: "https://example.com/a")!))
        XCTAssertEqual(PageOrder(line: #"{"do":"fill","on":false}"#), .fill(false))
        XCTAssertEqual(PageOrder(line: #"{"do":"fill"}"#), .fill(true))
        XCTAssertEqual(PageOrder(line: #"{"do":"open","seeThrough":true,"url":"https://example.com/a"}"#), .open(URL(string: "https://example.com/a")!, seeThrough: true))
        XCTAssertEqual(PageOrder(line: #"{"do":"seeThrough","on":true}"#), .seeThrough(true))
        XCTAssertEqual(PageOrder(line: #"{"do":"seeThrough","on":false}"#), .seeThrough(false))
        XCTAssertEqual(PageOrder(line: #"{"do":"controls","on":true}"#), .controls(true))
        XCTAssertEqual(PageOrder(line: #"{"do":"watched","on":false}"#), .watched(false))
        XCTAssertEqual(PageOrder(line: #"{"do":"air","on":false}"#), .air(false))
        XCTAssertEqual(PageOrder(line: #"{"do":"hear"}"#), .hear)
        XCTAssertEqual(PageOrder(line: #"{"do":"open","url":"screen:"}"#), .screen)
        XCTAssertEqual(PageOrder(line: #"{"do":"choose"}"#), .choose)
        for (word, order) in [("back", PageOrder.back), ("forward", .forward), ("reload", .reload), ("bigger", .bigger), ("smaller", .smaller)] {
            XCTAssertEqual(PageOrder(line: "{\"do\":\"\(word)\"}"), order)
        }
    }

    func testALineThatIsNoOrderIsNothing() {
        for line in ["", "open", "{}", #"{"do":"format"}"#, #"{"do":"open"}"#, #"{"do":"open","url":"file://localhost/etc/passwd"}"#, #"{"do":"open","url":"javascript:1"}"#, #"{"do":"open","url":"screen:1"}"#] {
            XCTAssertNil(PageOrder(line: line), line)
        }
    }

    func testWhatTheHelperSays() throws {
        XCTAssertEqual(PageSays.ready(width: 1920, height: 1080, surfaces: [4, 5]).line, #"{"on":"ready","width":1920,"height":1080,"surfaces":[4,5]}"#)
        XCTAssertEqual(PageSays.frame(slot: 3, seq: 91).line, #"{"on":"frame","slot":3,"seq":91}"#)
        XCTAssertEqual(PageSays.alive.line, #"{"on":"alive"}"#)
        var r = PageReport()
        r.url = "https://example.com/a"
        r.title = "Line one\nline two \"quoted\""
        r.back = true
        let line = PageSays.page(r).line
        XCTAssertFalse(line.contains("\n"), "one line, whatever a page is called")
        let o = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        let page = try XCTUnwrap(o["page"] as? [String: Any])
        XCTAssertEqual(page["title"] as? String, r.title)
        XCTAssertEqual(page["back"] as? Bool, true)
        XCTAssertNil(page["error"])
        XCTAssertNil(page["sound"], "nothing is claimed where macOS does not say")
        r.sound = PageEar.ask.rawValue
        XCTAssertTrue(PageSays.page(r).line.contains(#""sound":"ask""#))
        // Left 1, right -0.5, as the render node reads them: little-endian floats.
        XCTAssertEqual(PageSays.sound(rate: 44100, samples: [1, -0.5]).line, #"{"on":"sound","rate":44100.0,"pcm":"AACAPwAAAL8="}"#)
    }

    /// A page is quiet most of the time: its silence is not sent, but the end
    /// of a word, and a breath in it, are.
    func testSilenceIsNotSentButAPauseIs() {
        var gate = SoundGate()
        let quiet = [Float](repeating: 0, count: 960), loud = quiet.dropLast() + [0.001]
        XCTAssertFalse(gate.lets(quiet, rate: 48000), "nothing has played")
        XCTAssertTrue(gate.lets(Array(loud), rate: 48000))
        let sent = (0..<200).map { _ in gate.lets(quiet, rate: 48000) }
        XCTAssertEqual(sent.filter { $0 }.count, 49, "half a second of it, 10 ms at a time")
        XCTAssertEqual(sent.lastIndex(of: true), 48, "and then no more")
        XCTAssertTrue(gate.lets(Array(loud), rate: 48000), "it plays again")
    }

    @available(macOS 14.4, *)
    func testLeftAndRightHoweverADeviceLaysThemOut() {
        func both(_ sides: [[Float]], channels: UInt32) -> [Float] {
            let list = AudioBufferList.allocate(maximumBuffers: max(1, sides.count))
            list.count = sides.count
            defer { free(list.unsafeMutablePointer) }
            let held = sides.map { s -> UnsafeMutableBufferPointer<Float> in
                let b = UnsafeMutableBufferPointer<Float>.allocate(capacity: s.count)
                _ = b.initialize(from: s)
                return b
            }
            defer { held.forEach { $0.deallocate() } }
            for (n, b) in held.enumerated() {
                list[n] = AudioBuffer(mNumberChannels: channels, mDataByteSize: UInt32(b.count * 4), mData: UnsafeMutableRawPointer(b.baseAddress))
            }
            return PageSound.both(list.unsafePointer)
        }
        XCTAssertEqual(both([[1, 2, 3, 4]], channels: 2), [1, 2, 3, 4], "in turn")
        XCTAssertEqual(both([[1, 3], [2, 4]], channels: 1), [1, 2, 3, 4], "each its own")
        XCTAssertEqual(both([[1, 2]], channels: 1), [1, 1, 2, 2], "one for both")
        XCTAssertEqual(both([], channels: 2), [])
    }

    func testAPictureNeverGoesInASurfaceSomeoneHolds() {
        var turn = SurfaceTurn(count: 4)
        XCTAssertEqual(turn.next { _ in false }, 0)
        XCTAssertEqual(turn.next { _ in false }, 1)
        XCTAssertEqual(turn.next { $0 == 2 }, 3, "the held one is stepped over")
        XCTAssertNil(turn.next { $0 != 3 }, "the newest is never written over, though it is free")
        XCTAssertEqual(turn.next { _ in false }, 0)
    }

    func testBiggerAndSmallerStepAndStopAtTheEnds() {
        XCTAssertEqual(PageZoom.bigger(than: PageZoom.start), 1.75)
        XCTAssertEqual(PageZoom.smaller(than: PageZoom.start), 1.25)
        XCTAssertEqual(PageZoom.bigger(than: 3), 3)
        XCTAssertEqual(PageZoom.smaller(than: 0.75), 0.75)
    }

    func testAPlaceInTheWindowIsTheSamePlaceOnThePage() throws {
        let page = CGSize(width: 1920, height: 1080)
        // A window wider than the picture: black at the sides.
        let wide = CGSize(width: 1160, height: 540)
        XCTAssertEqual(PagePoint.picture(in: wide, page: page), CGRect(x: 100, y: 0, width: 960, height: 540))
        XCTAssertEqual(PagePoint.onPage(CGPoint(x: 100, y: 0), view: wide, page: page), CGPoint(x: 0, y: 0))
        XCTAssertEqual(PagePoint.onPage(CGPoint(x: 580, y: 270), view: wide, page: page), CGPoint(x: 960, y: 540))
        XCTAssertNil(PagePoint.onPage(CGPoint(x: 99, y: 270), view: wide, page: page), "beside the picture is not on the page")
    }

    func testAFailureIsInPlainWords() {
        let e = { (code: Int) in PageTrouble.words(NSError(domain: NSURLErrorDomain, code: code)) }
        XCTAssertEqual(e(NSURLErrorCannotFindHost), "No site has that address.")
        XCTAssertEqual(e(NSURLErrorNotConnectedToInternet), "This Mac is not on the internet.")
        XCTAssertEqual(e(NSURLErrorServerCertificateUntrusted), "The site's security certificate is not trusted, so it was not opened.")
        XCTAssertNil(e(NSURLErrorCancelled), "a load replaced by another is not a failure")
        XCTAssertEqual(PageTrouble.words(NSError(domain: "Other", code: 7)), "That page did not open.")
    }
}

/// SPEC v0.4.46 row 45: the board says whether viewers hear a page, and what
/// to press when they do not.
final class WebPageSoundTests: XCTestCase {
    private func line(_ more: String) throws -> BrowserLine {
        try JSONDecoder().decode(BrowserLine.self, from: Data(#"{"browserId":"web","state":"open","url":"https://news.example/a","title":"A story"\#(more)}"#.utf8))
    }

    private func status(muted: Bool? = nil, onAir: Bool = false) throws -> StatusSnapshot {
        let view = onAir ? #","viewSources":["browser:web"]"# : ""
        let own = muted.map { #","audioBuses":{"clip":{"muted":false,"gainDb":null},"browser:web":{"muted":\#($0),"gainDb":-6}}"# } ?? ""
        return try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"stateVersion":1,"showState":"RUNNING"\#(view)\#(own)}"#.utf8))
    }

    func testAPageThatIsNotHeardIsOnePressFromBeingHeard() throws {
        let press = ShellCommand.browserControl(browserId: "web", action: .hear)
        let ask = WebPages.sound(try line(#","sound":"ask","playing":true"#), status: try status())
        XCTAssertEqual(ask.press, press)
        XCTAssertFalse(ask.heard || ask.open)
        XCTAssertTrue(ask.playing)
        XCTAssertEqual(WebPages.sound(try line(#","sound":"refused""#), status: try status()).press, press)
        // A helper from before row 45 cannot be asked.
        XCTAssertNil(WebPages.sound(try line(""), status: try status()).press)
    }

    /// Once it is heard its key is a mute, as a browser's own tab has one.
    func testAPageThatIsHeardIsMutedAndUnmutedByTheSameKey() throws {
        let heard = try line(#","sound":"heard","playing":false"#)
        for state in [try status(), try status(muted: false)] {
            let open = WebPages.sound(heard, status: state)
            XCTAssertTrue(open.heard && open.open)
            XCTAssertEqual(open.press, .audioPageMute(browserId: "web", muted: true))
        }
        let off = WebPages.sound(heard, status: try status(muted: true))
        XCTAssertFalse(off.heard)
        XCTAssertTrue(off.open, "its fader is still its own")
        XCTAssertEqual(off.press, .audioPageMute(browserId: "web", muted: false))
        // Muted here and not let by macOS: that comes first.
        XCTAssertEqual(WebPages.sound(try line(#","sound":"ask""#), status: try status(muted: true)).press,
                       .browserControl(browserId: "web", action: .hear))
    }

    /// SPEC v0.4.46 row 88: the same key takes the page's background away and gives it back.
    func testOneKeyTakesAPagesBackgroundAwayAndGivesItBack() throws {
        for (now, press) in [("", ShellCommand.PageAction.seeThrough), (#","seeThrough":false"#, .seeThrough), (#","seeThrough":true"#, .solid)] {
            XCTAssertEqual(WebPages.seeThrough(try line(now)), .browserControl(browserId: "web", action: press), now)
        }
    }

    /// Its line is its sound while viewers have it, and its tally otherwise.
    func testAPagesLineIsItsSoundWhileItIsHeard() throws {
        func row(_ peaks: String, page: Bool = true) throws -> InputRow {
            let line = page ? #"{"browserId":"web","state":"open","title":"A story"}"# : ""
            let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"browsers":[\#(line)],"busPeakDbfs":{\#(peaks)}}"#.utf8))
            let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"browsers":[{"browserId":"web","url":null}]}"#.utf8))
            return try XCTUnwrap(WebPages.rows(status: try status(onAir: true), telemetry: t, show: show, names: [:]).first)
        }
        XCTAssertEqual(try row(#""browser:web":-12"#).line, .sound(bus: "browser:web", dbfs: -12))
        XCTAssertEqual(try row(#""clip":-12"#).line, .on(.gold), "on the air, and nothing is heard of it")
        XCTAssertNil(try row(#""browser:web":-12"#, page: false).level, "closed, it has no sound")
    }

    /// In the room a clip in a page plays either way, so its row says when
    /// the viewers have it without its sound; a page that is only read has
    /// nothing missing.
    func testAClipOnTheAirWithoutItsSoundSaysSo() throws {
        func says(_ more: String, onAir: Bool, muted: Bool? = nil) throws -> String {
            let json = #"{"browsers":[{"browserId":"web","state":"open","url":"https://news.example/a","title":"A story"\#(more)}]}"#
            let t = try JSONDecoder().decode(Telemetry.self, from: Data(json.utf8))
            let show = try JSONDecoder().decode(ShowStateView.self, from: Data(#"{"browsers":[{"browserId":"web","url":null}]}"#.utf8))
            return try XCTUnwrap(WebPages.rows(status: try status(muted: muted, onAir: onAir), telemetry: t, show: show, names: [:]).first).detail
        }
        XCTAssertEqual(try says(#","sound":"ask","playing":true"#, onAir: true), "on air, no sound: A story")
        XCTAssertEqual(try says(#","playing":true"#, onAir: true), "on air, no sound: A story")
        for heardOrQuiet in [#","sound":"heard","playing":true"#, #","sound":"ask","playing":false"#] {
            XCTAssertEqual(try says(heardOrQuiet, onAir: true), "on air: A story")
        }
        XCTAssertFalse(try says(#","sound":"ask","playing":true"#, onAir: false).contains("no sound"), "off the air nobody misses it")
        let heard = #","sound":"heard","playing":true"#
        XCTAssertEqual(try says(heard, onAir: true, muted: true), "on air, muted: A story")
        XCTAssertEqual(try says(heard, onAir: true, muted: false), "on air: A story")
        XCTAssertEqual(try says(#","sound":"heard","playing":false"#, onAir: true, muted: true), "on air: A story", "nothing plays")
        XCTAssertFalse(try says(heard, onAir: false, muted: true).contains("muted"))
    }
}

/// SPEC v0.4.46 row 50: a window, an app or a screen of this Mac on the board.
final class ScreenShareTests: XCTestCase {
    private func row(_ line: String, onAir: Bool = false, screen: Bool = true) throws -> InputRow {
        let t = try JSONDecoder().decode(Telemetry.self, from: Data(#"{"browsers":[\#(line)]}"#.utf8))
        var show = ShowStateView()
        show.browsers = [.init(browserId: "s1", url: screen ? "screen:" : nil)]
        let view = onAir ? #","viewSources":["browser:s1"]"# : ""
        let status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"stateVersion":1,"showState":"RUNNING"\#(view)}"#.utf8))
        return try XCTUnwrap(WebPages.rows(status: status, telemetry: t, show: show, names: [:]).first)
    }

    func testItsRowSaysWhatItShowsOrThatNothingIsChosen() throws {
        let closed = try row("")
        XCTAssertEqual([closed.name, closed.detail], ["Screen share", "nothing chosen"])
        XCTAssertEqual(closed.kind, .screen)
        XCTAssertEqual(try row("", screen: false).kind, .page)
        let open = #"{"browserId":"s1","state":"open","url":"screen:","title":"""#
        XCTAssertEqual(try row(open + "}").detail, "choose what to show")
        XCTAssertEqual(try row(open + "}", onAir: true).detail, "on air, nothing chosen")
        XCTAssertEqual(try row(open + #","error":"You stopped showing it. Choose again."}"#).detail, "You stopped showing it. Choose again.")
        let keynote = #"{"browserId":"s1","state":"open","url":"screen:","title":"Keynote: Budget"}"#
        XCTAssertEqual(try row(keynote, onAir: true).detail, "on air: Keynote: Budget")
        XCTAssertEqual(try row(keynote).detail, "ready: Keynote: Budget")
    }

    /// One press of its key brings macOS's list, closed or open; it never
    /// opens the share anew, which would take what viewers see away.
    func testItsKeyBringsTheListAndLeavesWhatIsShown() throws {
        XCTAssertEqual(WebPages.choose("s1", open: true), [.browserControl(browserId: "s1", action: .choose)])
        XCTAssertEqual(WebPages.choose("s1", open: false), [.browserOpen(browserId: "s1", url: "screen:"), .browserControl(browserId: "s1", action: .choose)])
    }

    func testAnAppIsHeardAndMutedAndAWholeScreenIsSilent() throws {
        func line(_ more: String) throws -> BrowserLine {
            try JSONDecoder().decode(BrowserLine.self, from: Data(#"{"browserId":"s1","url":"screen:","title":"Music"\#(more)}"#.utf8))
        }
        let status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"stateVersion":1,"showState":"RUNNING"}"#.utf8))
        let app = WebPages.sound(try line(#","sound":"heard""#), status: status)
        XCTAssertEqual(app.press, .audioPageMute(browserId: "s1", muted: true))
        XCTAssertTrue(app.says.contains("this app"), app.says)
        let screen = WebPages.sound(try line(""), status: status)
        XCTAssertNil(screen.press)
        XCTAssertTrue(screen.says.contains("whole screen"), screen.says)
    }
}

/// What the helper does with what the operator chose. Its list is macOS's own
/// and only a hand can use it; a window of this process stands for the choice.
/// Needs a screen.
@available(macOS 14.4, *)
@MainActor
final class ScreenHostTests: XCTestCase {
    final class Pictures: @unchecked Sendable {
        private let lock = NSLock()
        private var all: [(CGRect, [UInt32])] = []
        /// Where the content is, and the colour in the middle of it, just
        /// outside it, and in the picture's corner.
        func add(_ b: CVPixelBuffer, _ r: CGRect) {
            CVPixelBufferLockBaseAddress(b, .readOnly)
            defer { CVPixelBufferUnlockBaseAddress(b, .readOnly) }
            let (row, base) = (CVPixelBufferGetBytesPerRow(b), CVPixelBufferGetBaseAddress(b)!)
            func at(_ x: Int, _ y: Int) -> UInt32 { base.load(fromByteOffset: y * row + x * 4, as: UInt32.self) }
            let seen = [at(Int(r.midX), Int(r.midY)), at(min(Int(r.maxX) + 4, 1919), Int(r.midY)), at(1919, 1079)]
            lock.withLock { all.append((r, seen)) }
        }
        var last: (CGRect, [UInt32])? { lock.withLock { all.last } }
        var count: Int { lock.withLock { all.count } }
    }

    private func window(_ size: NSSize) throws -> NSWindow {
        try XCTSkipIf(NSScreen.screens.isEmpty, "no screen")
        _ = NSApplication.shared
        let w = ParkedWindow(size: size)
        w.backgroundColor = NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        w.orderFrontRegardless()
        return w
    }

    /// A window of any size fills the picture as far as its shape lets it, in
    /// the middle, with nothing round it.
    func testAWindowOfAnyShapeIsInTheMiddle() async throws {
        let w = try window(NSSize(width: 600, height: 600))
        defer { w.orderOut(nil) }
        let got = Pictures()
        let capture = PageCapture(width: 1920, height: 1080, of: .thisMac)
        capture.onPicture = { got.add($0, $1) }
        try await capture.start(filter: try await PageCapture.own(w), fps: 30, sound: false)
        let end = Date().addingTimeInterval(8)
        while got.last == nil, Date() < end { try await Task.sleep(for: .milliseconds(30)) }
        let (place, seen) = try XCTUnwrap(got.last, "a picture")
        XCTAssertEqual(place.width, 1080, accuracy: 4, "\(place)")
        XCTAssertEqual(place.height, 1080, accuracy: 4, "\(place)")
        // Red, to a hair: the display's own colours are in between.
        let (red, green, blue) = (seen[0] >> 16 & 0xFF, seen[0] >> 8 & 0xFF, seen[0] & 0xFF)
        XCTAssert(red > 240 && green < 16 && blue < 16, "what is there: \(red) \(green) \(blue)")
        XCTAssertEqual(seen[1], 0, "and nothing beside it")
        // Let go, nothing it still hands over is passed on.
        await capture.end()
        XCTAssertNil(capture.stream)
        // One that was being handed over in that moment is dealt with first.
        await withCheckedContinuation { k in capture.after { k.resume() } }
        let count = got.count
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(got.count, count)
        // And the next choice is.
        try await capture.start(filter: try await PageCapture.own(w), fps: 30, sound: false)
        let again = Date().addingTimeInterval(8)
        while got.count == count, Date() < again { try await Task.sleep(for: .milliseconds(30)) }
        XCTAssertGreaterThan(got.count, count)
        await capture.end()
    }

    func testAPictureIsCopiedToTheMiddle() throws {
        let frames = try XCTUnwrap(SharedFrames(width: 64, height: 36))
        var made: CVPixelBuffer?
        CVPixelBufferCreate(nil, 64, 36, kCVPixelFormatType_32BGRA, nil, &made)
        let b = try XCTUnwrap(made)
        CVPixelBufferLockBaseAddress(b, [])
        let row = CVPixelBufferGetBytesPerRow(b)
        memset(CVPixelBufferGetBaseAddress(b)!, 7, row * 36)
        CVPixelBufferUnlockBaseAddress(b, [])
        func at(_ slot: Int, _ x: Int, _ y: Int) -> UInt8 {
            let s = IOSurfaceLookup(frames.ids[slot])!
            IOSurfaceLock(s, .readOnly, nil)
            defer { IOSurfaceUnlock(s, .readOnly, nil) }
            return IOSurfaceGetBaseAddress(s).load(fromByteOffset: y * IOSurfaceGetBytesPerRow(s) + x * 4, as: UInt8.self)
        }
        let whole = try XCTUnwrap(frames.put(b, content: CGRect(x: 0, y: 0, width: 64, height: 36)))
        XCTAssertEqual([at(whole.slot, 0, 0), at(whole.slot, 63, 35)], [7, 7])
        let part = try XCTUnwrap(frames.put(b, content: CGRect(x: 0, y: 0, width: 36, height: 36)))
        XCTAssertEqual([13, 14, 49, 50].map { at(part.slot, $0, 18) }, [0, 7, 7, 0], "36 wide in 64")
        let none = try XCTUnwrap(frames.clear())
        XCTAssertEqual(at(none.slot, 32, 18), 0)
        XCTAssertEqual([whole.seq, part.seq, none.seq], [1, 2, 3])
    }

    /// The surfaces are nobody's by their number: they go in one message to
    /// the process that waits for them, in slot order, and the right to each
    /// goes along, so that it is free to be written when it has been taken.
    func testThePicturesGoToTheOneWhoWaitsForThem() throws {
        let name = "nbe.test.\(getpid()).\(UInt32.random(in: 0...UInt32.max))"
        var port = mach_port_t()
        XCTAssertEqual(bootstrap_check_in(bootstrap_port, name, &port), KERN_SUCCESS)
        defer { mach_port_mod_refs(mach_task_self_, port, MACH_PORT_RIGHT_RECEIVE, -1) }
        let frames = try XCTUnwrap(SharedFrames.given(to: name))
        let m = UnsafeMutableRawPointer.allocate(byteCount: 1024, alignment: 8)
        defer { m.deallocate() }
        let head = m.assumingMemoryBound(to: mach_msg_header_t.self)
        XCTAssertEqual(mach_msg(head, MACH_RCV_MSG | MACH_RCV_TIMEOUT, 0, 1024, port, 0, 0), KERN_SUCCESS)
        let base = m.load(as: mach_msg_base_t.self)
        XCTAssertEqual(base.body.msgh_descriptor_count, 4)
        let ids = (0..<Int(base.body.msgh_descriptor_count)).map { i -> UInt32 in
            let at = MemoryLayout<mach_msg_base_t>.size + i * MemoryLayout<mach_msg_port_descriptor_t>.size
            let right = m.loadUnaligned(fromByteOffset: at, as: mach_msg_port_descriptor_t.self)
            return IOSurfaceLookupFromMachPort(right.name).map(IOSurfaceGetID) ?? 0
        }
        XCTAssertEqual(ids, frames.ids)
        XCTAssertNil(frames.clear(tries: 1), "held for as long as the rights are on their way")
        mach_msg_destroy(head)
        XCTAssertEqual(frames.clear()?.seq, 1)
        XCTAssertNil(SharedFrames.given(to: "nbe.test.nobody"), "with nobody there, no pictures")
    }

    func testWhatIsChosenIsCalledByItsAppAndItsWindow() {
        XCTAssertEqual(Chosen.title(app: "Keynote", window: "Budget"), "Keynote: Budget")
        XCTAssertEqual(Chosen.title(app: "Music", window: "Music"), "Music")
        XCTAssertEqual(Chosen.title(app: "Music", window: ""), "Music")
        XCTAssertEqual(Chosen.title(app: nil, window: "Budget"), "Budget")
        XCTAssertEqual(Chosen.title(app: nil, window: nil), "A window")
    }

    func testAnAppIsSentWhileItPlays() {
        let sent = PageHandTests.Said()
        let ear = ChosenSound(send: { sent.add($0) })
        XCTAssertFalse(ear.plays)
        ear.hears([0, 0], rate: 48_000)
        XCTAssertFalse(ear.plays)
        ear.hears([0.5, -0.5], rate: 48_000)
        XCTAssertTrue(ear.plays)
        XCTAssertEqual(sent.sounds, [.sound(rate: 48_000, samples: [0.5, -0.5])], "silence before it plays is not sent")
    }
}

/// A real page in a real parked window, driven through the control window as
/// the operator's hand does it. Needs a screen.
@available(macOS 14.4, *)
@MainActor
final class PageHandTests: XCTestCase {
    private var host: PageHost!
    private var frames: SharedFrames!
    private var siteKey: URL!
    private let said = Said()

    final class Said: @unchecked Sendable {
        private let lock = NSLock()
        private var lines: [PageSays] = []
        func add(_ s: PageSays) { lock.lock(); lines.append(s); lock.unlock() }
        var alive: Int { lock.lock(); defer { lock.unlock() }; return lines.filter { $0 == .alive }.count }
        var sounds: [PageSays] { lock.lock(); defer { lock.unlock() }; return lines.filter { if case .sound = $0 { true } else { false } } }
        var slot: Int? { lock.lock(); defer { lock.unlock() }; return lines.compactMap { if case let .frame(slot, _) = $0 { slot } else { nil } }.last }
        var frames: Int { lock.lock(); defer { lock.unlock() }; return lines.filter { if case .frame = $0 { true } else { false } }.count }
        var report: PageReport? {
            lock.lock()
            defer { lock.unlock() }
            return lines.compactMap { if case let .page(r) = $0 { r } else { nil } }.last
        }
    }

    override func setUp() async throws {
        try XCTSkipIf(NSScreen.screens.isEmpty, "no screen")
        _ = NSApplication.shared
        siteKey = FileManager.default.temporaryDirectory.appending(path: "nbe-page-\(UUID().uuidString)/page.key")
        frames = try XCTUnwrap(SharedFrames.given(to: nil))
        host = PageHost(rate: 30, frames: frames, siteKey: PageKey(file: siteKey), say: { [said] in said.add($0) })
        host.start()
    }

    override func tearDown() async throws {
        host?.controls.window.orderOut(nil)
        host?.parked.orderOut(nil)
        host = nil
        try? FileManager.default.removeItem(at: siteKey.deletingLastPathComponent())
    }

    private func js(_ s: String) async -> Any? { try? await host.web.evaluateJavaScript(s) }

    private func until(_ what: String, _ seconds: Double = 8, _ met: () async -> Bool) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if await met() { return }
            try? await Task.sleep(for: .milliseconds(30))
        }
        XCTFail("waited \(seconds) s for: \(what)")
    }

    private func show(_ html: String) async {
        host.web.loadHTMLString(html, baseURL: URL(string: "https://example.com/"))
        await until("the page") { await js("document.readyState === 'complete' && !!document.getElementById('here')") as? Bool == true }
    }

    /// An event in the control window at a page place (in page pixels from the top left).
    private func event(_ type: NSEvent.EventType, _ x: Double, _ y: Double) -> NSEvent {
        let v = host.controls.picture
        let r = PagePoint.picture(in: v.bounds.size, page: v.pageSize)!
        let inView = NSPoint(x: r.minX + x / 1920 * r.width, y: r.minY + (1080 - y) / 1080 * r.height)
        return NSEvent.mouseEvent(with: type, location: v.convert(inView, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                  windowNumber: host.controls.window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
    }

    private func key(_ c: String) {
        for t in [NSEvent.EventType.keyDown, .keyUp] {
            let e = NSEvent.keyEvent(with: t, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: host.controls.window.windowNumber,
                                     context: nil, characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: 0)!
            if t == .keyDown { host.controls.picture.keyDown(with: e) } else { host.controls.picture.keyUp(with: e) }
        }
    }

    func testAClickAKeyAndAScrollInTheWindowHappenOnThePage() async throws {
        host.order(.controls(true))
        XCTAssertEqual(said.report?.controls, true)
        await show("""
        <body id=here style="margin:0;height:5000px;zoom:1"><button style="position:absolute;left:400px;top:200px;width:200px;height:100px" onclick="window.pressed=(window.pressed||0)+1">x</button>
        <input id=i style="position:absolute;left:400px;top:400px;width:300px;height:60px"></body>
        """)
        // The page is drawn at one and a half times its size: its (500, 250) is the picture's (750, 375).
        let v = host.controls.picture
        v.mouseDown(with: event(.leftMouseDown, 750, 375))
        v.mouseUp(with: event(.leftMouseUp, 750, 375))
        await until("the button pressed once") { await js("window.pressed") as? Int == 1 }
        v.mouseDown(with: event(.leftMouseDown, 750, 645))
        v.mouseUp(with: event(.leftMouseUp, 750, 645))
        await until("the field in hand") { await js("document.activeElement.id") as? String == "i" }
        for c in ["n", "b", "e"] { key(c) }
        await until("the typing") { await js("document.getElementById('i').value") as? String == "nbe" }
        let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -300, wheel2: 0, wheel3: 0).flatMap(NSEvent.init(cgEvent:)))
        // Turned as a hand turns it, again and again: one turn alone went
        // unanswered once in about a hundred runs (2026-12-21, cause not
        // found). A page that does not answer the wheel at all still fails.
        var turns = 0
        await until("the page moved down") {
            if turns % 10 == 0 { host.wheel(wheel, at: CGPoint(x: 960, y: 540)) }
            turns += 1
            return (await js("scrollY") as? Double ?? 0) > 100
        }
        if turns > 10 { print("the page answered the wheel after \(turns / 10 + 1) turns") }
        XCTAssertEqual(host.controls.windowShouldClose(host.controls.window), false)
        XCTAssertFalse(host.controls.window.isVisible, "closing puts the window away")
        XCTAssertEqual(said.report?.controls, false)
        let y = await js("scrollY") as? Double ?? 0
        XCTAssertGreaterThan(y, 100, "and leaves the page as it is")
    }

    func testThePageIsCapturedWhileParkedAndFillsWithItsBiggestClip() async throws {
        await show("""
        <body id=here style="margin:0"><video id=small width=100 height=60></video>
        <div style="transform:translateX(5px);overflow:hidden;width:300px;height:200px"><video id=big width=640 height=360 style="border:3px solid red"></video></div>
        <div id=t>0</div><script>let n=0;(function f(){t.textContent=++n;requestAnimationFrame(f)})()</script></body>
        """)
        XCTAssertTrue(NSScreen.screens.allSatisfy { !$0.frame.intersects(host.parked.frame) }, "the page's own window is on no screen")
        let before = said.frames
        await until("ten pictures of a moving page") { said.frames > before + 10 }
        host.order(.fill(true))
        await until("the fill") { said.report?.filled == true }
        let box = await js("(()=>{const r=big.getBoundingClientRect();return [r.x,r.y,r.width/innerWidth,r.height/innerHeight].map(Math.round).join()})()") as? String
        XCTAssertEqual(box, "0,0,1,1")
        host.order(.fill(false))
        await until("the page back") { said.report?.filled == false }
        let style = await js("big.getAttribute('style') + '|' + big.getAttribute('popover')") as? String
        XCTAssertEqual(style, "border:3px solid red|null", "the page is left as it was")
    }

    /// The newest picture's colour at a place: blue, green, red, and how much of it is there.
    private func colour(_ x: Int, _ y: Int) -> [UInt8] {
        guard let slot = said.slot, let s = IOSurfaceLookup(frames.ids[slot]) else { return [] }
        IOSurfaceLock(s, .readOnly, nil)
        defer { IOSurfaceUnlock(s, .readOnly, nil) }
        let at = IOSurfaceGetBaseAddress(s) + y * IOSurfaceGetBytesPerRow(s) + x * 4
        return (0..<4).map { at.load(fromByteOffset: $0, as: UInt8.self) }
    }

    /// SPEC v0.4.46 row 88. An alert box, a DJ's player, a chat: what is on
    /// the page is drawn, with its own transparency, and nothing is behind it.
    func testAPageWithoutItsBackgroundIsWhatIsOnItAlone() async throws {
        let red = "<div style='position:absolute;left:0;top:0;width:200px;height:200px;background:rgba(255,0,0,.5)'></div>"
        await until("a picture of nothing, before there is a page") { colour(960, 540) == [0, 0, 0, 0] }
        await show("<body id=here style='margin:0;background:#fff'>\(red)</body>")
        await until("the page on its own white") { colour(960, 540) == [255, 255, 255, 255] }
        XCTAssertEqual(host.web.pageZoom, PageZoom.start)

        host.order(.seeThrough(true))
        XCTAssertEqual(said.report?.seeThrough, true)
        await until("nothing where the page has nothing") { colour(960, 540) == [0, 0, 0, 0] }
        let half = colour(50, 50)
        XCTAssertEqual(half[3], 128, accuracy: 1, "half of the red is there")
        XCTAssertEqual(half[2], half[3], accuracy: 1, "macOS has the transparency in the colour")
        XCTAssertEqual(host.web.pageZoom, 1, "at the picture's own size")

        // The next page has no colour of its own; the sheet a browser lays under it does not come back.
        await show("<html style='color-scheme:light dark'><body id=here style='margin:0'><p>\(red)</p></body></html>")
        await until("the next page is so too") { colour(960, 540) == [0, 0, 0, 0] && colour(50, 50)[3] > 100 }
        host.order(.seeThrough(false))
        await until("its sheet is back") { colour(960, 540)[3] == 255 }
        XCTAssertEqual(said.report?.seeThrough, false)
        XCTAssertEqual(host.web.pageZoom, PageZoom.start)
    }

    /// A site may make a key and keep it (apnews.com does at once). WebKit
    /// would ask this Mac's keychain, which asks the operator, unseen, and the
    /// page stops there. It asks the helper instead, which keeps one key.
    func testASitesKeyNeverAsksTheKeychain() async throws {
        await show("<p id=here>a site with a key</p>")
        XCTAssertFalse(FileManager.default.fileExists(atPath: siteKey.path), "no key until a site needs one")
        let kept = """
        const k = await crypto.subtle.generateKey({name: 'AES-GCM', length: 128}, false, ['encrypt']);
        const got = new Promise(done => { window.onmessage = e => done(e.data); });
        window.postMessage(k, '*');
        return (await got) instanceof CryptoKey;
        """
        let answer = try await host.web.callAsyncJavaScript(kept, contentWorld: .page)
        XCTAssertEqual(answer as? Bool, true, "the page has its key back")
        let key = try Data(contentsOf: siteKey)
        XCTAssertEqual(key.count, 16)
        XCTAssertEqual(try FileManager.default.attributesOfItem(atPath: siteKey.path)[.posixPermissions] as? Int, 0o600, "for this user only")
        XCTAssertEqual(PageKey(file: siteKey).key, key, "the next page has the same key")
        // Either road is enough on this macOS; which one WebKit takes is its own.
        XCTAssertEqual(host.webCryptoMasterKey(for: host.web) as Data, key, "asked of the page")
        let store = host.web.configuration.websiteDataStore
        XCTAssertTrue(store.perform(NSSelectorFromString("_delegate"))?.takeUnretainedValue() is PageKey, "asked of the sites' store")
    }

    /// A page is ready when it can be seen, not when its last script or
    /// advertisement is in: a front page takes many seconds, or never finishes.
    func testAPageThatNeverFinishesLoadingIsReady() async throws {
        // A server that takes the question and never answers it.
        let mute = try NWListener(using: .tcp, on: .any)
        mute.newConnectionHandler = { $0.start(queue: .main) }
        mute.start(queue: .main)
        defer { mute.cancel() }
        await until("the mute server") { (mute.port?.rawValue ?? 0) != 0 }
        let ad = "http://127.0.0.1:\(mute.port!.rawValue)/ad.png"
        host.web.loadHTMLString("<title>Late edition</title><p id=here>news</p><img src='\(ad)'>", baseURL: URL(string: "http://127.0.0.1/"))
        await until("it is ready") { said.report?.title == "Late edition" && said.report?.loading == false }
        XCTAssertTrue(host.web.isLoading, "the advertisement is still on its way")
        // A script the page waits for, as a news site's do: there is something
        // to see long before the document is in.
        let story = String(repeating: "The council met this evening. ", count: 40)
        host.web.loadHTMLString("<title>Front page</title><p id=here>\(story)</p><script src='\(ad)'></script><p>the rest</p>", baseURL: URL(string: "http://127.0.0.1/"))
        await until("it can be seen") { said.report?.title == "Front page" && said.report?.loading == false }
        let state = try? await host.web.evaluateJavaScript("document.readyState") as? String
        XCTAssertEqual(state, "loading", "its document is not in")
        // The next address, which does not answer: its news is not the last page's.
        host.order(.open(URL(string: "http://127.0.0.1:\(mute.port!.rawValue)/next")!))
        await until("it is loading") { said.report?.loading == true && said.report?.url.hasSuffix("/next") == true }
        XCTAssertEqual(said.report?.title, "", "not the title of the page before")
    }

    /// "Alive" comes from the thread the page and its orders run on: stopped,
    /// that thread says nothing, and the render node replaces the helper.
    func testAStoppedPageDoesNotSayItRuns() async {
        await until("it says it runs") { said.alive > 0 }
        let before = said.alive
        Thread.sleep(forTimeInterval: 1.6)
        XCTAssertLessThanOrEqual(said.alive - before, 1, "nothing while its thread was stopped")
        await until("it runs again") { said.alive > before }
        // A menu held open, or a window being dragged, is not a stop.
        let menu = said.alive, end = Date().addingTimeInterval(1.3)
        while Date() < end { _ = RunLoop.main.run(mode: .eventTracking, before: end) }
        XCTAssertGreaterThan(said.alive, menu, "it runs with a menu open")
    }

    func testFillWithNoClipSaysSo() async {
        await show("<body id=here>words</body>")
        host.order(.fill(true))
        await until("the words") { said.report?.error == "There is no clip on this page to fill with." }
        XCTAssertEqual(said.report?.filled, false)
    }

    func testAPageCannotOpenThisMacsFilesOrStopTheShowWithAQuestion() async {
        await show("<body id=here><script>window.asked=confirm('sure?');alert('hi');window.after=true</script><a id=f href='file:///etc/hosts'>f</a></body>")
        await until("the page ran past its questions") { await js("window.after === true && window.asked === false") as? Bool == true }
        _ = await js("f.click()")
        try? await Task.sleep(for: .milliseconds(400))
        XCTAssertEqual(host.web.url?.scheme, "https")
    }
}
