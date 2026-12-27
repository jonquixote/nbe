import Bootstrap
import CoreVideo
import Foundation
import IOSurface

/// The surfaces the page's pictures are handed over in: made here, given to
/// the render node, and written in turn. One allocation each, seen by both
/// processes; after that nothing is sent but the slot's number.
public final class SharedFrames: @unchecked Sendable {
    static let count = 4
    /// The show's frame.
    static let frame = (width: 1920, height: 1080)
    let width: Int
    let height: Int
    private let surfaces: [IOSurfaceRef]
    private var turn = SurfaceTurn(count: SharedFrames.count)
    private(set) var seq: UInt64 = 0

    var ids: [UInt32] { surfaces.map(IOSurfaceGetID) }

    /// The pictures a helper sends, given to whoever waits at `place`; `nil`
    /// when they cannot be. Run by hand it has nobody to give them to.
    public static func given(to place: String?) -> SharedFrames? {
        guard let frames = SharedFrames(width: frame.width, height: frame.height) else { return nil }
        if let place, !frames.give(to: place) { return nil }
        return frames
    }

    init?(width: Int, height: Int) {
        self.width = width
        self.height = height
        let what: [CFString: Any] = [
            kIOSurfaceWidth: width,
            kIOSurfaceHeight: height,
            kIOSurfaceBytesPerElement: 4,
            kIOSurfaceBytesPerRow: IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, width * 4),
            kIOSurfacePixelFormat: kCVPixelFormatType_32BGRA,
        ]
        var made: [IOSurfaceRef] = []
        for _ in 0..<SharedFrames.count {
            guard let s = IOSurfaceCreate(what as CFDictionary) else { return nil }
            made.append(s)
        }
        surfaces = made
    }

    /// Gives the surfaces to the one process that waits for them at the Mach
    /// service `name`, and to no other: a surface any program could open by its
    /// id would show a window of this Mac to one macOS does not let see it.
    func give(to name: String) -> Bool {
        var to = mach_port_t()
        guard bootstrap_look_up(bootstrap_port, name, &to) == KERN_SUCCESS else { return false }
        defer { mach_port_deallocate(mach_task_self_, to) }
        let head = MemoryLayout<mach_msg_base_t>.size, each = MemoryLayout<mach_msg_port_descriptor_t>.size
        let size = head + each * surfaces.count
        let m = UnsafeMutableRawPointer.allocate(byteCount: size, alignment: 8)
        defer { m.deallocate() }
        memset(m, 0, size)
        let message = m.assumingMemoryBound(to: mach_msg_base_t.self)
        message.pointee.header.msgh_bits = MACH_MSGH_BITS_COMPLEX | mach_msg_bits_t(MACH_MSG_TYPE_COPY_SEND)
        message.pointee.header.msgh_size = mach_msg_size_t(size)
        message.pointee.header.msgh_remote_port = to
        message.pointee.body.msgh_descriptor_count = mach_msg_size_t(surfaces.count)
        for (i, s) in surfaces.enumerated() {
            var right = mach_msg_port_descriptor_t()
            // The right goes along and is not kept: a surface counts as in use
            // for as long as there is one.
            right.name = IOSurfaceCreateMachPort(s)
            right.disposition = mach_msg_type_name_t(MACH_MSG_TYPE_MOVE_SEND)
            right.type = mach_msg_descriptor_type_t(MACH_MSG_PORT_DESCRIPTOR)
            m.storeBytes(of: right, toByteOffset: head + i * each, as: mach_msg_port_descriptor_t.self)
        }
        let sent = mach_msg(&message.pointee.header, MACH_SEND_MSG | MACH_SEND_TIMEOUT, mach_msg_size_t(size), 0, 0, 1000, 0)
        if sent != KERN_SUCCESS { mach_msg_destroy(&message.pointee.header) }
        return sent == KERN_SUCCESS
    }

    /// Copies one captured picture into the next free surface: `content`, the
    /// part of it that is something, in the middle, and nothing round it.
    /// Called on the capture queue alone.
    func put(_ picture: CVPixelBuffer, content: CGRect) -> (slot: Int, seq: UInt64)? {
        if Int(content.width) >= width, Int(content.height) >= height { return put(picture) }
        guard CVPixelBufferGetWidth(picture) == width, CVPixelBufferGetHeight(picture) == height else { return nil }
        CVPixelBufferLockBaseAddress(picture, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(picture, .readOnly) }
        guard let from = CVPixelBufferGetBaseAddress(picture) else { return nil }
        let fromRow = CVPixelBufferGetBytesPerRow(picture)
        let (x, y, w, h) = (Int(content.minX), Int(content.minY), Int(content.width), Int(content.height))
        let (left, top) = ((width - w) / 2, (height - h) / 2)
        return write { to, toRow in
            memset(to, 0, toRow * self.height)
            for row in 0..<h { memcpy(to + (top + row) * toRow + left * 4, from + (y + row) * fromRow + x * 4, w * 4) }
        }
    }

    /// Nothing at all, in the next surface that is free.
    func clear(tries: Int = 50) -> (slot: Int, seq: UInt64)? {
        // Every one may be in a reader's hands for a moment.
        for _ in 0..<tries {
            if let put = write({ to, toRow in memset(to, 0, toRow * self.height) }) { return put }
            usleep(10_000)
        }
        return nil
    }

    private func write(_ fill: (UnsafeMutableRawPointer, Int) -> Void) -> (slot: Int, seq: UInt64)? {
        guard let slot = turn.next(inUse: { IOSurfaceIsInUse(surfaces[$0]) }) else { return nil }
        let to = surfaces[slot]
        guard IOSurfaceLock(to, [], nil) == KERN_SUCCESS else { return nil }
        defer { IOSurfaceUnlock(to, [], nil) }
        fill(IOSurfaceGetBaseAddress(to), IOSurfaceGetBytesPerRow(to))
        seq += 1
        return (slot, seq)
    }

    /// Copies one captured picture, all of it.
    func put(_ picture: CVPixelBuffer) -> (slot: Int, seq: UInt64)? {
        guard CVPixelBufferGetWidth(picture) == width, CVPixelBufferGetHeight(picture) == height else { return nil }
        CVPixelBufferLockBaseAddress(picture, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(picture, .readOnly) }
        guard let from = CVPixelBufferGetBaseAddress(picture) else { return nil }
        let fromRow = CVPixelBufferGetBytesPerRow(picture)
        return write { to, toRow in
            if fromRow == toRow {
                memcpy(to, from, toRow * self.height)
            } else {
                for y in 0..<self.height { memcpy(to + y * toRow, from + y * fromRow, self.width * 4) }
            }
        }
    }
}
