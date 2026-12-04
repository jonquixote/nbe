import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

/// The board (`--board`, Johnny's ruling 2026-12-04): a read-only window for
/// a laptop display beside the Stream Deck XL. The deck is the only control;
/// this shows what the deck did. No button here sends anything, and the model
/// refuses any command that is not a read (`ShellModel.readOnly`).
///
/// Laid out for 1440 x 900 points (a 15-inch MacBook Pro's default), usable
/// down to 1100 x 720.
struct BoardWindow: View {
    @ObservedObject var model: ShellModel
    /// The Preview's thumbnails (GUI PR 6), when NBE_PREVIEW_THUMBS names a port.
    @StateObject private var preview = PreviewFeed()

    var body: some View {
        ZStack(alignment: .top) {
            VStack(spacing: 0) {
                HStack {
                    HeaderBar(model: model)
                    Text("READ-ONLY BOARD").font(.caption.bold()).foregroundStyle(.secondary).padding(.trailing, 10)
                }
                AlertsBanner(model: model)
                Divider()
                HStack(alignment: .top, spacing: 14) {
                    VStack(alignment: .leading, spacing: 14) {
                        HStack(alignment: .top, spacing: 14) {
                            BoardBus(title: "PREVIEW", item: pick(model.telemetry.previewItem, model.status.previewItem), tint: .green,
                                     picture: preview.picture)
                            BoardBus(title: "VIEW", item: pick(model.telemetry.viewItem, model.status.viewItem), tint: .red,
                                     picture: BusPicture(ProgramMonitor.decide(
                                         streamState: pick(model.telemetry.streamState, model.status.streamState),
                                         url: ProcessInfo.processInfo.environment["NBE_MONITOR_URL"])))
                        }
                        BoardTiles(model: model)
                        BoardMeters(model: model)
                    }
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    BoardRundown(model: model).frame(width: 400)
                }
                .padding(14)
                Spacer(minLength: 0)
            }
            .saturation(model.noContact ? 0 : 1)
            .opacity(model.noContact ? 0.55 : 1)
            Button("Reconnect now") { model.retryNow() }
                .keyboardShortcut("r", modifiers: [])
                .opacity(0)
                .frame(width: 0, height: 0)
            if model.noContact {
                NoContactCurtain(seconds: model.contactAgeSeconds, retryAttempt: model.retryAttempt)
            } else if model.status.fallbackActive == true || model.telemetry.fallbackActive == true {
                FallbackCurtain()
            }
        }
    }

    /// The tick first (it moves without a stateChange), the snapshot before
    /// the first tick.
    private func pick(_ telemetry: String?, _ status: String?) -> String? {
        OperatorView.pick(telemetry: telemetry, status: status)
    }
}

/// One bus: its name, the item on it in large type, and the picture pane.
/// The VIEW's picture is the local stream played back over WHEP while it is
/// live (`ProgramMonitor`); it trails the deck by the stream's delay.
struct BoardBus: View {
    let title: String
    let item: String?
    let tint: Color
    let picture: BusPicture

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.headline.bold()).foregroundStyle(tint)
                Spacer()
                Text(item ?? "—").font(.system(size: 34, weight: .heavy, design: .monospaced))
            }
            ZStack {
                Rectangle().fill(.black)
                switch picture {
                case .web(let url):
                    WebView(url: url)
                case .image(let image):
                    Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
                case .off(let why):
                    Text(why).font(.caption).foregroundStyle(.gray).multilineTextAlignment(.center).padding()
                }
            }
            .aspectRatio(16.0 / 9.0, contentMode: .fit)
            .overlay(RoundedRectangle(cornerRadius: 2).stroke(tint, lineWidth: 3))
        }
        .frame(maxWidth: .infinity)
    }
}

/// REC, STREAM and AUDIO as big tiles, then the health counts in one line.
struct BoardTiles: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let t = model.telemetry
        let s = model.status
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 10) {
                tile(BoardIndication.output(
                    "REC",
                    state: OperatorView.pick(telemetry: t.recordState, status: s.recordState),
                    failure: t.recordFailure ?? s.recordFailure,
                    extra: RecordSpaceText.line(freeMib: t.recordSpaceMib, minutesLeft: t.recordMinutesLeft)))
                tile(BoardIndication.output(
                    "STREAM",
                    state: OperatorView.pick(telemetry: t.streamState, status: s.streamState),
                    failure: t.streamFailure ?? s.streamFailure,
                    extra: t.streamBufferMs.map { "buffer \(Int($0)) ms" } ?? ""))
                tile(BoardIndication.audio(t.audioDevice))
                tile(BoardIndication.sounds(t.soundboardVoices))
            }
            Text(healthLine(t))
                .font(.callout.monospacedDigit())
                .foregroundStyle(.secondary)
        }
    }

    private func healthLine(_ t: Telemetry) -> String {
        func n(_ v: Int?) -> String { v.map(String.init) ?? "—" }
        return "dropped frames \(n(t.droppedFramesTotal)) · underruns \(n(t.audioUnderrunsTotal)) · watchdog trips \(n(t.watchdogTripsTotal)) · rung \(n(t.degradationRung))"
    }

    private func tile(_ tile: BoardTile) -> some View {
        let c: Color = switch tile.tint {
        case .red: .red
        case .yellow: .yellow
        case .gray: .gray
        }
        return VStack(alignment: .leading, spacing: 4) {
            Text(tile.word).font(.title2.bold()).foregroundStyle(c)
            Text(tile.detail).font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(10)
        .frame(maxWidth: .infinity, minHeight: 78, alignment: .topLeading)
        .background(c.opacity(0.15), in: .rect(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).stroke(c.opacity(0.6), lineWidth: 1))
    }
}

/// The bus meters the tick carries (master, sfx, ...).
struct BoardMeters: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        let peaks = model.telemetry.busPeakDbfs ?? [:]
        VStack(alignment: .leading, spacing: 4) {
            ForEach(peaks.keys.sorted(), id: \.self) { bus in
                Meter(bus: bus, dbfs: (peaks[bus]).flatMap { $0 })
            }
        }
        .font(.callout.monospacedDigit())
    }
}

/// The rundown, read-only: each item's §17.1 state in words and colour. No
/// tap does anything here (the deck picks and takes).
struct BoardRundown: View {
    @ObservedObject var model: ShellModel

    var body: some View {
        GroupBox("Rundown") {
            VStack(alignment: .leading, spacing: 2) {
                if let items = model.show?.rundown?.items, !items.isEmpty {
                    ForEach(items) { item in row(item) }
                } else {
                    Text(model.showNote ?? "no package loaded").font(.caption).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func row(_ item: ShowStateView.Item) -> some View {
        let c = RundownPanel.color(item.state)
        let onView = item.id == OperatorView.pick(telemetry: model.telemetry.viewItem, status: model.status.viewItem)
        let onPreview = item.id == OperatorView.pick(telemetry: model.telemetry.previewItem, status: model.status.previewItem)
        return HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 3).fill(c).frame(width: 12, height: 28)
            Text(item.id).font(.title3.monospaced().bold())
            if let f = item.durationFrames { Text("\(f) fr").font(.caption.monospacedDigit()).foregroundStyle(.secondary) }
            if onView { Text("VIEW").font(.caption.bold()).foregroundStyle(.red) }
            if onPreview { Text("PVW").font(.caption.bold()).foregroundStyle(.green) }
            Spacer()
            Text(item.stateLabel).font(.headline).foregroundStyle(c)
        }
        .padding(.vertical, 3)
        .opacity(item.state == "DONE" ? 0.6 : 1)
    }
}

/// The Preview's thumbnail feed for the board (GUI PR 6): the engine's
/// loopback port from `NBE_PREVIEW_THUMBS`; the newest frame as an image.
@MainActor
final class PreviewFeed: ObservableObject {
    @Published private(set) var picture: BusPicture
    private var client: PreviewThumbsClient?
    private let port: UInt16?

    init() {
        port = PreviewThumbsClient.port(fromEnvironment: ProcessInfo.processInfo.environment["NBE_PREVIEW_THUMBS"])
        picture = .off(PreviewPicture.offText(port: port, status: nil))
        guard let port, !CommandLine.arguments.contains("--fixture"),
              !CommandLine.arguments.contains("--snapshot"), !CommandLine.arguments.contains("--snapshot-all") else { return }
        client = PreviewThumbsClient(
            port: port,
            onFrame: { [weak self] frame in
                guard let image = PreviewPicture.image(frame) else { return }
                Task { @MainActor in self?.picture = .image(image) }
            },
            onStatus: { [weak self] status in
                guard status != .receiving else { return }
                Task { @MainActor in self?.picture = .off(PreviewPicture.offText(port: port, status: status)) }
            })
        client?.start()
    }

    deinit { client?.stop() }
}
