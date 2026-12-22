import Foundation

@testable import NBEShell

/// Color vision (the color-blind check): sRGB to linear, relative
/// luminance, and Machado 2009's simulation matrices at full severity.
enum BoardVision {
    enum Deficiency: CaseIterable, Sendable { case protanopia, deuteranopia, tritanopia }

    static func linear(_ c: Int) -> Double {
        let v = Double(c) / 255
        return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
    }

    static func luminance(_ c: BoardRGB) -> Double {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    /// WCAG contrast ratio of two colors.
    static func contrast(_ a: BoardRGB, _ b: BoardRGB) -> Double {
        let (la, lb) = (luminance(a), luminance(b))
        return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
    }

    /// The luminance a viewer with `d` sees (Machado, Oliveira and Fernandes
    /// 2009, severity 1.0, applied in linear RGB).
    static func simulatedLuminance(_ c: BoardRGB, _ d: Deficiency) -> Double {
        let m: [[Double]] = switch d {
        case .protanopia: [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]
        case .deuteranopia: [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]
        case .tritanopia: [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]
        }
        let v = [linear(c.r), linear(c.g), linear(c.b)]
        let s = m.map { row in max(0, min(1, row[0] * v[0] + row[1] * v[1] + row[2] * v[2])) }
        return 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]
    }
}
