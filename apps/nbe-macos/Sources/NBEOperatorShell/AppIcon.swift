import AppKit
import SwiftUI

/// The app's icon: one key of the board, dark glass with the amber in it.
struct AppIcon: View {
    let size: Double

    var body: some View {
        let g = size / 1024
        ZStack {
            RoundedRectangle(cornerRadius: 96 * g, style: .continuous)
                .fill(LinearGradient(colors: [Color(white: 0.13), Color(white: 0.035)], startPoint: .top, endPoint: .bottom))
            // The light comes up through the glass from the line at its foot.
            RoundedRectangle(cornerRadius: 96 * g, style: .continuous)
                .fill(RadialGradient(colors: [Color.glow(.gold).opacity(0.6), .clear], center: UnitPoint(x: 0.5, y: 0.97), startRadius: 0, endRadius: 470 * g))
            RoundedRectangle(cornerRadius: 96 * g, style: .continuous).inset(by: 7 * g)
                .strokeBorder(LinearGradient(colors: [.core(.gold), .body(.gold).opacity(0.5), .core(.gold)], startPoint: .top, endPoint: .bottom), lineWidth: 14 * g)
            Text("nbe").font(.system(size: 330 * g, weight: .semibold)).fontWidth(.expanded).foregroundStyle(.white.opacity(0.94)).offset(y: -50 * g)
            HStack(spacing: 14 * g) {
                ForEach(0..<7, id: \.self) { i in
                    Capsule().fill(i < 5 ? Color.body(.gold) : Color(white: 0.3)).frame(width: 76 * g, height: 22 * g)
                }
            }
            .shadow(color: Color.glow(.gold).opacity(0.9), radius: 34 * g)
            .offset(y: 318 * g)
        }
        // A Mac's icons leave a margin round their piece.
        .frame(width: 824 * g, height: 824 * g)
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    @MainActor static func image(_ pixels: Int) -> CGImage? {
        let r = ImageRenderer(content: AppIcon(size: Double(pixels)))
        r.scale = 1
        return r.cgImage
    }

    /// The pictures `iconutil` makes an icon of.
    @MainActor static func write(_ dir: URL) throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        for points in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                guard let image = image(points * scale), let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]) else {
                    throw CocoaError(.fileWriteUnknown)
                }
                try png.write(to: dir.appendingPathComponent("icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"))
            }
        }
    }
}
