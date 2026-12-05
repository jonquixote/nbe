import NBEShell
import SwiftUI

/// Board > Board Layouts… (board v2 PR 7): the presets and the operator's
/// saved layouts (apply, duplicate, save the current board, delete), and the
/// banner's own items: which show, in what order, with which icon. The
/// safety alerts are not listed: no layout can turn them off.
struct BoardLayoutsWindow: View {
    @State private var saved: [BoardLayoutFile] = []
    @State private var selection: String? = BoardLayoutFile.presets.first?.name
    @State private var newName = ""
    @State private var problem: String?
    @AppStorage(BoardSettings.bannerCustom) private var customJSON = ""
    @AppStorage(BoardSettings.bannerPreset) private var bannerPreset = BannerPreset.rehearsal.rawValue

    private let store = BoardLayoutStore(directory: BoardLayoutStore.standardDirectory)

    var body: some View {
        HSplitView {
            layouts.frame(minWidth: 300, idealWidth: 340)
            banner.frame(minWidth: 380, idealWidth: 420)
        }
        .padding(16)
        .frame(minWidth: 760, minHeight: 480)
        .onAppear { saved = store.list() }
    }

    // MARK: - Layouts

    private var all: [BoardLayoutFile] { BoardLayoutFile.presets + saved }
    private var selected: BoardLayoutFile? { all.first { $0.name == selection } }

    private var layouts: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Layouts").font(.title3.bold())
            List(selection: $selection) {
                Section("Presets") {
                    ForEach(BoardLayoutFile.presets) { Label($0.name, systemImage: "lock").tag($0.name) }
                }
                Section("Saved") {
                    ForEach(saved) { Text($0.name).tag($0.name) }
                }
            }
            HStack {
                Button("Apply") { selected?.apply(to: .standard) }.disabled(selected == nil)
                Button("Duplicate") {
                    guard let s = selected else { return }
                    write(s.duplicate(as: uniqueName("\(s.name) copy")))
                }
                .disabled(selected == nil)
                Button("Delete", role: .destructive) {
                    guard let s = selection, !BoardLayoutFile.isPreset(s) else { return }
                    do { try store.delete(s); reload(select: BoardLayoutFile.presets.first?.name) } catch { problem = error.localizedDescription }
                }
                .disabled(selection.map(BoardLayoutFile.isPreset) ?? true)
            }
            HStack {
                TextField("Name", text: $newName)
                Button("Save current board") {
                    let name = newName.trimmingCharacters(in: .whitespaces)
                    guard !name.isEmpty else { return }
                    guard !BoardLayoutFile.isPreset(name) else { problem = "\"\(name)\" is a preset; pick another name."; return }
                    write(BoardLayoutFile.capture(name: name, from: .standard))
                    newName = ""
                }
            }
            if let problem { Text(problem).foregroundStyle(.red).font(.callout) }
            Text("Applying a layout never unlocks it. The safety alerts (audio device lost, no contact, low disk, the fallback) are always on, whatever the layout.")
                .font(.footnote).foregroundStyle(.secondary)
        }
    }

    private func uniqueName(_ base: String) -> String {
        var name = base, n = 2
        while all.contains(where: { $0.name == name }) { name = "\(base) \(n)"; n += 1 }
        return name
    }

    private func write(_ layout: BoardLayoutFile) {
        do { try store.save(layout); reload(select: layout.name); problem = nil } catch { problem = error.localizedDescription }
    }

    private func reload(select: String?) {
        saved = store.list()
        selection = select
    }

    // MARK: - The banner's items

    private var choices: [BannerChoice] {
        let saved = (try? JSONDecoder().decode([BannerChoice].self, from: Data(customJSON.utf8))) ?? []
        return saved.isEmpty ? BannerTileKind.allCases.map { BannerChoice(kind: $0) } : saved
    }

    private func setChoices(_ c: [BannerChoice]) {
        customJSON = String(decoding: (try? JSONEncoder().encode(c)) ?? Data(), as: UTF8.self)
        bannerPreset = BannerPreset.custom.rawValue
    }

    private var banner: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Banner").font(.title3.bold())
            Text("Pick the banner's items, their order and their icons. Changing them switches the banner to Custom.")
                .font(.callout).foregroundStyle(.secondary)
            List {
                ForEach(BannerTileKind.allCases, id: \.self) { kind in
                    BannerChoiceRow(kind: kind, choices: choices, onChange: setChoices)
                }
            }
            HStack {
                Button("Reset banner to every item") { setChoices(BannerTileKind.allCases.map { BannerChoice(kind: $0) }) }
                Spacer()
            }
        }
    }
}

/// One item: on or off, moved up or down, and its icon.
struct BannerChoiceRow: View {
    let kind: BannerTileKind
    let choices: [BannerChoice]
    let onChange: ([BannerChoice]) -> Void

    var body: some View {
        let index = choices.firstIndex { $0.kind == kind }
        let on = index != nil
        HStack(spacing: 10) {
            Toggle("", isOn: Binding(get: { on }, set: { onChange(BannerChoices.toggle(kind, in: choices, on: $0)) }))
                .labelsHidden()
            Text(kind.title).frame(width: 170, alignment: .leading)
            if BannerIcons.options(kind).count > 1 {
                Picker("Icon", selection: Binding(
                    get: { index.flatMap { choices[$0].icon } ?? BannerIcons.options(kind)[0] },
                    set: { onChange(BannerChoices.icon($0, for: kind, in: choices)) })
                ) {
                    ForEach(BannerIcons.options(kind), id: \.self) { Image(systemName: $0).help($0).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 120)
                .disabled(!on)
            } else {
                Image(systemName: BannerIcons.options(kind)[0]).frame(width: 120)
            }
            Spacer()
            Button { onChange(BannerChoices.move(kind, by: -1, in: choices)) } label: { Image(systemName: "chevron.up") }
                .disabled(index == nil || index == 0)
            Button { onChange(BannerChoices.move(kind, by: 1, in: choices)) } label: { Image(systemName: "chevron.down") }
                .disabled(index == nil || index == choices.count - 1)
        }
        .buttonStyle(.borderless)
    }
}
