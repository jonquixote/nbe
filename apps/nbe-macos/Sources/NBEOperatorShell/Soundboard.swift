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
        let pads = SoundPad.pads(sounds: model.show?.sounds ?? [], voices: model.telemetry.soundboardVoices ?? [], show: model.show)
        let anyPlaying = pads.contains { $0.playing > 0 }
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Plate("SOUNDBOARD", size: 10.5)
                Spacer()
                RowButton(model: model, title: "STOP ALL SOUNDS", command: .soundboardStopAll, role: .onAir, enabled: anyPlaying)
            }
            if pads.isEmpty {
                Text("No sounds in this show").font(.system(size: 13)).foregroundStyle(Color.faint)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 0)], spacing: 0) {
                    ForEach(pads) { SoundPadView(model: model, pad: $0) }
                }
            }
            Spacer(minLength: 0)
            HStack(spacing: 8) {
                SceneScopeKey(model: model)
                FaderView(model: model, bus: "sfx", title: "All sounds", sceneItem: model.status.viewItem)
            }
        }
        .padding(14)
        .frame(minWidth: 420, maxWidth: .infinity, minHeight: 240, maxHeight: .infinity, alignment: .topLeading)
        .background(GlassBody().ignoresSafeArea())
        .background(FloatAbove())
        .environment(\.colorScheme, .dark)
    }
}

/// One pad: a click plays it (again over itself if it is playing, as the
/// Sounds tab's pad does); while it plays it is red, says its time left (its
/// line is how far it has played) and carries a STOP of its own, apart from the pad so a stop is never a play.
struct SoundPadView: View {
    @ObservedObject var model: ShellModel
    let pad: SoundPad

    var body: some View {
        let on = pad.playing > 0
        ZStack(alignment: .topTrailing) {
            Button { model.run(.soundboardPlay(assetId: pad.assetId)) } label: {
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) {
                        if pad.missing != nil { StateMark(role: .fault, size: 11) } else { Image(systemName: on ? "speaker.wave.2.fill" : "play.fill").font(.system(size: 11)) }
                        Text(pad.name).font(.system(size: 14, weight: .semibold)).lineLimit(2).minimumScaleFactor(0.7)
                    }
                    .padding(.trailing, on ? 56 : 0)
                    Spacer(minLength: 0)
                    Text(pad.missing == nil ? pad.line ?? " " : "missing").font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(pad.missing == nil ? AnyShapeStyle(.foreground) : AnyShapeStyle(Color.ink(.fault)))
                }
                .padding(.horizontal, 6).padding(.top, 10).padding(.bottom, 16)
                .frame(maxWidth: .infinity, minHeight: 82, alignment: .topLeading).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: on ? .onAir : .neutral, lit: on, line: on ? pad.progress.map { .along(.red, $0, of: 1) } : nil, foot: .panel))
            .disabled(pad.missing != nil || !model.may(.soundboardPlay(assetId: pad.assetId)))
            .help(pad.missing ?? (on ? "Play \(pad.name) again, over itself" : "Play \(pad.name)"))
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
    /// In a sound's place: how many more there are.
    var more: Int?

    var body: some View {
        Button { openWindow(id: SoundboardWindow.id) } label: {
            if let more {
                Text("\(more) more\u{2026}").font(.system(size: 12, weight: .semibold))
                    .padding(.horizontal, 4).padding(.bottom, 6).frame(maxWidth: .infinity, minHeight: SoundTiles.height, alignment: .leading).contentShape(Rectangle())
            } else {
                KeyWord("SOUNDBOARD")
            }
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
        .help("Open the soundboard in its own window (⇧⌘S)")
    }
}

extension SoundboardWindow {
    static let id = "soundboard"
}
