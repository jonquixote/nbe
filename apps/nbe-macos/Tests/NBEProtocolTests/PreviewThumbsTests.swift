import CoreGraphics
import Foundation
import Network
import XCTest

@testable import NBEClient
@testable import NBEShell

/// The board's Preview picture (GUI PR 6): the engine's thumbnail stream
/// (`thumbs.rs`) parsed, drawn, and read live from a loopback port.
final class PreviewThumbsTests: XCTestCase {
    private func header(w: UInt32, h: UInt32, seq: UInt64, frame: UInt64, magic: String = "NBEPVW01") -> Data {
        var d = Data(magic.utf8)
        withUnsafeBytes(of: w.littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: h.littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: seq.littleEndian) { d.append(contentsOf: $0) }
        withUnsafeBytes(of: frame.littleEndian) { d.append(contentsOf: $0) }
        return d
    }

    func testTheHeaderParsesAsTheEngineWritesIt() {
        let h = ThumbHeader.parse(header(w: 960, h: 540, seq: 7, frame: 42))
        XCTAssertEqual(h, ThumbHeader(width: 960, height: 540, seq: 7, masterFrame: 42))
        XCTAssertEqual(h?.pixelBytes, 960 * 540 * 4)
        XCTAssertNil(ThumbHeader.parse(header(w: 960, h: 540, seq: 1, frame: 1, magic: "NBEPVW02")), "wrong magic")
        XCTAssertNil(ThumbHeader.parse(header(w: 960, h: 540, seq: 1, frame: 1).dropLast()), "short")
        XCTAssertNil(ThumbHeader.parse(header(w: 0, h: 540, seq: 1, frame: 1)), "no width")
        XCTAssertNil(ThumbHeader.parse(header(w: 100_000, h: 540, seq: 1, frame: 1)), "no Preview is that wide")
    }

    func testThePortComesFromTheEnvironmentOrIsOff() {
        XCTAssertEqual(PreviewThumbsClient.port(fromEnvironment: "18960"), 18960)
        XCTAssertNil(PreviewThumbsClient.port(fromEnvironment: nil))
        XCTAssertNil(PreviewThumbsClient.port(fromEnvironment: "0"))
        XCTAssertNil(PreviewThumbsClient.port(fromEnvironment: "on"))
        XCTAssertTrue(PreviewPicture.offText(port: nil, status: nil).contains("NBE_PREVIEW_THUMBS"))
        XCTAssertTrue(PreviewPicture.offText(port: 18960, status: .waiting("x")).contains("waiting"))
    }

    /// A 2x1 frame, red then green, draws as those two pixels.
    func testAFrameBecomesTheImageOfItsPixels() throws {
        let rgba = Data([255, 0, 0, 255, 0, 255, 0, 255])
        let frame = ThumbFrame(header: ThumbHeader(width: 2, height: 1, seq: 1, masterFrame: 0), rgba: rgba)
        let image = try XCTUnwrap(PreviewPicture.image(frame))
        XCTAssertEqual(image.width, 2)
        XCTAssertEqual(image.height, 1)
        var out = [UInt8](repeating: 0, count: 8)
        let ctx = try XCTUnwrap(CGContext(
            data: &out, width: 2, height: 1, bitsPerComponent: 8, bytesPerRow: 8,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: 2, height: 1))
        XCTAssertEqual(Array(out[0..<3]), [255, 0, 0])
        XCTAssertEqual(Array(out[4..<7]), [0, 255, 0])
        XCTAssertNil(PreviewPicture.image(ThumbFrame(header: frame.header, rgba: rgba.dropLast())), "short pixels: no image")
    }

    /// Live: a loopback listener sends two frames the engine's way; the
    /// client receives both, in order, whole.
    func testTheClientReadsFramesFromALoopbackPort() throws {
        let listener = try NWListener(using: .tcp, on: .any)
        let pixels = Data((0..<(4 * 3 * 4)).map { UInt8($0) })
        listener.newConnectionHandler = { [header] conn in
            conn.start(queue: .global())
            var payload = Data()
            payload.append(header(4, 3, 1, 60)); payload.append(pixels)
            payload.append(header(4, 3, 2, 66)); payload.append(pixels)
            conn.send(content: payload, completion: .idempotent)
        }
        let ready = expectation(description: "listening")
        listener.stateUpdateHandler = { if case .ready = $0 { ready.fulfill() } }
        listener.start(queue: .global())
        wait(for: [ready], timeout: 5)
        let port = try XCTUnwrap(listener.port?.rawValue)
        let got = expectation(description: "two frames")
        got.expectedFulfillmentCount = 2
        let lock = NSLock()
        var frames: [ThumbFrame] = []
        let client = try XCTUnwrap(PreviewThumbsClient(port: port, onFrame: { f in
            lock.lock(); frames.append(f); lock.unlock()
            got.fulfill()
        }))
        client.start()
        wait(for: [got], timeout: 10)
        client.stop()
        listener.cancel()
        lock.lock(); defer { lock.unlock() }
        XCTAssertEqual(frames.map(\.header.seq), [1, 2])
        XCTAssertEqual(frames.map(\.header.masterFrame), [60, 66])
        XCTAssertEqual(frames.first?.rgba, pixels)
    }

    /// Double-start (hardening N7): a second `start()` must not open a
    /// second connection. Nothing listens on the port, so each attempt
    /// reports `.connecting` at once and then waits out its 1 s retry —
    /// inside 0.5 s, one loop has connected once, two loops twice.
    func testASecondStartDoesNotOpenASecondConnection() throws {
        // A port nothing listens on: bind, learn the port, release it.
        let params = NWParameters.tcp
        params.requiredLocalEndpoint = NWEndpoint.hostPort(host: "127.0.0.1", port: .any)
        let probe = try NWListener(using: params)
        probe.newConnectionHandler = { $0.cancel() }
        probe.start(queue: .global())
        var port: UInt16?
        for _ in 0..<100 {
            if let p = probe.port?.rawValue, p != 0 { port = p; break }
            Thread.sleep(forTimeInterval: 0.05)
        }
        let freePort = try XCTUnwrap(port, "the probe listener never bound a port")
        // The probe stays listening until after the assert below (cancelled
        // there): releasing the port first would let anything rebind it
        // mid-test. A listening probe accepts-and-cancels, so the client
        // still just sees an attempt that goes nowhere.

        let lock = NSLock()
        var connecting = 0
        let client = try XCTUnwrap(PreviewThumbsClient(port: freePort, onFrame: { _ in }, onStatus: { status in
            if status == .connecting {
                lock.lock(); connecting += 1; lock.unlock()
            }
        }))
        client.start()
        client.start()
        Thread.sleep(forTimeInterval: 0.5)
        client.stop()
        probe.cancel()
        lock.lock(); defer { lock.unlock() }
        XCTAssertEqual(connecting, 1, "a double start connected twice")
    }

    private func header(_ w: UInt32, _ h: UInt32, _ seq: UInt64, _ frame: UInt64) -> Data {
        header(w: w, h: h, seq: seq, frame: frame)
    }

    // MARK: - The View's feed (2026-12-19)

    /// The View's frames carry their own magic; a client of one bus never
    /// takes the other's frames for its own.
    func testEachBusParsesOnlyItsOwnMagic() {
        let view = header(w: 1920, h: 1080, seq: 3, frame: 90, magic: "NBEVIW01")
        XCTAssertEqual(ThumbHeader.parse(view, bus: .view), ThumbHeader(width: 1920, height: 1080, seq: 3, masterFrame: 90))
        XCTAssertNil(ThumbHeader.parse(view), "a Preview client refuses the View's frames")
        XCTAssertNil(ThumbHeader.parse(header(w: 960, h: 540, seq: 1, frame: 1), bus: .view), "a View client refuses the Preview's")
        XCTAssertEqual(ThumbBus.view.environmentKey, "NBE_VIEW_THUMBS")
        XCTAssertTrue(PreviewPicture.offText(port: nil, status: nil, bus: .view).contains("NBE_VIEW_THUMBS"))
        XCTAssertTrue(PreviewPicture.offText(port: 18961, status: nil, bus: .view).hasPrefix("View picture"))
    }

    /// Live: a View client reads the View's frames; pointed at a port that
    /// serves the Preview, it says so and draws nothing.
    func testAViewClientReadsTheViewAndNamesAWrongBus() throws {
        func serve(_ magic: String) throws -> (NWListener, UInt16) {
            let listener = try NWListener(using: .tcp, on: .any)
            let pixels = Data(repeating: 7, count: 2 * 2 * 4)
            listener.newConnectionHandler = { [busHeader] conn in
                conn.start(queue: .global())
                var payload = busHeader(2, 2, 1, 30, magic)
                payload.append(pixels)
                conn.send(content: payload, completion: .idempotent)
            }
            let ready = expectation(description: "listening \(magic)")
            listener.stateUpdateHandler = { if case .ready = $0 { ready.fulfill() } }
            listener.start(queue: .global())
            wait(for: [ready], timeout: 5)
            return (listener, try XCTUnwrap(listener.port?.rawValue))
        }
        let (viewListener, viewPort) = try serve("NBEVIW01")
        let got = expectation(description: "a View frame")
        let viewClient = try XCTUnwrap(PreviewThumbsClient(port: viewPort, bus: .view, onFrame: { f in
            if f.header.masterFrame == 30 { got.fulfill() }
        }))
        viewClient.start()
        wait(for: [got], timeout: 10)
        viewClient.stop()
        viewListener.cancel()

        let (previewListener, previewPort) = try serve("NBEPVW01")
        let named = expectation(description: "the wrong bus named")
        let lock = NSLock()
        var frames = 0
        let wrong = try XCTUnwrap(PreviewThumbsClient(port: previewPort, bus: .view, onFrame: { _ in
            lock.lock(); frames += 1; lock.unlock()
        }, onStatus: { status in
            if case .waiting(let why) = status, why.contains("carries the Preview, not the View") { named.fulfill() }
        }))
        wrong.start()
        wait(for: [named], timeout: 10)
        wrong.stop()
        previewListener.cancel()
        lock.lock(); defer { lock.unlock() }
        XCTAssertEqual(frames, 0, "no Preview frame is drawn as the View")
    }

    private func busHeader(_ w: UInt32, _ h: UInt32, _ seq: UInt64, _ frame: UInt64, _ magic: String) -> Data {
        header(w: w, h: h, seq: seq, frame: frame, magic: magic)
    }
}

/// Where the board's View picture comes from (2026-12-19, principle 3:
/// nothing waits for START STREAM to be visible).
final class ViewSourceTests: XCTestCase {
    private let live = ProgramMonitor.decide(streamState: "live", url: nil)
    private let idle = ProgramMonitor.decide(streamState: "idle", url: nil)

    func testTheEnginesViewWinsWheneverItsFramesArrive() {
        XCTAssertEqual(ViewSource.pick(thumbsReceiving: true, thumbsOff: nil, program: idle), .thumbnails, "no stream needed")
        XCTAssertEqual(ViewSource.pick(thumbsReceiving: true, thumbsOff: nil, program: live), .thumbnails, "the least delay, even while live")
    }

    func testWithoutItsFramesTheLiveStreamIsTheView() {
        XCTAssertEqual(
            ViewSource.pick(thumbsReceiving: false, thumbsOff: "View picture: connecting…", program: live),
            .stream(URL(string: ProgramMonitor.defaultURL)!))
    }

    func testOtherwiseTheReasonIsTheFeedsOwnWhenTheBoardHasOne() {
        XCTAssertEqual(
            ViewSource.pick(thumbsReceiving: false, thumbsOff: "View picture: connecting to 127.0.0.1:8472…", program: idle),
            .off("View picture: connecting to 127.0.0.1:8472…"), "not the stream's words: the stream is not needed")
        guard case .off(let why) = ViewSource.pick(thumbsReceiving: false, thumbsOff: nil, program: idle) else {
            return XCTFail("no picture without a feed or a stream")
        }
        XCTAssertTrue(why.contains("STREAM is off"), why)
    }
}
