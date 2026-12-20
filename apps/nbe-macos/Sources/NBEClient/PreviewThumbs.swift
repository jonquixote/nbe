import Foundation
import Network

/// The engine's Preview thumbnails for the board (GUI PR 6; the engine side
/// is `crates/nbe-engine/src/thumbs.rs`, behind `NBE_PREVIEW_THUMBS`). A
/// loopback-only TCP stream: per frame a 32-byte little-endian header
/// (magic `NBEPVW01`, width u32, height u32, sequence u64, master frame u64),
/// then width x height x 4 bytes of RGBA, rows top to bottom.
///
/// The View too (2026-12-19, `NBE_VIEW_THUMBS`): the same stream on its own
/// port under its own magic, `NBEVIW01`, so the board's View is visible with
/// no stream running, and one bus is never drawn as the other.
public enum ThumbBus: String, Sendable, CaseIterable {
    case preview, view

    public var magic: [UInt8] {
        switch self {
        case .preview: Array("NBEPVW01".utf8)
        case .view: Array("NBEVIW01".utf8)
        }
    }

    /// The variable naming its port.
    public var environmentKey: String {
        switch self {
        case .preview: "NBE_PREVIEW_THUMBS"
        case .view: "NBE_VIEW_THUMBS"
        }
    }

    public var title: String {
        switch self {
        case .preview: "Preview"
        case .view: "View"
        }
    }
}

public struct ThumbHeader: Equatable, Sendable {
    public static let length = 32
    public static let magic = ThumbBus.preview.magic

    public let width: Int
    public let height: Int
    public let seq: UInt64
    public let masterFrame: UInt64

    public var pixelBytes: Int { width * height * 4 }

    /// Nil for anything that is not a header of `bus`: wrong length, another
    /// bus's magic or none, or a size no bus has (each side 1 to 4096).
    public static func parse(_ data: Data, bus: ThumbBus = .preview) -> ThumbHeader? {
        guard data.count == length else { return nil }
        let b = [UInt8](data)
        guard Array(b[0..<8]) == bus.magic else { return nil }
        func u32(_ o: Int) -> Int { Int(b[o]) | Int(b[o + 1]) << 8 | Int(b[o + 2]) << 16 | Int(b[o + 3]) << 24 }
        func u64(_ o: Int) -> UInt64 { (0..<8).reduce(UInt64(0)) { $0 | UInt64(b[o + $1]) << (8 * $1) } }
        let w = u32(8), h = u32(12)
        guard (1...4096).contains(w), (1...4096).contains(h) else { return nil }
        return ThumbHeader(width: w, height: h, seq: u64(16), masterFrame: u64(24))
    }
}

/// One frame as received.
public struct ThumbFrame: Sendable {
    public let header: ThumbHeader
    public let rgba: Data
}

/// Reads frames from the engine's thumbnail port and hands each to
/// `onFrame` (on its own queue). Reconnects every second while the engine
/// is not listening. Loopback only: any host other than 127.0.0.1 is
/// refused at construction.
public final class PreviewThumbsClient: @unchecked Sendable {
    public enum Status: Equatable, Sendable {
        case connecting
        case receiving
        case waiting(String)
    }

    private let port: NWEndpoint.Port
    private let queue = DispatchQueue(label: "nbe.preview-thumbs")
    private var connection: NWConnection?
    private var stopped = false
    /// Queue-confined: a connection attempt is already live. Without it a
    /// second `start()` opens a second connection over the first
    /// (hardening N7, the ArmedPoller double-start shape).
    private var started = false
    private let onFrame: @Sendable (ThumbFrame) -> Void
    private let onStatus: @Sendable (Status) -> Void
    private let bus: ThumbBus

    public init?(port: UInt16, bus: ThumbBus = .preview, onFrame: @escaping @Sendable (ThumbFrame) -> Void, onStatus: @escaping @Sendable (Status) -> Void = { _ in }) {
        guard port > 0, let p = NWEndpoint.Port(rawValue: port) else { return nil }
        self.port = p
        self.bus = bus
        self.onFrame = onFrame
        self.onStatus = onStatus
    }

    /// The port named by `NBE_PREVIEW_THUMBS`, or nil (off).
    public static func port(fromEnvironment value: String?) -> UInt16? {
        guard let v = value?.trimmingCharacters(in: .whitespaces), let p = UInt16(v), p > 0 else { return nil }
        return p
    }

    public func start() {
        queue.async {
            guard !self.started else { return }
            self.started = true
            self.connect()
        }
    }

    public func stop() {
        queue.async {
            self.stopped = true
            self.started = false
            self.connection?.cancel()
            self.connection = nil
        }
    }

    private func connect() {
        guard !stopped else { return }
        onStatus(.connecting)
        let c = NWConnection(host: "127.0.0.1", port: port, using: .tcp)
        connection = c
        c.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                self.readHeader(c)
            case .failed(let e), .waiting(let e):
                self.onStatus(.waiting("no thumbnails on 127.0.0.1:\(self.port.rawValue) (\(e.localizedDescription))"))
                self.retry(c)
            case .cancelled:
                break
            default:
                break
            }
        }
        c.start(queue: queue)
    }

    private func retry(_ c: NWConnection) {
        // One retry chain per connection: a state failure and a receive
        // error can both fire for the same connection, and `connect`
        // overwrites `connection` without cancelling its predecessor —
        // a second timer would leak a live connection (review minor).
        guard connection === c else { return }
        connection = nil
        c.cancel()
        guard !stopped else { return }
        queue.asyncAfter(deadline: .now() + 1) { [weak self] in self?.connect() }
    }

    private func readHeader(_ c: NWConnection) {
        c.receive(minimumIncompleteLength: ThumbHeader.length, maximumLength: ThumbHeader.length) { [weak self] data, _, done, error in
            guard let self else { return }
            guard error == nil, !done, let data, let header = ThumbHeader.parse(data, bus: self.bus) else {
                let prefix = data.map { Array($0.prefix(8)) }
                let other = ThumbBus.allCases.first { bus in bus != self.bus && prefix == bus.magic }
                self.onStatus(.waiting(other.map { "port \(self.port.rawValue) carries the \($0.title), not the \(self.bus.title)" }
                    ?? "the thumbnail stream ended"))
                self.retry(c)
                return
            }
            self.readPixels(c, header)
        }
    }

    private func readPixels(_ c: NWConnection, _ header: ThumbHeader) {
        c.receive(minimumIncompleteLength: header.pixelBytes, maximumLength: header.pixelBytes) { [weak self] data, _, done, error in
            guard let self else { return }
            guard error == nil, let data, data.count == header.pixelBytes else {
                self.onStatus(.waiting("the thumbnail stream ended mid-frame"))
                self.retry(c)
                return
            }
            self.onStatus(.receiving)
            self.onFrame(ThumbFrame(header: header, rgba: data))
            if done { self.retry(c) } else { self.readHeader(c) }
        }
    }
}
