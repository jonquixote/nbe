import AVFoundation
import CoreGraphics
import ImageIO
import NBEProtocol
import UniformTypeIdentifiers
import XCTest
@testable import NBEShell

/// Files put into the running show from the Mac (v0.4.46 row 36): the show's
/// own copy, with real files and this Mac's own decoders.
final class MediaFilesTests: XCTestCase {
    private var root: URL!
    private var folder: URL!
    private let clips = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("tests/fixtures/media")

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("nbe-media-\(UUID().uuidString)")
        folder = root.appendingPathComponent("show")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() { try? FileManager.default.removeItem(at: root) }

    private var there: [String] { (try? FileManager.default.contentsOfDirectory(atPath: folder.path))?.sorted() ?? [] }

    /// Why it does not go in, with nothing left behind.
    private func refusal(_ file: URL, line: UInt = #line) async -> String {
        do {
            let name = try await MediaFiles.bring(file, into: folder)
            XCTFail("\(name) went in", line: line)
            return ""
        } catch {
            XCTAssertEqual(there, [], line: line)
            return (error as? MediaRefusal)?.words ?? "\(error)"
        }
    }

    /// A picture `w` by `h` with a red left half, written as `type` says.
    private func picture(_ name: String, _ w: Int, _ h: Int, type: UTType, orientation: Int = 1, space: CFString = CGColorSpace.sRGB) throws -> URL {
        let c = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: space)!,
                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        c.setFillColor(CGColor(colorSpace: CGColorSpace(name: space)!, components: [0, 0, 1, 1])!)
        c.fill(CGRect(x: 0, y: 0, width: w, height: h))
        c.setFillColor(CGColor(colorSpace: CGColorSpace(name: space)!, components: [0.8, 0.2, 0.2, 1])!)
        c.fill(CGRect(x: 0, y: 0, width: w / 2, height: h))
        let to = root.appendingPathComponent(name)
        let out = CGImageDestinationCreateWithURL(to as CFURL, type.identifier as CFString, 1, nil)!
        CGImageDestinationAddImage(out, c.makeImage()!, [kCGImagePropertyOrientation: orientation, kCGImageDestinationLossyCompressionQuality: 1] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(out))
        return to
    }

    /// The copy's size, and one of its pixels as the render node reads it: the
    /// bytes, with no colours applied.
    private func read(_ name: String, x: Double, y: Double) throws -> (CGSize, [Int]) {
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(folder.appendingPathComponent(name) as CFURL, nil))
        let image = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
        XCTAssertEqual(image.bitsPerComponent, 8)
        let data = try XCTUnwrap(image.dataProvider?.data as Data?)
        let at = Int(y * Double(image.height)) * image.bytesPerRow + Int(x * Double(image.width)) * image.bitsPerPixel / 8
        return (CGSize(width: image.width, height: image.height), (0..<3).map { Int(data[data.startIndex + at + $0]) })
    }

    func testWhatADropCanBe() {
        let kind = { (name: String) in MediaFiles.kind(URL(fileURLWithPath: "/x/\(name)")) }
        for v in ["a.mp4", "a.MOV", "a.m4v", "a.avi"] { XCTAssertEqual(kind(v), .video, v) }
        for p in ["a.png", "a.jpg", "a.HEIC", "a.gif", "a.webp", "a.tiff"] { XCTAssertEqual(kind(p), .picture, p) }
        for c in ["a.json", "a.CSV"] { XCTAssertEqual(kind(c), .chart, c) }
        for n in ["a.pdf", "a.mp3", "a.wav", "a.txt", "a", "a.key"] { XCTAssertNil(kind(n), n) }
        XCTAssertEqual(MediaFiles.slug("Café: über—Clip (1)"), "cafe-uber-clip-1")
        XCTAssertEqual(MediaFiles.slug("日本"), "file")
        XCTAssertEqual(MediaFiles.slug(String(repeating: "x", count: 90)).count, 48)
    }

    func testAVideoIsCopiedAsItIsOnceUnderANameTheShowTakes() async throws {
        let file = root.appendingPathComponent("Storm clip (1).MP4")
        try FileManager.default.copyItem(at: clips.appendingPathComponent("vfr.mp4"), to: file)
        let name = try await MediaFiles.bring(file, into: folder)
        XCTAssertNotNil(name.wholeMatch(of: #/storm-clip-1-[0-9a-z]+-[0-9a-z]+\.mp4/#), name)
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent(name)), try Data(contentsOf: file))
        let again = try await MediaFiles.bring(file, into: folder)
        XCTAssertEqual([again], there, "the same file is the same copy")

        // By a link or an alias, it is the file that is copied.
        let link = root.appendingPathComponent("link.mp4")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
        let linked = try await MediaFiles.bring(link, into: folder)
        XCTAssertEqual(linked, name)
        // Changed since, it is another.
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1_000)], ofItemAtPath: file.path)
        let changed = try await MediaFiles.bring(file, into: folder)
        XCTAssertNotEqual(changed, name)
        XCTAssertEqual(there.count, 2)
    }

    func testAPhonesPictureComesUprightNoLargerThanTheViewInTheShowsColours() async throws {
        // 90 degrees: what the camera wrote as its left half is at the top.
        let file = try picture("IMG_1.jpg", 4000, 3000, type: .jpeg, orientation: 6, space: CGColorSpace.displayP3)
        let name = try await MediaFiles.bring(file, into: folder)
        XCTAssertTrue(name.hasPrefix("img-1-") && name.hasSuffix(".png"), name)
        let (size, top) = try read(name, x: 0.5, y: 0.25)
        XCTAssertEqual(size, CGSize(width: 810, height: 1080))
        // P3's (204, 51, 51) is a stronger red in the show's own colours: by the
        // two spaces' own numbers, (222, 24, 41).
        for (a, b) in zip(top, [222, 24, 41]) { XCTAssertEqual(Double(a), Double(b), accuracy: 8, "\(top)") }
        XCTAssertGreaterThan(try read(name, x: 0.5, y: 0.75).1[2], 200, "and the other half is under it")
        let wide = try await MediaFiles.bring(try picture("wide.png", 5000, 1000, type: .png), into: folder)
        XCTAssertEqual(try read(wide, x: 0, y: 0).0, CGSize(width: 1920, height: 384))
        let small = try await MediaFiles.bring(try picture("small.png", 300, 200, type: .png), into: folder)
        XCTAssertEqual(try read(small, x: 0, y: 0).0, CGSize(width: 300, height: 200), "never made larger")
    }

    /// Row 70: what is in it the render node says; the show's own copy is the file.
    func testATableIsCopiedAsItIsUnlessItIsFarTooLarge() async throws {
        let large = root.appendingPathComponent("large.json")
        try Data(count: MediaFiles.mostOfAChart + 1).write(to: large)
        let why = await refusal(large)
        XCTAssertEqual(why, "large.json is too large for a chart")
        let file = root.appendingPathComponent("Rain, by year.CSV")
        try Data("year,Rain\n2000,1\n2001,2\n".utf8).write(to: file)
        let name = try await MediaFiles.bring(file, into: folder)
        XCTAssertNotNil(name.wholeMatch(of: #/rain-by-year-[0-9a-z]+-[0-9a-z]+\.csv/#), name)
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent(name)), try Data(contentsOf: file))
        XCTAssertEqual(there, [name])
    }

    func testWhatCannotGoInSaysWhyAndLeavesNothing() async throws {
        let write = { (name: String, bytes: Data) -> URL in
            let u = self.root.appendingPathComponent(name)
            try bytes.write(to: u)
            return u
        }
        let words = Data("not a video".utf8)
        var why = await refusal(try write("notes.pdf", words))
        XCTAssertEqual(why, "notes.pdf cannot be shown: drop a video, a picture or a chart")
        why = await refusal(try write("broken.mp4", words))
        XCTAssertEqual(why, "broken.mp4 is not a video this Mac can play. Save it as .mp4 or .mov")
        why = await refusal(try write("broken.png", words))
        XCTAssertEqual(why, "broken.png cannot be shown: drop a video, a picture or a chart")
        why = await refusal(try write("empty.mp4", Data()))
        XCTAssertEqual(why, "empty.mp4 cannot be read")
        why = await refusal(root.appendingPathComponent("gone.mov"))
        XCTAssertEqual(why, "gone.mov cannot be read")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("folder.mp4"), withIntermediateDirectories: true)
        why = await refusal(root.appendingPathComponent("folder.mp4"))
        XCTAssertEqual(why, "folder.mp4 cannot be read")
        do {
            _ = try await MediaFiles.bring(clips.appendingPathComponent("vfr.mp4"), into: root.appendingPathComponent("elsewhere"))
            XCTFail("went in")
        } catch { XCTAssertEqual((error as? MediaRefusal)?.words, "Files go in on the Mac that runs the show") }
    }

    func testAVideoThisMacHasNoHardwareForIsMadeTheViewsSizeFirst() async throws {
        let large = clips.appendingPathComponent("phone_sideways_4k_vfr.mp4")
        let small = clips.appendingPathComponent("phone_sideways_720_vfr.mp4")
        let ordinary = try await MediaFiles.plan(small)
        XCTAssertEqual(ordinary, .asIs, "small enough for any Mac")
        let track = try await AVURLAsset(url: large).loadTracks(withMediaType: .video)[0]
        let format = try await track.load(.formatDescriptions)[0]
        let plan = try await MediaFiles.plan(large)
        XCTAssertEqual(plan, MediaFiles.inHardware(format) ? .asIs : .lighter)

        // Made lighter, whatever this Mac has: as long, upright, and no larger.
        final class Heard: @unchecked Sendable { var parts: [Double] = [] }
        let heard = Heard()
        let to = root.appendingPathComponent("lighter.mp4")
        try await MediaFiles.export(large, to: to, as: .lighter, room: { _ in }, slow: { heard.parts.append($0) })
        let made = AVURLAsset(url: to)
        let picture = try await made.loadTracks(withMediaType: .video)[0]
        let (size, turn) = try await picture.load(.naturalSize, .preferredTransform)
        let upright = size.applying(turn)
        XCTAssertLessThanOrEqual(max(abs(upright.width), abs(upright.height)), 1920)
        XCTAssertGreaterThan(abs(upright.height), abs(upright.width), "a phone held upright")
        let (was, now) = (try await AVURLAsset(url: large).load(.duration).seconds, try await made.load(.duration).seconds)
        XCTAssertEqual(was, now, accuracy: 0.1)
        XCTAssertFalse(heard.parts.isEmpty)
    }

    /// Row 87: glass made smaller is glass.
    func testWhatIsSeenThroughStaysSoWhenItIsMadeLighter() async throws {
        let phone = clips.appendingPathComponent("phone_sideways_720_vfr.mp4")
        func through(_ file: URL) async throws -> Bool {
            let track = try await AVURLAsset(url: file).loadTracks(withMediaType: .video)[0]
            return MediaFiles.seenThrough(try await track.load(.formatDescriptions)[0])
        }
        let opaque = try await through(phone)
        XCTAssertFalse(opaque)
        for name in ["half_straight.mov", "half_premultiplied.mov"] {
            let glass = clips.appendingPathComponent(name)
            let was = try await through(glass)
            XCTAssertTrue(was, name)
            let can = await AVAssetExportSession.compatibility(ofExportPreset: AVAssetExportPresetHEVC1920x1080WithAlpha, with: AVURLAsset(url: glass), outputFileType: .mov)
            try XCTSkipUnless(can, "this Mac cannot write a see-through video")
            let to = root.appendingPathComponent("lighter-\(name)")
            try await MediaFiles.export(glass, to: to, as: .lighterGlass, room: { _ in }, slow: { _ in })
            let now = try await through(to)
            XCTAssertTrue(now, name)
        }
    }

    /// What has to be written anew is written once, whoever drops it again.
    func testAVideoThatIsMadeOverIsMadeOnceAndNothingIsLeftOfTheMaking() async throws {
        // The same film in a wrapping of another name: the show wants its own.
        let film = root.appendingPathComponent("film.3gp")
        try FileManager.default.copyItem(at: clips.appendingPathComponent("phone_sideways_4k_vfr.mp4"), to: film)
        let plan = try await MediaFiles.plan(film)
        XCTAssertNotEqual(plan, .asIs)
        // Two hands at once: both make it, one is first, and both are right.
        async let one = MediaFiles.bring(film, into: folder)
        async let two = MediaFiles.bring(film, into: folder)
        let (a, b) = try await (one, two)
        XCTAssertEqual(a, b)
        XCTAssertEqual(there, [a], "nothing half made is left")
        // Once more, where nothing can be written: it is there already.
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: folder.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder.path) }
        let again = try await MediaFiles.bring(film, into: folder)
        XCTAssertEqual(again, a)
    }

    func testACopyThatIsStoppedLeavesNothing() async throws {
        let large = clips.appendingPathComponent("phone_sideways_4k_vfr.mp4")
        let to = root.appendingPathComponent("stopped.mp4")
        let work = Task { try await MediaFiles.export(large, to: to, as: .lighter, room: { _ in }, slow: { _ in }) }
        work.cancel()
        do {
            try await work.value
            XCTFail("it went on")
        } catch { XCTAssertTrue(error is CancellationError, "\(error)") }
        do {
            try await MediaFiles.export(large, to: to, as: .lighter, room: { _ in throw MediaRefusal(words: "no room") }, slow: { _ in })
            XCTFail("it went on")
        } catch { XCTAssertEqual((error as? MediaRefusal)?.words, "no room") }
    }
}
