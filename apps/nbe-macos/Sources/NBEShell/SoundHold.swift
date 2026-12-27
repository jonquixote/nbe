import NBEProtocol

/// How the program's sound is held together on its way out (v0.4.46 row 27):
/// how firmly loud and quiet are drawn together (the master compressor), and
/// whether the level is kept near the target by itself (the auto-level). The
/// engine's lines say what is in force; nothing is kept here. And how far down
/// music goes by itself while somebody speaks (row 55).
public enum SoundHold {
    public struct Choice: Equatable, Sendable, Identifiable {
        /// The compressor's preset; `off` for none.
        public let id: String
        public let title: String
    }

    public static let off = "off"

    /// The choices, weakest first, and the show's own setting after them when
    /// it is another one: it is never lost by trying the rest.
    public static func choices(_ line: CompressorLine?) -> [Choice] {
        var all = [Choice(id: off, title: "Off"), Choice(id: "gentle", title: "Gentle"),
                   Choice(id: "medium", title: "Medium"), Choice(id: "strong", title: "Strong")]
        if let own = line?.preset, known(line), !all.contains(where: { $0.id == own }) { all.append(Choice(id: own, title: title(own))) }
        return all
    }

    /// `voiceSoft` reads "Voice soft".
    private static func title(_ preset: String) -> String {
        let words = preset.reduce(into: "") { s, c in s += c.isUppercase ? " \(c.lowercased())" : String(c) }
        return words.prefix(1).uppercased() + words.dropFirst()
    }

    /// No show is loaded, or no word from the engine yet: nothing to choose.
    public static func known(_ line: CompressorLine?) -> Bool { line.map { $0.source != "none" } ?? false }
    public static func known(_ line: AutoLevelLine?) -> Bool { line.map { $0.source != "none" } ?? false }

    /// The choice in force.
    public static func inForce(_ line: CompressorLine?) -> String? {
        guard let line, known(line) else { return nil }
        return line.bypassed == true ? off : line.preset
    }

    /// What picking `id` sends. Off sets the settings aside (a bypass), so the
    /// choice that was in force comes back exactly as the show has it; another
    /// choice is made first and then let in, so nothing is heard in between.
    public static func picking(_ id: String, _ line: CompressorLine?) -> [ShellCommand] {
        guard let line, known(line), inForce(line) != id else { return [] }
        if id == off { return [.dynamicsSet(processor: .compressor, active: false)] }
        let choose: [ShellCommand] = line.preset == id ? [] : [.compressorSet(.init(preset: id))]
        return choose + (line.bypassed == true ? [.dynamicsSet(processor: .compressor, active: true)] : [])
    }

    /// How far down music goes under a voice: not, a little, or right down;
    /// and another depth, set elsewhere, as it is.
    public static func depths(_ line: UnderVoiceLine?) -> [(title: String, db: Double)] {
        var all = [(title: "Off", db: 0.0), ("Some", -8), ("Low", -14)]
        if let own = line?.depthDb, !all.contains(where: { $0.1 == own }) { all.append((String(format: "\u{2212}%.0f dB", -own), own)) }
        return all
    }

    /// How far down it is now, while it is.
    public static func under(_ line: UnderVoiceLine?) -> String? {
        guard let now = line?.nowDb, now < -0.5 else { return nil }
        return String(format: "\u{2212}%.0f dB", -now)
    }

    /// How much it is holding back now, in plain dB; nil while it is not.
    public static func holding(_ line: CompressorLine?, reductionDb: Double?) -> String? {
        guard let now = inForce(line), now != off, let db = reductionDb, db > 0.05 else { return nil }
        return String(format: "\u{2212}%.1f dB", db)
    }

    /// What the auto-level is adding or taking now.
    public static func riding(_ line: AutoLevelLine?) -> String? {
        guard let line, known(line), line.enabled else { return nil }
        // Rounded first: 0.04 dB down is no change, not "−0.0".
        let db = (line.gainDb * 10).rounded() / 10
        return db == 0 ? "0.0 dB" : String(format: "%@%.1f dB", db < 0 ? "\u{2212}" : "+", abs(db))
    }
}
