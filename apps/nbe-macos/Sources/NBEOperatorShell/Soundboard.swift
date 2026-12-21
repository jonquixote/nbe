import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

/// The soundboard: a window of its own (v0.4.46 row 12; sheet 2 A10,
/// "soundboard: modal window"; principle 10 keeps it the one window over the
/// board while live). It floats above the board, so the program stays in
/// sight while the hand is on the pads. It takes none of the board's keys:
/// 1 to 0, Space and Esc act on the board's window alone (`KeyCatcher` hears
/// that window only), so a key pressed here does nothing it did not say.
struct SoundboardWindow: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let pads = SoundPad.pads(sounds: model.show?.sounds ?? [], voices: model.telemetry.soundboardVoices ?? [])
        let anyPlaying = pads.contains { $0.playing > 0 }
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text("SOUNDBOARD").font(.system(size: 12, weight: .heavy)).tracking(1.5)
                    .foregroundStyle(Color(BoardPalette.label))
                Spacer()
                RowButton(model: model, title: "STOP ALL SOUNDS", command: .soundboardStopAll, role: .onAir, enabled: anyPlaying)
            }
            if pads.isEmpty {
                Text("No sounds in this show").font(.system(size: 13)).foregroundStyle(Color(BoardPalette.label))
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], spacing: 8) {
                    ForEach(pads) { SoundPadView(model: model, pad: $0) }
                }
            }
            Spacer(minLength: 0)
            HStack(spacing: 8) {
                Text("Level").font(.system(size: 11, weight: .semibold)).foregroundStyle(Color(BoardPalette.label))
                    .frame(width: 40, alignment: .leading)
                FaderView(model: model, bus: "sfx", title: "All sounds")
            }
        }
        .padding(14)
        .frame(minWidth: 420, maxWidth: .infinity, minHeight: 240, maxHeight: .infinity, alignment: .topLeading)
        .background(Color(BoardPalette.background))
        .background(FloatAbove())
        .environment(\.colorScheme, .dark)
    }
}

/// One pad: a click plays it (again over itself if it is playing, as the
/// Sounds tab's pad does); while it plays it is red, says its time left and
/// carries a STOP of its own, apart from the pad so a stop is never a play.
struct SoundPadView: View {
    @ObservedObject var model: ShellModel
    let pad: SoundPad

    var body: some View {
        let on = pad.playing > 0
        ZStack(alignment: .topTrailing) {
            Button { model.run(.soundboardPlay(assetId: pad.assetId)) } label: {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Image(systemName: on ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 12))
                        Text(pad.name).font(.system(size: 15, weight: .bold)).lineLimit(2).minimumScaleFactor(0.7)
                    }
                    .padding(.trailing, on ? 56 : 0)
                    Spacer(minLength: 0)
                    Text(pad.line ?? " ").font(.system(size: 12, design: .monospaced))
                    GeometryReader { g in
                        Capsule().fill(Color.white.opacity(0.15))
                            .overlay(alignment: .leading) {
                                Capsule().fill(Color.white.opacity(0.8)).frame(width: g.size.width * (pad.progress ?? 0))
                            }
                    }
                    .frame(height: 4)
                    .opacity(on ? 1 : 0)
                }
                .padding(10).frame(maxWidth: .infinity, minHeight: 76, alignment: .topLeading).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: on ? .onAir : .neutral, lit: on))
            .disabled(!model.may(.soundboardPlay(assetId: pad.assetId)))
            .help(on ? "Play \(pad.name) again, over itself" : "Play \(pad.name)")
            if on {
                RowButton(model: model, title: "STOP", command: .soundboardStop(assetId: pad.assetId), role: .onAir)
                    .padding(6)
            }
        }
    }
}

/// Keeps the soundboard's window above the board's.
private struct FloatAbove: NSViewRepresentable {
    func makeNSView(context: Context) -> FloatView { FloatView() }
    func updateNSView(_ v: FloatView, context: Context) {}

    final class FloatView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.level = .floating
        }
    }
}

/// Opens the soundboard (or brings it forward): the Sounds tab's button.
struct OpenSoundboardButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button { openWindow(id: SoundboardWindow.id) } label: {
            Text("SOUNDBOARD").font(.system(size: 11, weight: .heavy)).tracking(0.5).lineLimit(1)
                .padding(.horizontal, 6).frame(minWidth: 52, minHeight: 24).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
        .help("Open the soundboard in its own window (⇧⌘S)")
    }
}

extension SoundboardWindow {
    static let id = "soundboard"
}
