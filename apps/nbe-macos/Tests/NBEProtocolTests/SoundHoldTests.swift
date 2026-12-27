import NBEProtocol
import XCTest

@testable import NBEShell

/// How the program's sound is held together (v0.4.46 row 27).
final class SoundHoldTests: XCTestCase {
    private func line(_ preset: String, bypassed: Bool? = false, source: String = "default") -> CompressorLine {
        CompressorLine(preset: preset, source: source, bypassed: bypassed)
    }

    /// Off sets the show's own settings aside and brings them back as they
    /// were: a preset sent again would lose what the show set over it.
    func testOffKeepsTheSettingsAndTheSameChoiceBringsThemBack() {
        XCTAssertEqual(SoundHold.inForce(line("gentle")), "gentle")
        XCTAssertEqual(SoundHold.picking("off", line("gentle")), [.dynamicsSet(processor: .compressor, active: false)])
        let aside = line("gentle", bypassed: true)
        XCTAssertEqual(SoundHold.inForce(aside), "off")
        XCTAssertEqual(SoundHold.picking("gentle", aside), [.dynamicsSet(processor: .compressor, active: true)])
    }

    /// Another choice is made before it is let in: the one set aside is not
    /// heard on the way.
    func testAnotherChoiceIsMadeBeforeItIsLetIn() {
        XCTAssertEqual(SoundHold.picking("strong", line("gentle")), [.compressorSet(.init(preset: "strong"))])
        XCTAssertEqual(SoundHold.picking("strong", line("gentle", bypassed: true)),
                       [.compressorSet(.init(preset: "strong")), .dynamicsSet(processor: .compressor, active: true)])
        XCTAssertEqual(SoundHold.picking("medium", line("off")), [.compressorSet(.init(preset: "medium"))], "a show that sets none")
    }

    func testTheChoiceInForceSendsNothing() {
        XCTAssertEqual(SoundHold.picking("gentle", line("gentle")), [])
        XCTAssertEqual(SoundHold.picking("off", line("gentle", bypassed: true)), [])
        XCTAssertEqual(SoundHold.picking("off", line("off")), [])
        XCTAssertEqual(SoundHold.inForce(line("medium", bypassed: nil)), "medium", "an older engine says nothing of a bypass")
    }

    /// The show's own choice stays on the board beside the four, and every
    /// choice is one the control plane takes.
    func testTheShowsOwnChoiceIsNeverLost() throws {
        XCTAssertEqual(SoundHold.choices(line("gentle")).map(\.title), ["Off", "Gentle", "Medium", "Strong"])
        XCTAssertEqual(SoundHold.choices(line("voiceSoft")).map(\.title), ["Off", "Gentle", "Medium", "Strong", "Voice soft"])
        XCTAssertEqual(SoundHold.choices(line("voiceSoft")).last?.id, "voiceSoft")
        let desc = try XCTUnwrap(CommandCatalog.bundled()["audio.compressor.set"])
        guard case .object(let keys, _) = desc.payload, case .string(let names?, _) = keys["preset"]?.value else {
            return XCTFail("audio.compressor.set has no preset enum")
        }
        XCTAssertEqual(Set(names), Set(ShellCommand.compressorPresets))
        for c in SoundHold.choices(nil) { XCTAssertTrue(names.contains(c.id), c.id) }
    }

    /// Before a show is loaded, or before the engine's first word, there is
    /// nothing to choose and nothing is lit.
    func testNothingToChooseWithNoShow() {
        for none in [nil, line("off", source: "none")] {
            XCTAssertFalse(SoundHold.known(none))
            XCTAssertNil(SoundHold.inForce(none))
            XCTAssertEqual(SoundHold.picking("strong", none), [])
        }
    }

    func testWhatEachIsDoingNow() {
        XCTAssertEqual(SoundHold.holding(line("gentle"), reductionDb: 2.4), "\u{2212}2.4 dB")
        XCTAssertNil(SoundHold.holding(line("gentle"), reductionDb: 0), "holding nothing back")
        XCTAssertNil(SoundHold.holding(line("gentle", bypassed: true), reductionDb: 2.4), "off")
        func level(_ on: Bool, _ db: Double, source: String = "default") -> AutoLevelLine {
            AutoLevelLine(enabled: on, source: source, targetLufs: -16, gainDb: db, profile: nil, targetSource: nil)
        }
        XCTAssertEqual(SoundHold.riding(level(true, 3.5)), "+3.5 dB")
        XCTAssertEqual(SoundHold.riding(level(true, -1.25)), "\u{2212}1.3 dB")
        XCTAssertEqual(SoundHold.riding(level(true, -0.04)), "0.0 dB")
        XCTAssertNil(SoundHold.riding(level(false, 3.5)))
        XCTAssertNil(SoundHold.riding(level(true, 3.5, source: "none")))
    }

    /// Music under a voice (row 55): the choices, another depth as it is, and
    /// how far down it is only while it is.
    func testMusicUnderAVoice() {
        func under(_ depth: Double, _ now: Double = 0) -> UnderVoiceLine { UnderVoiceLine(depthDb: depth, nowDb: now) }
        XCTAssertEqual(SoundHold.depths(under(-14)).map(\.title), ["Off", "Some", "Low"])
        XCTAssertEqual(SoundHold.depths(nil).map(\.title), ["Off", "Some", "Low"])
        XCTAssertEqual(SoundHold.depths(under(-20)).last?.title, "\u{2212}20 dB")
        XCTAssertEqual(SoundHold.under(under(-14, -13.6)), "\u{2212}14 dB")
        XCTAssertNil(SoundHold.under(under(-14)))
        XCTAssertNil(SoundHold.under(nil))
    }
}
