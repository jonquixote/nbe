import NBEShell
import SwiftUI

/// A board button in its role's colour: outlined, or solid while its state
/// is on. Board v3's controls (`OperateBoard`, `OperateZones`) use it; the
/// Board v2 operate controls it once styled were replaced by them.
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
