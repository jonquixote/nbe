import CryptoKit
import Foundation
import WebKit

/// The key WebKit locks a site's own stored keys with. Left to itself WebKit
/// keeps one in this Mac's keychain, and macOS asks for the login password
/// there whenever the helper has been built again: a question behind every
/// window, with the page stopped until it is answered (2026-12-22: the first
/// news site opened, apnews.com, stopped the helper for good). Kept instead in
/// a file only this user reads, as the sites' cookies on this Mac are.
@available(macOS 14.4, *)
final class PageKey: NSObject {
    private static let bytes = 16
    static let file = URL.applicationSupportDirectory.appending(path: "show.nbe.page/page.key")

    private let file: URL
    private lazy var kept: Data = read() ?? make()

    init(file: URL) { self.file = file }

    var key: Data { kept }

    /// Every page and service worker of `web` asks here. The data store holds
    /// its delegate weakly: keep this for as long as the page.
    @MainActor func serve(_ web: WKWebView) {
        let sel = NSSelectorFromString("set_delegate:")
        let store = web.configuration.websiteDataStore
        if store.responds(to: sel) { store.perform(sel, with: self) }
    }

    /// WebKit's question to a data store's delegate, by the name it asks.
    @objc(webCryptoMasterKey:) func webCryptoMasterKey(_ answer: @escaping (NSData?) -> Void) { answer(kept as NSData) }

    private func read() -> Data? { (try? Data(contentsOf: file)).flatMap { $0.count == Self.bytes ? $0 : nil } }

    private func make() -> Data {
        let made = SymmetricKey(size: .bits128).withUnsafeBytes { Data($0) }
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        if !FileManager.default.createFile(atPath: file.path, contents: made, attributes: [.posixPermissions: 0o600]) {
            note("the sites' key was not kept: what they store with it lasts until the page closes")
        }
        return made
    }
}
