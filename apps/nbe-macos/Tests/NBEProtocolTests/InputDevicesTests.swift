import Foundation
import XCTest
@testable import NBEProtocol
@testable import NBEShell

/// Which camera and which microphone the show has, on the board (spec v0.4.46
/// row 39; sheet 1 A2, A3): what the menu on an input's row offers and sends,
/// what the row says of its device, and the cameras the Add menu has.
final class InputDevicesTests: XCTestCase {
    private typealias Input = Devices.Input
    private let all = Devices(cameras: [.init(id: "built-in", name: "FaceTime HD Camera"), .init(id: "phone", name: "Ana's iPhone Camera")],
                              microphones: [.init(id: "desk", name: "USB desk"), .init(id: "cable", name: "VB-Cable")], inputs: [])

    private func lines(_ input: Input) -> [[String]] {
        InputDevices.menu(input, all).map { $0.map { ($0.on ? "✓ " : "") + $0.title } }
    }
    private func show(_ inputs: [Input], cameras: [String] = ["main"]) -> ShowStateView {
        var show = ShowStateView()
        show.cameraIds = cameras
        show.devices = Devices(cameras: all.cameras, microphones: all.microphones, inputs: inputs)
        return show
    }
    private func rows(_ inputs: [Input], muted: Bool = false) throws -> [InputRow] {
        let status = try JSONDecoder().decode(StatusSnapshot.self, from: Data(#"{"audioBuses":{"mic":{"muted":\#(muted),"gainDb":null}}}"#.utf8))
        return Inputs.rows(status: status, telemetry: Fixture.telemetry, show: show(inputs))
    }

    // MARK: The menu on the row

    func testACameraHasEveryCameraByItsNameAndAMark() {
        XCTAssertEqual(lines(Input("camera:main", device: "built-in", asked: nil)),
                       [["Automatic"], ["✓ FaceTime HD Camera", "Ana's iPhone Camera"], ["Mirror the Picture"]], "nobody chose: the one it has")
        XCTAssertEqual(lines(Input("camera:main", device: "built-in", asked: "auto", mirror: true)),
                       [["✓ Automatic"], ["FaceTime HD Camera", "Ana's iPhone Camera"], ["✓ Mirror the Picture"]], "one mark, at what was chosen")
    }

    func testAMicrophoneHasEveryMicrophoneAndNone() {
        XCTAssertEqual(lines(Input("mic", device: "cable", asked: "cable")), [["Automatic"], ["USB desk", "✓ VB-Cable"], ["No Microphone"]])
        XCTAssertEqual(lines(Input("mic", state: "off", runs: false, asked: "none")), [["Automatic"], ["USB desk", "VB-Cable"], ["✓ No Microphone"]])
        XCTAssertEqual(InputDevices.menu(Input("mic"), Devices(cameras: [], microphones: [], inputs: [])).map { $0.map(\.title) }, [["Automatic"], ["No Microphone"]],
                       "with nothing connected there is no empty section")
    }

    /// Row 79: how it sounds has a key of its own, with all of it in sight, the
    /// mark at what is so now; and a key changes that one thing.
    func testHowTheMicrophoneSoundsIsThreeThingsEachWithItsChoices() {
        let mic = Input("mic", device: "cable", asked: "cable", sound: .init(hissOff: true, tone: "clear", even: "firm"))
        let words = { (input: Input) in InputDevices.sound(input).map { [$0.title] + $0.choices.map { ($0.on ? "✓ " : "") + $0.title } } }
        XCTAssertEqual(words(mic), [["HISS", "Left In", "✓ Taken Out"], ["TONE", "As It Is", "✓ Clear", "Warm"],
                                    ["LEVEL", "As You Speak", "Evened a Little", "✓ Evened a Lot"]])
        XCTAssertEqual(InputDevices.sound(mic).map { $0.choices.map(\.command) },
                       [[.micSound(.hissOff(false)), .micSound(.hissOff(true))], [.micSound(.tone(.natural)), .micSound(.tone(.clear)), .micSound(.tone(.warm))],
                        [.micSound(.even(.off)), .micSound(.even(.gentle)), .micSound(.even(.firm))]])
        XCTAssertEqual(lines(mic), [["Automatic"], ["USB desk", "✓ VB-Cable"], ["No Microphone"]], "and its own field has the microphones alone")
        XCTAssertEqual(words(Input("mic", device: "cable", sound: .init())).map { $0.filter { $0.hasPrefix("✓") } }, [["✓ Left In"], ["✓ As It Is"], ["✓ As You Speak"]])
        XCTAssertEqual(words(Input("mic", state: "off", runs: false, asked: "none", sound: .init())), [], "there is none to hear")
        XCTAssertEqual(ShellCommand.micSound(.even(.gentle)).payload, ["input": .string("mic"), "even": .string("gentle")])
        XCTAssertEqual(ShellCommand.micSound(.hissOff(true)).name, "input.set")
    }

    func testALineSendsWhatItSays() {
        let camera = InputDevices.menu(Input("camera:main", device: "built-in", mirror: true), all).flatMap { $0.map(\.command) }
        XCTAssertEqual(camera, [.inputSet(input: "camera:main", device: "auto"), .inputSet(input: "camera:main", device: "built-in"),
                                .inputSet(input: "camera:main", device: "phone"), .inputSet(input: "camera:main", mirror: false)])
        XCTAssertEqual(InputDevices.menu(Input("mic"), all).last?.last?.command, .inputSet(input: "mic", device: "none"))
        XCTAssertEqual(ShellCommand.inputSet(input: "mic", device: "desk").payload, ["input": .string("mic"), "device": .string("desk")], "only what is changed")
        XCTAssertEqual(ShellCommand.inputSet(input: "camera:main", mirror: true).payload, ["input": .string("camera:main"), "mirror": .bool(true)])
    }

    // MARK: What the row says

    func testTheRowNamesItsDevice() {
        XCTAssertEqual(InputDevices.label(Input("camera:main", device: "phone", name: "Ana's iPhone Camera")), "Ana's iPhone Camera")
        XCTAssertEqual(InputDevices.label(Input("camera:main", device: "0x14", state: "unplugged", runs: false)), "0x14", "never seen since the start: only its id is known")
        XCTAssertEqual(InputDevices.label(Input("camera:main", state: "opening", runs: false)), "Automatic")
        XCTAssertEqual(InputDevices.label(Input("camera:main", state: "unplugged", runs: false)), "None")
        XCTAssertEqual(InputDevices.label(Input("mic", device: "desk", name: "USB desk", state: "off", runs: false)), "None")
    }

    func testTroubleIsSaidUnderTheRowInPlainWords() {
        func note(_ i: Input) -> String? { InputDevices.note(i).map { ($0.1 ? "! " : "") + $0.0 } }
        XCTAssertNil(note(Input("mic", device: "desk", name: "USB desk")))
        XCTAssertNil(note(Input("mic", state: "off", runs: false)), "it was asked for")
        XCTAssertEqual(note(Input("camera:main", device: "phone", name: "Ana's iPhone Camera", state: "opening")), "Starting Ana's iPhone Camera…")
        XCTAssertEqual(note(Input("mic", state: "opening", runs: false)), "Starting the microphone…")
        XCTAssertEqual(note(Input("camera:main", device: "phone", name: "Ana's iPhone Camera", state: "unplugged", runs: false)),
                       "! Ana's iPhone Camera is not connected. It comes back when it is plugged in")
        XCTAssertEqual(note(Input("camera:main", state: "unplugged", runs: false)), "! No camera is connected")
        XCTAssertEqual(note(Input("camera:main", device: "phone", name: "Ana's iPhone Camera", state: "failed", reason: "It gives no picture.")),
                       "! Ana's iPhone Camera did not start. It gives no picture.")
        XCTAssertEqual(note(Input("mic", device: "desk", state: "failed")), "! The microphone did not start.")
    }

    func testTheMicrophonesRowIsNeverLiveWithoutADevice() throws {
        func mic(_ input: Input?, muted: Bool = false) throws -> String {
            let row = try XCTUnwrap(try rows(input.map { [$0] } ?? [], muted: muted).first { $0.kind == .microphone })
            XCTAssertEqual(row.device, input)
            return "\(row.detail) \(row.role)"
        }
        XCTAssertEqual(try mic(nil), "live onAir", "a control plane that does not say")
        XCTAssertEqual(try mic(Input("mic", device: "desk")), "live onAir")
        XCTAssertEqual(try mic(Input("mic", device: "cable", state: "opening")), "live onAir", "the one before is still on")
        XCTAssertEqual(try mic(Input("mic", device: "cable", state: "failed")), "live onAir")
        XCTAssertEqual(try mic(Input("mic", device: "desk"), muted: true), "muted muted")
        XCTAssertEqual(try mic(Input("mic", device: "cable", state: "opening", runs: false)), "starting preparing")
        XCTAssertEqual(try mic(Input("mic", device: "cable", state: "unplugged", runs: false)), "not connected warning")
        XCTAssertEqual(try mic(Input("mic", device: "cable", state: "failed", runs: false)), "did not start warning")
        XCTAssertEqual(try mic(Input("mic", state: "off", runs: false)), "none done")
    }

    func testTheMarkAtTheTopIsNotLitForAMicrophoneThatIsNotThere() throws {
        func host(_ input: Input) throws -> TopBarCell { TopBar.host(StatusSnapshot(), try rows([input])) }
        XCTAssertEqual(try host(Input("mic", device: "desk")).dots, [.lit(.green)])
        let gone = try host(Input("mic", device: "desk", state: "unplugged", runs: false))
        XCTAssertEqual(gone.dots, [.lit(.orange)])
        XCTAssertEqual(gone.line, .dark)
        XCTAssertFalse(try host(Input("mic", state: "off", runs: false)).present, "none was asked for: no mark")
    }

    func testACamerasRowKeepsItsNameAndHasItsDevice() throws {
        let phone = Input("camera:main", device: "phone", name: "Ana's iPhone Camera")
        let row = try XCTUnwrap(try rows([phone]).first { $0.id == "camera:main" })
        XCTAssertEqual([row.name, row.device?.name], ["Camera 1", "Ana's iPhone Camera"])
    }

    // MARK: The Add menu's cameras

    func testTheAddMenuHasEveryCameraOfThisMacOnce() {
        let show = show([Input("camera:main", device: "built-in")])
        let cameras = AddMenu.sources(show: show, inputs: [])[0]
        XCTAssertEqual(cameras.map(\.title), ["Camera", "Ana's iPhone Camera"], "the one the show has goes by its own name")
        XCTAssertEqual(AddMenu.adding(cameras[1], AddMenu.scene(of: cameras[1])),
                       [.inputSet(input: "camera:cam1", device: "phone", mirror: false),
                        .rundownAdd(.made(name: "Ana's iPhone Camera", [.source(.camera, "cam1", box: nil)]), before: nil)],
                       "its device is chosen before a scene has it, so that no other camera is opened for it")
        XCTAssertEqual(AddMenu.adding(cameras[0], .rundownRestore), [.rundownRestore], "one the show has is only added")
    }

    func testAShowWithNoCameraIsOfferedThisMacsByName() {
        XCTAssertEqual(AddMenu.sources(show: show([], cameras: []), inputs: [])[0].map(\.title), ["FaceTime HD Camera", "Ana's iPhone Camera"])
        XCTAssertEqual(AddMenu.sources(show: show([], cameras: ["cam1"]), inputs: [])[0].map(\.source), ["cam1", "cam2", "cam2"], "a new one never takes the id of one there is")
        var none = show([], cameras: [])
        none.devices = nil
        XCTAssertEqual(AddMenu.sources(show: none, inputs: [])[0].map(\.id), ["camera:cam1"], "and one when none is known")
    }
}
