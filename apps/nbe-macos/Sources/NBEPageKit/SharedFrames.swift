import CoreVideo
import Foundation
import IOSurface

/// The surfaces the page's pictures are handed over in: made here, opened by
/// the render node by their ids, and written in turn. One allocation each,
/// seen by both processes; nothing is sent but the slot's number.
final class SharedFrames: @unchecked Sendable {
    static let count = 4
    let width: Int
    let height: Int
    private let surfaces: [IOSurfaceRef]
    private var turn = SurfaceTurn(count: SharedFrames.count)
    private(set) var seq: UInt64 = 0

    var ids: [UInt32] { surfaces.map(IOSurfaceGetID) }

    init?(width: Int, height: Int) {
        self.width = width
        self.height = height
        // `IOSurfaceIsGlobal` is what lets another process open a surface by
        // its id. Apple marks it deprecated in favour of passing a Mach port,
        // which needs a service both sides register; a parent and its child on
        // one Mac share pictures that are going on air anyway.
        let what: [CFString: Any] = [
            kIOSurfaceWidth: width,
            kIOSurfaceHeight: height,
            kIOSurfaceBytesPerElement: 4,
            kIOSurfaceBytesPerRow: IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, width * 4),
            kIOSurfacePixelFormat: kCVPixelFormatType_32BGRA,
            "IOSurfaceIsGlobal" as CFString: true,
        ]
        var made: [IOSurfaceRef] = []
        for _ in 0..<SharedFrames.count {
            guard let s = IOSurfaceCreate(what as CFDictionary) else { return nil }
            made.append(s)
        }
        surfaces = made
    }

    /// Copies one captured picture into the next free surface. Called on the
    /// capture queue alone.
    func put(_ picture: CVPixelBuffer) -> (slot: Int, seq: UInt64)? {
        guard CVPixelBufferGetWidth(picture) == width, CVPixelBufferGetHeight(picture) == height,
              let slot = turn.next(inUse: { IOSurfaceIsInUse(surfaces[$0]) }) else { return nil }
        CVPixelBufferLockBaseAddress(picture, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(picture, .readOnly) }
        guard let from = CVPixelBufferGetBaseAddress(picture) else { return nil }
        let to = surfaces[slot]
        guard IOSurfaceLock(to, [], nil) == KERN_SUCCESS else { return nil }
        defer { IOSurfaceUnlock(to, [], nil) }
        let fromRow = CVPixelBufferGetBytesPerRow(picture), toRow = IOSurfaceGetBytesPerRow(to)
        let base = IOSurfaceGetBaseAddress(to)
        if fromRow == toRow {
            memcpy(base, from, toRow * height)
        } else {
            for y in 0..<height { memcpy(base + y * toRow, from + y * fromRow, width * 4) }
        }
        seq += 1
        return (slot, seq)
    }
}
