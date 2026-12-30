import NBEProtocol
import NBEShell
import SwiftUI

/// Where the stream goes (v0.4.46 row 42): a key for each place, lit while the
/// stream goes there, its word under its name.
struct StreamPlaceKeys: View {
    @ObservedObject var model: ShellModel
    @Binding var armed: ArmedStops
    let lines: [StreamPlaces.Line]
    /// A place with no key yet was pressed.
    let openKeys: () -> Void

    var body: some View {
        HStack(spacing: 0) { ForEach(lines) { key($0) } }
    }

    private func key(_ l: StreamPlaces.Line) -> some View {
        let id = "stream.place.set/\(l.id)"
        return TimelineView(.explicit(armed.ticks(id))) { context in
            let left = armed.secondsLeft(id, now: context.date)
            Button { press(l, id) } label: {
                VStack(spacing: 1) {
                    Text(l.title).font(.system(size: 11, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                    Text(left == nil ? l.word : "end it?").font(.system(size: 9.5, weight: .medium)).lineLimit(1).minimumScaleFactor(0.7).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 38).contentShape(Rectangle())
            }
            .buttonStyle(BoardButtonStyle(role: left != nil ? .armed : l.role, lit: left != nil || l.on, light: left == nil ? l.light.glass : nil,
                                          line: left.map { .along(.red, Double($0) / ArmedStops.window, of: Int(ArmedStops.window)) } ?? l.light, inset: 5))
        }
        .disabled(!model.may(.streamPlaceSet(place: l.id, on: !l.on)))
        .help(StreamPlaces.help(l))
        .accessibilityLabel("\(l.title), \(l.word)")
    }

    private func press(_ l: StreamPlaces.Line, _ id: String) {
        switch StreamPlaces.press(l) {
        case .keys: openKeys()
        case .send(let c): model.run(c)
        case .arm(let c): if armed.press(id, now: Date()) { model.run(c) }
        }
    }
}

/// Whether the captions go out in the stream (v0.4.46 row 83), and, once they
/// do, whether they stand at the foot of the picture or clear of what is there.
struct CaptionKeys: View {
    @ObservedObject var model: ShellModel
    let captions: StatusSnapshot.Captions

    var body: some View {
        if captions.on {
            let top = captions.at == "top"
            key(top ? "TOP" : "FOOT", .captionsSet(at: top ? "foot" : "top"), .neutral, lit: false)
                .help(top ? "The captions stand at the top of the picture. Press to put them at its foot" : "The captions stand at the foot of the picture. Press to put them at its top, clear of a lower third and the ticker")
        }
        key("CC", .captionsSet(on: !captions.on), captions.on ? .onAir : .neutral, lit: captions.on)
            .help(StreamPlaces.captionsHelp(captions))
            .accessibilityLabel("Captions in the stream, \(captions.on ? "on" : "off")")
    }

    private func key(_ title: String, _ command: ShellCommand, _ role: BoardRole, lit: Bool) -> some View {
        Button { model.run(command) } label: {
            Text(title).font(.system(size: 10.5, weight: .semibold)).tracking(0.3).padding(.horizontal, 2).padding(.vertical, 5).contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: role, lit: lit)).disabled(!model.may(command))
    }
}

/// The keys themselves, beside the panel. What is typed goes to the control
/// plane and is kept nowhere here; what was given before is never shown.
struct StreamKeyFields: View {
    @ObservedObject var model: ShellModel
    let lines: [StreamPlaces.Line]
    let streaming: Bool
    var captions: StatusSnapshot.Captions?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Plate("STREAM KEYS")
            ForEach(lines) { Row(model: model, line: $0, streaming: streaming, note: StreamPlaces.captionsNote($0.id, captions)) }
        }
        .padding(14).frame(width: 340, alignment: .leading)
    }

    private struct Row: View {
        @ObservedObject var model: ShellModel
        let line: StreamPlaces.Line
        let streaming: Bool
        let note: String?
        @State private var address = ""
        @State private var key = ""

        var body: some View {
            let own = line.id == "custom"
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Text(line.title).font(.system(size: 12, weight: .bold))
                    if line.ready { Text(line.host ?? "has a key").font(.system(size: 11)).foregroundStyle(Color.faint).lineLimit(1) }
                    Spacer(minLength: 0)
                    if line.ready {
                        let forget = StreamPlaces.forget(line.id)
                        Button { model.run(forget) } label: { Text("Forget").font(.system(size: 11)) }
                            .buttonStyle(.plain).foregroundStyle(Color.etched).disabled(line.live || !model.may(forget))
                            .help(line.live ? "The stream is live there: end it there first" : "Take it off this Mac")
                    }
                }
                if own {
                    TextField(line.ready ? "Another address" : "rtmps://server/path", text: $address)
                        .font(.system(size: 12)).lineLimit(1).glassField().onSubmit(save)
                }
                HStack(spacing: 4) {
                    SecureField(line.ready ? "Paste a new key" : own ? "Stream key, when it is not in the address" : "Paste the stream key", text: $key)
                        .font(.system(size: 12)).lineLimit(1).glassField().onSubmit(save)
                    Button(action: save) { KeyWord("SAVE") }
                        .buttonStyle(BoardButtonStyle(role: .next, lit: false)).disabled(command.map { !model.may($0) } ?? true)
                }
                Text(StreamPlaces.whereToFind(line.id)).font(.system(size: 10)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
                if let note { Text(note).font(.system(size: 10.5, weight: .medium)).foregroundStyle(Color.core(.gold)).fixedSize(horizontal: false, vertical: true) }
            }
        }

        private var command: ShellCommand? { StreamPlaces.save(line.id, address: address, key: key, streaming: streaming) }

        private func save() {
            guard let command, model.may(command) else { return }
            model.run(command)
            address = ""
            key = ""
        }
    }
}
