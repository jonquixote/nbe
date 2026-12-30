import NBEClient
import NBEProtocol
import NBEShell
import SwiftUI

// The small picture on a scene's tile (v0.4.46 row 76): the scene as a monitor
// last showed it, and until one has, where its elements are.

/// What the monitors have shown of each scene, kept while the show is open.
@MainActor
final class SceneShots: ObservableObject {
    @Published private(set) var shots: [String: CGImage] = [:]
    private var last: [ThumbBus: String] = [:]

    static let every = 2.0

    /// Told `every` so often what a monitor shows. A scene counts once it was
    /// there the last time too: a transition into it is over by then.
    func look(_ bus: ThumbBus, item: String?, picture: BusPicture) {
        defer { last[bus] = item }
        guard let item, last[bus] == item, case .image(let image) = picture else { return }
        shots[item] = image
    }

    /// Another show.
    func forget() { (shots, last) = ([:], [:]) }
}

struct ScenePicture: View, Equatable {
    let scene: ShowStateView.Scene?
    /// For the names and the files its elements are of.
    let show: ShowStateView?
    let shot: CGImage?
    let height: Double

    nonisolated static func == (a: ScenePicture, b: ScenePicture) -> Bool {
        a.scene == b.scene && a.shot === b.shot && a.height == b.height && a.show?.files == b.show?.files && a.show?.media == b.show?.media
    }

    var body: some View {
        let size = CGSize(width: height * 16 / 9, height: height)
        ZStack(alignment: .topLeading) {
            Color.black
            if let shot {
                Image(decorative: shot, scale: 1).resizable().interpolation(.medium).aspectRatio(contentMode: .fill).frame(width: size.width, height: size.height)
            } else {
                ForEach(Array(ScenePlan.pieces(scene, show: show).enumerated()), id: \.offset) { _, piece in
                    let w = piece.box.w * size.width, h = piece.box.h * size.height
                    ZStack {
                        Rectangle().fill(Color(white: piece.fills ? 0.16 : 0.27))
                        Rectangle().strokeBorder(Color(white: piece.fills ? 0.2 : 0.42), lineWidth: 0.75)
                        Image(systemName: piece.symbol).font(.system(size: max(5, min(w, h) * 0.42))).foregroundStyle(Color(white: 0.72))
                    }
                    .frame(width: w, height: h).offset(x: piece.box.x * size.width, y: piece.box.y * size.height)
                }
            }
        }
        .frame(width: size.width, height: size.height, alignment: .topLeading)
        .clipShape(RoundedRectangle(cornerRadius: 3))
        .overlay { RoundedRectangle(cornerRadius: 3).strokeBorder(.white.opacity(0.14), lineWidth: 0.75) }
        .accessibilityHidden(true)
    }
}
