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
        HStack(alignment: .top, spacing: 0) {
            layouts.frame(minWidth: 300, maxWidth: 340)
            banner.frame(minWidth: 400)
        }
        .buttonStyle(GlassWordStyle())
        .frame(minWidth: 780, minHeight: 520)
        .background(GlassBody().ignoresSafeArea())
        .environment(\.colorScheme, .dark)
        .onAppear { saved = store.list() }
    }

    // MARK: - Layouts

    private var all: [BoardLayoutFile] { BoardLayoutFile.presets + saved }
    private var selected: BoardLayoutFile? { all.first { $0.name == selection } }

    private var layouts: some View {
        VStack(alignment: .leading, spacing: 10) {
            Plate("LAYOUTS", size: 10)
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(BoardLayoutFile.presets) { row($0, note: "PRESET") }
                    ForEach(saved) { row($0, note: nil) }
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
                TextField("Name", text: $newName).glassField()
                Button("Save current board") {
                    let name = newName.trimmingCharacters(in: .whitespaces)
                    guard !name.isEmpty else { return }
                    guard !BoardLayoutFile.isPreset(name) else { problem = "\"\(name)\" is a preset; pick another name."; return }
                    write(BoardLayoutFile.capture(name: name, from: .standard))
                    newName = ""
                }
            }
            if let problem { Text(problem).foregroundStyle(Color.core(.red)).font(.callout) }
            Text("Applying a layout never unlocks it. The safety alerts (audio device lost, no contact, low disk, the fallback) are always on, whatever the layout.")
                .font(.system(size: 11)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(GlassTile(line: nil))
    }

    private func row(_ layout: BoardLayoutFile, note: String?) -> some View {
        Button { selection = layout.name } label: {
            HStack {
                Text(layout.name).font(.system(size: 13, weight: .medium)).lineLimit(1)
                Spacer(minLength: 8)
                if let note { Plate(note, size: 8) }
            }
            .padding(.horizontal, 8).padding(.bottom, 4)
            .frame(maxWidth: .infinity, minHeight: 34)
            .contentShape(Rectangle())
        }
        .buttonStyle(BoardButtonStyle(role: .neutral, lit: selection == layout.name))
        .accessibilityAddTraits(selection == layout.name ? .isSelected : [])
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
            Plate("BANNER", size: 10)
            Text("Pick the banner's items, their order and their icons. Changing them switches the banner to Custom.")
                .font(.system(size: 11)).foregroundStyle(Color.faint).fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(BannerTileKind.allCases, id: \.self) { kind in
                        BannerChoiceRow(kind: kind, choices: choices, onChange: setChoices)
                    }
                }
            }
            HStack {
                Button("Reset banner to every item") { setChoices(BannerTileKind.allCases.map { BannerChoice(kind: $0) }) }
                Spacer()
            }
        }
        .padding(14)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(GlassTile(line: nil))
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
            Toggle(kind.title, isOn: Binding(get: { on }, set: { onChange(BannerChoices.toggle(kind, in: choices, on: $0)) }))
                .toggleStyle(GlassSwitchStyle())
                .accessibilityLabel(kind.title)
            Text(kind.title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(on ? Color.white : Color.faint)
                .lineLimit(2).frame(width: 150, alignment: .leading)
            HStack(spacing: 0) {
                let options = BannerIcons.options(kind)
                let chosen = index.flatMap { choices[$0].icon } ?? options[0]
                ForEach(options, id: \.self) { icon in
                    Button { onChange(BannerChoices.icon(icon, for: kind, in: choices)) } label: {
                        Image(systemName: icon).font(.system(size: 13)).padding(.bottom, 4).frame(width: 26, height: 28).contentShape(Rectangle())
                    }
                    .buttonStyle(BoardButtonStyle(role: .neutral, lit: on && icon == chosen && options.count > 1))
                    .disabled(!on || options.count == 1)
                    .accessibilityLabel(icon)
                }
            }
            .frame(width: 120, alignment: .leading)
            Spacer()
            Button { onChange(BannerChoices.move(kind, by: -1, in: choices)) } label: { Image(systemName: "chevron.up").frame(width: 24, height: 24).contentShape(Rectangle()) }
                .disabled(index == nil || index == 0)
            Button { onChange(BannerChoices.move(kind, by: 1, in: choices)) } label: { Image(systemName: "chevron.down").frame(width: 24, height: 24).contentShape(Rectangle()) }
                .disabled(index == nil || index == choices.count - 1)
        }
        .buttonStyle(.plain)
        .foregroundStyle(Color.etched)
        .padding(.vertical, 3)
    }
}
