import SwiftUI
import UIKit

/// Colors of the approved design (desktop and iOS canvases), light and dark.
enum Theme {
    static let brand = Color(hex: 0xC2541C)        // buttons, white text on it
    static let accent = Color(hex: 0xEF7F45)

    static let header = dynamic(light: 0x14213D, dark: 0x081020)
    static let background = dynamic(light: 0xF3F5F9, dark: 0x0D1526)
    static let surface = dynamic(light: 0xFFFFFF, dark: 0x151F35)
    static let border = dynamic(light: 0xE1E6EE, dark: 0x27344F)
    static let text = dynamic(light: 0x14213D, dark: 0xE8EDF6)
    static let muted = dynamic(light: 0x58677E, dark: 0xA3B2C8)
    static let input = dynamic(light: 0xF6F8FB, dark: 0x0F182B)
    static let chip = dynamic(light: 0xEEF1F6, dark: 0x0F182B)
    static let segmentOn = dynamic(light: 0xFFFFFF, dark: 0x26334F)
    static let avatarBackground = dynamic(light: 0xFDE7DA, dark: 0x33231C)
    static let avatarText = dynamic(light: 0xB04A17, dark: 0xF6A77A)
    static let link = dynamic(light: 0xB04A17, dark: 0xF6A77A)
    static let star = dynamic(light: 0xE0752F, dark: 0xF6A77A)
    static let ok = dynamic(light: 0x17804A, dark: 0x5FD99A)
    static let danger = dynamic(light: 0xB3261E, dark: 0xFF8A80)

    /// Session chrome (always dark, over the remote screen).
    static let bar = Color(hex: 0x14213D).opacity(0.95)
    static let barText = Color(hex: 0xE8EDF6)
    static let barMuted = Color(hex: 0xC8D3E4)
    static let key = Color(hex: 0x26334F)
    static let fkey = Color(hex: 0x1D2943)

    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    private static func dynamic(light: UInt32, dark: UInt32) -> Color {
        Color(UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) })
    }
}

extension UIColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255, alpha: alpha)
    }
}

extension Color {
    init(hex: UInt32) { self.init(UIColor(hex: hex)) }
}

/// A card as in the design: surface, 1 px border, 16 px radius.
struct Card<Content: View>: View {
    var padding: CGFloat = 16
    @ViewBuilder var content: Content
    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: 16))
            .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(Theme.border))
    }
}

struct SectionLabel: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text.uppercased())
            .font(.system(size: 12, weight: .bold))
            .tracking(0.9)
            .foregroundStyle(Theme.muted)
    }
}

struct PrimaryButtonStyle: ButtonStyle {
    var height: CGFloat = 52
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 16, weight: .bold))
            .foregroundStyle(.white)
            .padding(.horizontal, 18)
            .frame(minHeight: height)
            .background(Theme.brand.opacity(configuration.isPressed ? 0.85 : 1), in: RoundedRectangle(cornerRadius: 12))
    }
}

struct SecondaryButtonStyle: ButtonStyle {
    var height: CGFloat = 44
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 15, weight: .semibold))
            .foregroundStyle(Theme.text)
            .padding(.horizontal, 14)
            .frame(minHeight: height)
            .background(Theme.surface.opacity(configuration.isPressed ? 0.7 : 1), in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.border))
    }
}
