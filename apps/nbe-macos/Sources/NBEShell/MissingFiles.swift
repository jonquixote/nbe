import Foundation
import NBEProtocol

// A show opens with some of its files missing, and one press finds them
// (v0.4.46 row 44; sheet 1 A15). The board says which, wherever the hand meets
// one: by START, on a scene's red tile, on a sound's pad.

public enum MissingFiles {
    public typealias File = ShowStateView.Missing

    /// The files the show is still without: not found, or found and no good.
    public static func open(_ show: ShowStateView?) -> [File] {
        (show?.missing ?? []).filter { $0.state == "missing" || $0.state == "failed" }
    }

    /// Whether the board can put a file in its place. A see-through video goes
    /// back where the show has it: what is dropped on the board has no such.
    public static func canFind(_ file: File) -> Bool { file.kind != "alphaVideo" }

    public static func of(_ id: String?, _ show: ShowStateView?) -> File? { open(show).first { $0.id == id } }

    /// What FIND looks for when nothing in particular was pressed.
    public static func next(_ show: ShowStateView?) -> File? { open(show).first(where: canFind) }

    /// The file's own name, as it stands in the Finder.
    public static func name(_ file: File) -> String { URL(fileURLWithPath: file.source).lastPathComponent }

    /// What is wrong with one.
    public static func words(_ file: File) -> String {
        if file.state == "failed" { return "\(file.found ?? name(file)) cannot be shown. \(file.reason ?? "")".trimmingCharacters(in: .whitespaces) }
        return canFind(file) ? "\(name(file)) is missing" : "\(name(file)) is missing: put it back in the show's folder, then open the show again"
    }

    /// Which file goes in the place of which, once the hand has picked. A
    /// picked file that has the name of one that is missing is that one;
    /// another is the one it was picked for. The rest are looked for where the
    /// picked ones are, by their own names: a show that was moved is found
    /// again in one go. `there`: whether a file is, by the folder it is looked
    /// for in and its path from there.
    ///
    /// What it is called and where is what the show says, and what is found
    /// goes on the air: so it is looked for below the folder the hand picked
    /// from, or in a folder that is a show's, and nowhere else.
    public static func pairs(_ picked: [URL], for asked: String, in show: ShowStateView?, there: (URL, String) -> Bool = isThere) -> [(file: File, at: URL)] {
        let open = Self.open(show).filter(canFind)
        var out: [(file: File, at: URL)] = []
        let has = { (f: File) in out.contains { $0.file.id == f.id } }
        var others: [URL] = []
        for url in picked {
            // Two of one name in two folders: both are that file.
            let these = open.filter { same(name($0), url.lastPathComponent) && !has($0) }
            if these.isEmpty { others.append(url) }
            out += these.map { ($0, url) }
        }
        if let file = open.first(where: { $0.id == asked }), !has(file), let url = others.first { out.append((file, url)) }
        // Where the show's folder is now, by a picked file that has its place in it.
        let roots = out.compactMap { p in root(of: p.at, source: p.file.source).map { (at: $0, picked: p.at.deletingLastPathComponent()) } }
        let folders = picked.map { $0.deletingLastPathComponent() }
        for file in open where !has(file) {
            let inside = !file.source.split(separator: "/").contains("..")
            let shows = roots.filter { inside && (there($0.at, "manifest.json") || $0.at.appendingPathComponent(file.source).path.hasPrefix($0.picked.path + "/")) }
            let places = shows.map { ($0.at, file.source) } + folders.map { ($0, name(file)) }
            if let (folder, path) = places.first(where: { there($0.0, $0.1) }) { out.append((file, folder.appendingPathComponent(path))) }
        }
        return out
    }

    /// A file at `path` in `folder`, and no link on the way there: one could
    /// lead anywhere.
    public static func isThere(_ folder: URL, _ path: String) -> Bool {
        let url = folder.appendingPathComponent(path)
        let kind = try? url.resourceValues(forKeys: [.isRegularFileKey, .isAliasFileKey])
        return kind?.isRegularFile == true && kind?.isAliasFile != true
            && same(url.resolvingSymlinksInPath().path, folder.resolvingSymlinksInPath().appendingPathComponent(path).path)
    }

    /// The Finder takes no notice of capitals, nor of how an accent is written.
    private static func same(_ a: String, _ b: String) -> Bool { a.compare(b, options: [.caseInsensitive], locale: nil) == .orderedSame }

    private static func root(of url: URL, source: String) -> URL? {
        var url = url
        for part in source.split(separator: "/").reversed() {
            guard same(url.lastPathComponent, String(part)) else { return nil }
            url.deleteLastPathComponent()
        }
        return url
    }
}

extension ShowStep {
    /// What START sends: with something to know of the show first, it starts
    /// all the same, and so it arms (SPEC §16.1).
    public static func start(_ show: ShowStateView?) -> ShellCommand { (show?.warnings ?? []).isEmpty ? .showStart : .showStartAnyway }

    /// What there is to know before START, in a line; nil when there is
    /// nothing, and once the show runs.
    public static func before(_ show: ShowStateView?, _ showState: String?) -> String? {
        guard of(showState) == .start, let warnings = show?.warnings, let first = warnings.first else { return nil }
        return warnings.count == 1 ? first : "\(first), and \(warnings.count - 1) more"
    }
}

extension MediaDesk {
    /// Files in the place of missing ones (`MissingFiles.pairs`); why one of
    /// them is not, if any is not. All that were found go in as one change.
    public func find(_ picked: [URL], for asked: String, model: ShellModel) async -> String? {
        let pairs = MissingFiles.pairs(picked, for: asked, in: model.show)
        var found: [ShellCommand.FoundFile] = []
        var not: String?
        for (file, at) in pairs {
            let (there, why) = await fetch(at, sound: file.kind == "audio", model: model)
            if let there { found.append(.init(assetId: file.id, file: there, name: MediaFiles.name(at))) }
            not = not ?? why
        }
        // It may have taken a while: some may be there by now.
        found.removeAll { f in MissingFiles.of(f.assetId, model.show) == nil }
        if !found.isEmpty { await model.runSequence([.assetSet(files: found)]) }
        return not
    }
}
