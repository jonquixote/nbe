import AVFoundation
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import VideoToolbox

// A video, a picture or a chart put into the running show from the Mac (v0.4.46 rows
// 36 and 70). The board makes the show's own copy of it, in the folder the control
// plane names, and the show plays that: the file can be moved, or the disk it
// came on pulled out, and nothing on the air is touched.

/// Why a file does not go in, in plain words.
public struct MediaRefusal: Error, Equatable {
    public let words: String
}

public enum MediaFiles {
    public enum Kind: Equatable, Sendable { case video, picture, chart, sound }

    /// What of a drop can go in, by the file's type; nil for anything else.
    public static func kind(_ file: URL) -> Kind? {
        if charts.contains(file.pathExtension.lowercased()) { return .chart }
        guard let type = UTType(filenameExtension: file.pathExtension) else { return nil }
        if type.conforms(to: .image) { return .picture }
        return type.conforms(to: .movie) ? .video : nil
    }

    /// The same by the control plane's word for it.
    static func kind(_ told: String) -> Kind { told == "chart" ? .chart : told == "image" ? .picture : .video }

    /// Numbers the show draws (SPEC §7.20), and the most of them it reads.
    static let charts = ["json", "csv"]
    static let mostOfAChart = 8 << 20

    /// The sounds the show plays, by their files' endings.
    static let sounds = ["wav", "mp3", "m4a", "aif", "aiff"]

    /// What it is called on the board: the file's name without its ending.
    public static func name(_ file: URL) -> String {
        let name = file.deletingPathExtension().lastPathComponent.trimmingCharacters(in: .whitespacesAndNewlines)
        return name.isEmpty ? "File" : String(name.prefix(100))
    }

    static func noSound(_ file: URL) -> MediaRefusal {
        .init(words: "\(file.lastPathComponent) is not a sound the show can play: pick a .wav, .mp3, .m4a or .aiff")
    }

    static func cannot(_ file: URL) -> MediaRefusal {
        .init(words: "\(file.lastPathComponent) cannot be shown: drop a video, a picture or a chart")
    }

    /// The View, which nothing needs to be larger than.
    static let view = CGSize(width: 1920, height: 1080)
    /// Left free on the disk after a copy: a recording may be running.
    static let spare: Int64 = 1 << 30

    /// Put `file` in the show's `folder`; its name there. The same file again
    /// is the same copy, found and not made anew. `slow` hears how far a
    /// lighter copy has come, 0 to 1: what this Mac has no hardware for, at a
    /// size it could not keep up with, is made the View's size first.
    /// `sound`: it is one the show was opened without (v0.4.46 row 44).
    public static func bring(_ file: URL, into folder: URL, sound: Bool = false, slow: @escaping @Sendable (Double) -> Void = { _ in }) async throws -> String {
        let file = ((try? URL(resolvingAliasFileAt: file)) ?? file).resolvingSymlinksInPath()
        guard let kind = sound ? sounds.contains(file.pathExtension.lowercased()) ? .sound : nil : kind(file) else { throw sound ? noSound(file) : cannot(file) }
        var there: ObjCBool = false
        guard FileManager.default.fileExists(atPath: folder.path, isDirectory: &there), there.boolValue else {
            throw MediaRefusal(words: "Files go in on the Mac that runs the show")
        }
        guard let facts = try? file.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey, .isRegularFileKey]),
              facts.isRegularFile == true, let size = facts.fileSize, size > 0 else {
            throw MediaRefusal(words: "\(file.lastPathComponent) cannot be read")
        }
        let base = "\(slug(name(file)))-\(String(size, radix: 36))-\(String(Int64((facts.contentModificationDate ?? .distantPast).timeIntervalSince1970 * 1000).magnitude, radix: 36))"

        switch kind {
        case .picture:
            return try place("\(base).png", in: folder) { try picture(file, to: $0) }
        case .chart:
            // Whether it is one, the render node says: it is what reads it.
            guard size <= mostOfAChart else { throw MediaRefusal(words: "\(file.lastPathComponent) is too large for a chart") }
            return try place("\(base).\(file.pathExtension.lowercased())", in: folder) { try FileManager.default.copyItem(at: file, to: $0) }
        case .sound:
            try hasRoom(for: Int64(size), from: file, in: folder)
            return try place("\(base).\(file.pathExtension.lowercased())", in: folder) { try FileManager.default.copyItem(at: file, to: $0) }
        case .video:
            let plan = try await plan(file)
            let name = base + (plan == .lighter ? "-1080.mp4" : plan == .lighterGlass ? "-1080.mov" : plan == .rewrap ? ".mov" : ".\(file.pathExtension.lowercased())")
            if FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path) { return name }
            switch plan {
            case .asIs:
                try hasRoom(for: Int64(size), from: file, in: folder)
                // On the same disk this is a clone: at once, and no room taken.
                return try place(name, in: folder) { try FileManager.default.copyItem(at: file, to: $0) }
            case .rewrap, .lighter, .lighterGlass:
                let part = part(of: name, in: folder)
                defer { try? FileManager.default.removeItem(at: part) }
                try await export(file, to: part, as: plan, room: { try hasRoom(for: $0, from: nil, in: folder) }, slow: slow)
                return try settle(part, as: name, in: folder)
            }
        }
    }

    // MARK: Names and places

    /// The control plane takes letters, digits, dots and dashes, nothing else.
    static func slug(_ name: String) -> String {
        let plain = name.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: Locale(identifier: "en_US_POSIX")).lowercased()
        let words = plain.unicodeScalars.split { !(("a"..."z").contains($0) || ("0"..."9").contains($0)) }.map(String.init)
        let out = String(words.joined(separator: "-").prefix(48))
        return out.isEmpty ? "file" : out
    }

    /// While it is made it has a name the show cannot ask for.
    private static func part(of name: String, in folder: URL) -> URL {
        folder.appendingPathComponent(".\(UUID().uuidString)-\(name.suffix(8))")
    }

    private static func place(_ name: String, in folder: URL, make: (URL) throws -> Void) throws -> String {
        if FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path) { return name }
        let part = part(of: name, in: folder)
        defer { try? FileManager.default.removeItem(at: part) }
        do {
            try make(part)
        } catch let refusal as MediaRefusal {
            throw refusal
        } catch {
            throw MediaRefusal(words: "It could not be copied: \(error.localizedDescription)")
        }
        return try settle(part, as: name, in: folder)
    }

    /// Whole, it takes its name in one step; another drop of the same file may
    /// have been first, and that copy is as good.
    private static func settle(_ part: URL, as name: String, in folder: URL) throws -> String {
        let to = folder.appendingPathComponent(name)
        do {
            try FileManager.default.moveItem(at: part, to: to)
        } catch where FileManager.default.fileExists(atPath: to.path) {
            return name
        } catch {
            throw MediaRefusal(words: "It could not be copied: \(error.localizedDescription)")
        }
        return name
    }

    /// `from`: where it is copied from, for nothing on the folder's own disk.
    private static func hasRoom(for bytes: Int64, from: URL?, in folder: URL) throws {
        let keys: Set<URLResourceKey> = [.volumeIdentifierKey, .volumeAvailableCapacityKey]
        guard let disk = try? folder.resourceValues(forKeys: keys), let free = disk.volumeAvailableCapacity else { return }
        if let from = try? from?.resourceValues(forKeys: keys), let a = from.volumeIdentifier, let b = disk.volumeIdentifier, a.isEqual(b) { return }
        guard Int64(free) >= bytes + spare else { throw MediaRefusal(words: "There is not enough room on this Mac for a copy") }
    }

    // MARK: Pictures

    /// Upright, no larger than the View, in the colours the show is in.
    static func picture(_ file: URL, to: URL) throws {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
              let facts = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = facts[kCGImagePropertyPixelWidth] as? Double, let h = facts[kCGImagePropertyPixelHeight] as? Double, w > 0, h > 0
        else { throw cannot(file) }
        let turned = ((facts[kCGImagePropertyOrientation] as? Int) ?? 1) > 4
        let (wide, high) = turned ? (h, w) : (w, h)
        let fit = min(1, view.width / wide, view.height / high)
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: max(1, (max(w, h) * fit).rounded()),
        ] as CFDictionary),
            let canvas = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                                   space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw cannot(file) }
        canvas.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        guard let drawn = canvas.makeImage(),
              let out = CGImageDestinationCreateWithURL(to as CFURL, UTType.png.identifier as CFString, 1, nil) else { throw cannot(file) }
        CGImageDestinationAddImage(out, drawn, nil)
        guard CGImageDestinationFinalize(out) else { throw MediaRefusal(words: "The copy could not be written") }
    }

    /// A picture small, for a key of the board; nil for what cannot be read.
    public static func small(_ file: URL, pixels: Int) -> CGImage? {
        CGImageSourceCreateWithURL(file as CFURL, nil).flatMap {
            CGImageSourceCreateThumbnailAtIndex($0, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: pixels,
            ] as CFDictionary)
        }
    }

    // MARK: Videos

    /// A video small, a second in: many begin with black.
    public static func small(video file: URL, pixels: Double) async -> CGImage? {
        let asset = AVURLAsset(url: file)
        guard let length = try? await asset.load(.duration) else { return nil }
        let pictures = AVAssetImageGenerator(asset: asset)
        pictures.appliesPreferredTrackTransform = true
        pictures.maximumSize = CGSize(width: pixels, height: pixels)
        let at = CMTime(seconds: min(1, length.seconds / 2), preferredTimescale: 600)
        return try? await pictures.image(at: at).image
    }

    /// `lighterGlass`: lighter, and as see-through as it was (v0.4.46 row 87).
    enum Plan: Equatable { case asIs, rewrap, lighter, lighterGlass }

    /// How a video goes in: as it is; in another wrapping, when only that is
    /// strange to the show; or the View's size, when this Mac would have to
    /// decode a larger one without its video hardware.
    static func plan(_ file: URL) async throws -> Plan {
        let asset = AVURLAsset(url: file)
        guard let (playable, locked) = try? await asset.load(.isPlayable, .hasProtectedContent), playable,
              let track = try? await asset.loadTracks(withMediaType: .video).first,
              let (size, formats) = try? await track.load(.naturalSize, .formatDescriptions), let format = formats.first
        else { throw MediaRefusal(words: "\(file.lastPathComponent) is not a video this Mac can play. Save it as .mp4 or .mov") }
        guard !locked else { throw MediaRefusal(words: "\(file.lastPathComponent) is copy-protected, and cannot be shown") }
        if max(size.width, size.height) > view.width || min(size.width, size.height) > view.height, !inHardware(format) { return seenThrough(format) ? .lighterGlass : .lighter }
        return ["mp4", "mov", "m4v"].contains(file.pathExtension.lowercased()) ? .asIs : .rewrap
    }

    static func seenThrough(_ format: CMFormatDescription) -> Bool {
        CMFormatDescriptionGetExtension(format, extensionKey: kCMFormatDescriptionExtension_ContainsAlphaChannel) as? Bool ?? false
    }

    /// Whether this Mac's video hardware takes it: asked by opening one.
    static func inHardware(_ format: CMFormatDescription) -> Bool {
        var session: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(
            allocator: nil, formatDescription: format,
            decoderSpecification: [kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: true] as CFDictionary,
            imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &session)
        if let session { VTDecompressionSessionInvalidate(session) }
        return status == noErr
    }

    static func export(_ file: URL, to: URL, as plan: Plan, room: (Int64) throws -> Void,
                               slow: @escaping @Sendable (Double) -> Void) async throws {
        let preset = switch plan {
        case .asIs, .rewrap: AVAssetExportPresetPassthrough
        case .lighter: AVAssetExportPreset1920x1080
        case .lighterGlass: AVAssetExportPresetHEVC1920x1080WithAlpha
        }
        guard let session = AVAssetExportSession(asset: AVURLAsset(url: file), presetName: preset) else { throw cannot(file) }
        session.outputURL = to
        session.outputFileType = plan == .lighter ? .mp4 : .mov
        if let bytes = try? await session.estimatedOutputFileLengthInBytes { try room(bytes) }
        let exporting = Exporting(session: session)
        let watch = Task {
            while !Task.isCancelled {
                slow(exporting.part)
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
        defer { watch.cancel() }
        await withTaskCancellationHandler { await exporting.run() } onCancel: { exporting.stop() }
        try Task.checkCancellation()
        guard session.status == .completed else {
            throw MediaRefusal(words: "\(file.lastPathComponent) could not be made ready: \(session.error?.localizedDescription ?? "it stopped")")
        }
    }

    /// The session, shared with what watches it and what stops it. One that is
    /// stopped before it starts must not start: AVFoundation raises then.
    private final class Exporting: @unchecked Sendable {
        private let session: AVAssetExportSession
        private let lock = NSLock()
        private var started = false
        private var stopped = false

        init(session: AVAssetExportSession) { self.session = session }

        var part: Double { Double(session.progress) }

        func run() async {
            await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
                lock.withLock {
                    guard !stopped else { return done.resume() }
                    started = true
                    session.exportAsynchronously { done.resume() }
                }
            }
        }

        func stop() {
            lock.withLock {
                stopped = true
                if started { session.cancelExport() }
            }
        }
    }
}

/// The show's pictures small, each read once for as long as its file is the same.
public actor SmallPictures {
    private static let shared = SmallPictures()
    private var read: [String: (changed: Date?, image: CGImage?)] = [:]

    public static func of(_ path: String) async -> CGImage? { await shared.of(path) }
    /// Of a video, what it looks like once it has begun.
    public static func of(video path: String) async -> CGImage? { await shared.of(video: path) }

    private static func changed(_ path: String) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: path))?[.modificationDate] as? Date
    }

    private func of(_ path: String) -> CGImage? {
        let changed = Self.changed(path)
        if let had = read[path], had.changed == changed { return had.image }
        let image = changed == nil ? nil : MediaFiles.small(URL(fileURLWithPath: path), pixels: 256)
        read[path] = (changed, image)
        return image
    }

    private func of(video path: String) async -> CGImage? {
        let changed = Self.changed(path)
        if let had = read[path], had.changed == changed { return had.image }
        let image = changed == nil ? nil : await MediaFiles.small(video: URL(fileURLWithPath: path), pixels: 256)
        read[path] = (changed, image)
        return image
    }
}
