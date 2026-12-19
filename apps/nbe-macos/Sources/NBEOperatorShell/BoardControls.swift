import AppKit
import NBEProtocol
import NBEShell
import SwiftUI

// The operate mode (`--operate`, the operator's goal of 2026-12-18): Board v2
// with its controls live, for the operator running the show from this
// window. The read-only board (`--board`) is unchanged and sends nothing.
// Every control here goes through `ShellModel.may` and `press`, so the role
// matrix, the in-flight guard and the confirmation of a costly stop apply as
// in the full shell. No key without a modifier sends a command: the panels
// have text fields, and a letter typed into a lower third must never put the
// slate on air.

/// A board button in its role's colour, solid while its state is on.
struct BoardButton: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    let title: String
    let command: ShellCommand
    var role: BoardRole = .neutral
    var lit = false
    var enabled = true

    var body: some View {
        Button { model.press(command) } label: {
            Text(title)
                .font(.system(size: size.pt(14), weight: .heavy)).tracking(0.8)
                .lineLimit(1).minimumScaleFactor(0.6)
                .frame(maxWidth: .infinity, minHeight: size.pt(34))
                .contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: role, lit: lit))
        .disabled(!enabled || !model.may(command))
        .help(model.why(command))
    }
}

struct BoardButtonStyle: ButtonStyle {
    let role: BoardRole
    let lit: Bool
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .padding(.horizontal, 6)
            .foregroundStyle(lit ? Color.white : Color.ink(role))
            .background(lit ? Color.fill(role) : Color.black.opacity(configuration.isPressed ? 0.6 : 0.3), in: .rect(cornerRadius: 8))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.ink(role).opacity(lit ? 0 : 0.75), lineWidth: 1.5))
            .opacity(isEnabled ? 1 : 0.35)
    }
}

/// TAKE, beside the Preview: CUT, MIX and WIPE put the Preview on air with
/// that transition (the live show's mix and wipe lengths); TO BLACK and the
/// SLATE act on the View itself (a take clears the slate).
struct TakeBar: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    let previewItem: String?

    var body: some View {
        let next = previewItem != nil
        let black = model.show?.ftbActive == true
        VStack(spacing: 8) {
            Text("TAKE").font(.system(size: size.pt(12), weight: .heavy)).tracking(1.6).foregroundStyle(Color(BoardPalette.label))
            BoardButton(model: model, title: "CUT", command: .take(transition: .cut, durationFrames: nil), role: .next, enabled: next)
            BoardButton(model: model, title: "MIX", command: .take(transition: .mix, durationFrames: 15), role: .next, enabled: next)
            BoardButton(model: model, title: "WIPE", command: .take(transition: .wipe, durationFrames: 20), role: .next, enabled: next)
            Spacer(minLength: 6)
            BoardButton(model: model, title: black ? "FROM BLACK" : "TO BLACK", command: .viewFtb(on: !black), role: .warning, lit: black)
            BoardButton(model: model, title: "SLATE", command: .viewFallback(reason: "operator"), role: .fallback)
        }
        .padding(10)
        .background(Color(BoardPalette.panel), in: .rect(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color(BoardPalette.rule)))
    }
}

/// START and STOP for the show, and the last refusal in the control plane's
/// words (a click clears it).
struct ShowControlSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel

    var body: some View {
        let state = OperatorView.pick(telemetry: model.telemetry.showState, status: model.status.showState)
        BoardSection(title: "SHOW") {
            HStack(spacing: 8) {
                BoardButton(model: model, title: "START SHOW", command: .showStart, role: .next, enabled: state != "RUNNING")
                BoardButton(model: model, title: "STOP SHOW", command: .showStop(force: false), role: .onAir, enabled: state == "RUNNING")
            }
            if let p = model.lastProblem {
                Text(p)
                    .font(.system(size: size.pt(12), weight: .semibold)).foregroundStyle(Color.ink(.fault))
                    .fixedSize(horizontal: false, vertical: true)
                    .onTapGesture { model.lastProblem = nil }
                    .help("The control plane's last refusal. Click to clear.")
            }
        }
    }
}

/// REC and STREAM, started and stopped (a stop asks first).
struct OutputButtons: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let t = model.telemetry, s = model.status
        let rec = OperatorView.pick(telemetry: t.recordState, status: s.recordState)
        let stream = OperatorView.pick(telemetry: t.streamState, status: s.streamState)
        let recOn = ["recording", "starting", "held"].contains(rec ?? "")
        let streamOn = ["live", "starting", "reconnecting"].contains(stream ?? "")
        HStack(spacing: 8) {
            BoardButton(model: model, title: recOn ? "STOP REC" : "START REC",
                        command: recOn ? .recordStop : .recordStart(outputId: nil), role: .onAir, lit: recOn)
            BoardButton(model: model, title: streamOn ? "STOP STREAM" : "START STREAM",
                        command: streamOn ? .streamStop : .streamStart(outputId: nil), role: .onAir, lit: streamOn)
        }
    }
}

/// One pad per sound in the show, and STOP ALL.
struct SoundPadsSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel

    var body: some View {
        BoardSection(title: "SOUNDBOARD") {
            let pads = model.show?.sounds ?? []
            if pads.isEmpty {
                Text("No sounds in this show").font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: size.pt(120)), spacing: 8)], spacing: 8) {
                    ForEach(pads, id: \.self) { a in
                        BoardButton(model: model, title: a.replacingOccurrences(of: "_", with: " ").uppercased(),
                                    command: .soundboardPlay(assetId: a), role: .next)
                    }
                }
                BoardButton(model: model, title: "STOP ALL SOUNDS", command: .soundboardStopAll, role: .onAir)
            }
        }
    }
}

/// The show's graphic templates: the fields of each, SHOW and HIDE.
struct GraphicsSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    @State private var text: [String: String] = [:]

    private var templates: [ShowStateView.Template] {
        (model.show?.templates ?? []).filter { $0.kind != "ticker" }
    }

    var body: some View {
        BoardSection(title: "GRAPHICS") {
            if templates.isEmpty {
                Text("No graphic templates in this show").font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            }
            ForEach(templates) { template($0) }
        }
    }

    private func values(_ t: ShowStateView.Template) -> [String: String] {
        Dictionary(uniqueKeysWithValues: GraphicControl.fields(t).map { ($0.name, text["\(t.id).\($0.name)"] ?? "") })
    }

    private func template(_ t: ShowStateView.Template) -> some View {
        let onAir = GraphicControl.onAir(t, show: model.show)
        let show = GraphicControl.show(t, values: values(t))
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                StateMark(role: onAir ? .onAir : .done, size: 10)
                Text(GraphicControl.title(t)).font(.system(size: size.pt(14), weight: .heavy)).tracking(1.0)
                Text(t.id).font(.system(size: size.pt(11), design: .monospaced)).foregroundStyle(Color(BoardPalette.label))
                Spacer()
                if onAir { Text("ON AIR").font(.system(size: size.pt(12), weight: .heavy)).foregroundStyle(Color.ink(.onAir)) }
            }
            ForEach(GraphicControl.fields(t)) { f in
                TextField(f.label ?? f.name, text: Binding(get: { text["\(t.id).\(f.name)"] ?? "" }, set: { text["\(t.id).\(f.name)"] = $0 }))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: size.pt(14)))
            }
            HStack(spacing: 8) {
                if let show {
                    BoardButton(model: model, title: "SHOW", command: show, role: .onAir)
                } else {
                    BoardButton(model: model, title: "SHOW", command: GraphicControl.hide(t), role: .onAir, enabled: false)
                }
                BoardButton(model: model, title: "HIDE", command: GraphicControl.hide(t), role: .neutral, enabled: onAir)
            }
        }
        .padding(.vertical, 4)
    }
}

/// The overlays, each on or off; and the ticker's items, typed (the manual
/// ticker, the user's ruling): SET TICKER replaces what it carries, SHOW'S
/// OWN goes back to the package's.
struct TickerOverlaySection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    @State private var items = ""

    var body: some View {
        let visible = Set(model.status.visibleOverlays ?? model.show?.visibleOverlays ?? [])
        let overlays = model.show?.overlays ?? []
        let lines = TickerItems.of(items)
        BoardSection(title: "OVERLAYS & TICKER") {
            if overlays.isEmpty {
                Text("No overlays in this show").font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: size.pt(96)), spacing: 8)], spacing: 8) {
                    ForEach(overlays, id: \.self) { id in
                        let on = visible.contains(id)
                        BoardButton(model: model, title: OverlayLabel.of(id),
                                    command: on ? .overlayHide(overlayId: id) : .overlayShow(overlayId: id), role: .onAir, lit: on)
                    }
                }
            }
            Text("Ticker items, one per line").font(.system(size: size.pt(12))).foregroundStyle(Color(BoardPalette.label))
            TextEditor(text: $items)
                .font(.system(size: size.pt(14)))
                .scrollContentBackground(.hidden)
                .padding(4)
                .frame(height: size.pt(78))
                .background(Color.black.opacity(0.3), in: .rect(cornerRadius: 6))
            HStack(spacing: 8) {
                BoardButton(model: model, title: "SET TICKER", command: .tickerOverride(items: lines), role: .next, enabled: !lines.isEmpty)
                BoardButton(model: model, title: "SHOW'S OWN", command: .tickerClearOverride, role: .neutral)
            }
        }
    }
}

/// Each guest the show names: CONNECT (the engine pulls the guest's path
/// from the media server), MUTE, and a NEW LINK for the guest to sign in
/// with. The link is shown once, here, and copied on request; never logged.
struct GuestSection: View {
    @Environment(\.boardSize) private var size
    @ObservedObject var model: ShellModel
    @State private var links: [String: GuestLinkInfo] = [:]

    var body: some View {
        BoardSection(title: "GUESTS") {
            let ids = model.show?.guestIds ?? []
            if ids.isEmpty {
                Text("No guest in this show").font(.system(size: size.pt(15))).foregroundStyle(Color(BoardPalette.label))
            }
            ForEach(ids, id: \.self) { row($0) }
        }
    }

    private func row(_ g: String) -> some View {
        let port = GuestJoin.port()
        let state = model.status.guests?.first { $0.guestId == g }
        let connected = state != nil
        let muted = state?.muted == true
        let input = model.telemetry.liveInputs?.first { $0.source == "guest:\(g)" }
        let receiving = (input?.ageMs ?? .infinity) < 1000
        let word = !connected ? "NOT CONNECTED" : receiving ? "PICTURE IN" : "WAITING FOR THE GUEST"
        return VStack(alignment: .leading, spacing: 6) {
            HStack {
                StateMark(role: receiving ? .onAir : connected ? .warning : .done, size: 10)
                Text(g).font(.system(size: size.pt(16), weight: .bold, design: .monospaced))
                Spacer()
                Text(word).font(.system(size: size.pt(12), weight: .heavy)).foregroundStyle(Color(BoardPalette.label))
            }
            HStack(spacing: 8) {
                BoardButton(model: model, title: connected ? "DISCONNECT" : "CONNECT",
                            command: connected ? .guestDisconnect(guestId: g) : .guestConnect(guestId: g, whipUrl: GuestJoin.whipURL(guestId: g, port: port)),
                            role: connected ? .neutral : .next)
                BoardButton(model: model, title: muted ? "UNMUTE" : "MUTE", command: .guestMute(guestId: g, muted: !muted),
                            role: .warning, lit: muted, enabled: connected)
                Button {
                    Task {
                        if let r = await model.request(.guestLink(guestId: g)), r.ok,
                           let info = try? r.data?.decode(GuestLinkInfo.self) {
                            links[g] = info
                        }
                    }
                } label: {
                    Text("NEW LINK").font(.system(size: size.pt(14), weight: .heavy)).tracking(0.8)
                        .frame(maxWidth: .infinity, minHeight: size.pt(34)).contentShape(Rectangle())
                }
                .buttonStyle(BoardButtonStyle(role: .neutral, lit: false))
                .disabled(!model.may(.guestLink(guestId: g)))
                .help("A sign-in for the guest: open the page below, user name guest, password the link")
            }
            if let l = links[g] {
                let page = GuestJoin.pageURL(guestId: g, port: port, host: ProcessInfo.processInfo.environment["NBE_GUEST_HOST"])
                VStack(alignment: .leading, spacing: 4) {
                    Text("The guest opens \(page)").textSelection(.enabled)
                    Text("User name: guest · password: the link (\(l.maxUses) uses, until \(l.expiresAt))")
                    HStack(spacing: 8) {
                        Button("Copy page") { copy(page) }
                        Button("Copy link (password)") { copy(l.token) }
                    }
                }
                .font(.system(size: size.pt(12)))
                .foregroundStyle(Color(BoardPalette.label))
            }
        }
        .padding(.vertical, 4)
    }

    private func copy(_ s: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
    }
}
