import SwiftUI
import UIKit

/// One running viewer session: the control channel, input to the host and
/// what the toolbar shows.
@MainActor
final class RemoteSession: ObservableObject, Identifiable {
    let id: String
    let target: String
    let name: String
    let hostOS: String
    let decoder = VideoDecoder()

    @Published var peerState = "connecting"
    @Published var receiving = false
    @Published var videoSize = CGSize.zero
    @Published var stats = ""
    @Published var statsOK = true
    @Published var monitors: [String] = []
    @Published var activeMonitor = 0
    @Published var warning: String?
    @Published var quality = Prefs.quality { didSet { Prefs.quality = quality; send(["t": "quality", "m": quality]) } }
    @Published var showPointer = Prefs.showPointer { didSet { Prefs.showPointer = showPointer } }
    @Published var fill = Prefs.fillScreen { didSet { Prefs.fillScreen = fill } }
    /// Pointer position, normalized to the remote screen (0...1).
    @Published var pointer = CGPoint(x: 0.5, y: 0.5)
    /// Ctrl / Alt / Cmd / Shift latched from the special keys row.
    @Published var latched: Set<String> = []

    /// Chat with the person at the remote computer (hosts from 0.1.6).
    @Published var chatAvailable = false
    @Published var chat: [ChatLine] = []
    @Published var chatOpen = false { didSet { if chatOpen { unread = 0 } } }
    @Published var unread = 0
    /// Clipboard sync (hosts from 0.1.7 announce it with `caps.clip`).
    @Published var clipAvailable = false
    @Published var clipSync = Prefs.clipSync {
        didSet {
            Prefs.clipSync = clipSync
            if clipAvailable { send(["t": "clipsync", "on": clipSync]) }
        }
    }
    /// A short note over the session ("Testo copiato dal computer remoto").
    @Published var toast: String?
    private var toastTask: Task<Void, Never>?

    /// The host types whole strings (`tx`), announced in its `caps`.
    private var textSupported = false
    private var pressedKeys: Set<String> = []
    private var pressedButtons: Set<Int> = []

    init(id: String, target: String, name: String, hostOS: String) {
        self.id = id
        self.target = target
        self.name = name
        self.hostOS = hostOS
        decoder.onSize = { [weak self] in self?.videoSize = $0 }
        decoder.onFirstFrame = { [weak self] in self?.receiving = true }
        let sid = id
        decoder.onNeedKeyframe = { Core.shared.requestKeyframe(sid) }
    }

    func stop() {
        receiving = false
    }

    // MARK: - Control channel

    func channelOpened() {
        send(["t": "hello"])
        send(["t": "quality", "m": quality])
        send(["t": "kf"])
    }

    func control(_ msg: [String: Any]) {
        switch msg["t"] as? String {
        case "stats":
            let fps = (msg["fps"] as? NSNumber)?.intValue ?? 0
            let kbps = (msg["kbps"] as? NSNumber)?.doubleValue ?? 0
            let mbps = kbps / 1000
            var text = "\(fps) fps · " + (mbps < 10 ? String(format: "%.1f", mbps) : String(format: "%.0f", mbps))
                .replacingOccurrences(of: ".", with: ",") + " Mbit/s"
            if let rtt = (msg["rtt"] as? NSNumber)?.intValue {
                text += " · \(rtt) ms"
                statsOK = rtt < 150
            }
            stats = text
        case "monitors":
            let list = msg["list"] as? [[String: Any]] ?? []
            monitors = list.map { m in
                let w = (m["width"] as? NSNumber)?.intValue ?? 0
                let h = (m["height"] as? NSNumber)?.intValue ?? 0
                return w > 0 ? "\(m["name"] as? String ?? "Monitor") – \(w)×\(h)" : (m["name"] as? String ?? "Monitor")
            }
            activeMonitor = (msg["active"] as? NSNumber)?.intValue ?? 0
        case "caps":
            let caps = msg["caps"] as? [String: Any] ?? msg
            textSupported = (caps["text"] as? Bool) == true
            chatAvailable = (caps["chat"] as? Bool) == true
            clipAvailable = (caps["clip"] as? Bool) == true
            if clipAvailable && clipSync { send(["t": "clipsync", "on": true]) }
        case "chat":
            let text = (msg["text"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { break }
            chatAvailable = true
            chat.append(ChatLine(text: text, mine: false))
            if !chatOpen {
                unread += 1
                show("\(name): \(text)")
            }
        case "clip":
            guard clipSync, let text = msg["text"] as? String, !text.isEmpty else { break }
            UIPasteboard.general.string = text
            show("Testo copiato dal computer remoto")
        case "error":
            switch msg["code"] as? String {
            case "screen_permission": warning = "Sul computer remoto manca il permesso di registrazione dello schermo."
            case "input_permission": warning = "Sul computer remoto manca il permesso di accessibilità: mouse e tastiera non funzionano."
            case "capture_failed": warning = "Il computer remoto non riesce a catturare lo schermo."
            default: break
            }
        default:
            break
        }
    }

    // MARK: - Chat and clipboard

    func sendChat(_ raw: String) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let capped = String(text.prefix(2000))
        send(["t": "chat", "text": capped])
        chat.append(ChatLine(text: capped, mine: true))
    }

    /// Puts this device's copied text on the remote computer's clipboard.
    /// Reading the pasteboard here is the user's own tap, so iOS allows it.
    func sendClipboard() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else {
            show("Negli appunti non c'è testo da inviare")
            return
        }
        guard text.utf8.count <= 48 * 1024 else {
            show("Il testo negli appunti è troppo lungo (max 48 KB)")
            return
        }
        send(["t": "clip", "text": text])
        show(hostOS == "macos" ? "Appunti inviati: incolla con Cmd+V" : "Appunti inviati: incolla con Ctrl+V")
    }

    func show(_ text: String) {
        toast = text
        toastTask?.cancel()
        toastTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled else { return }
            self?.toast = nil
        }
    }

    func selectMonitor(_ i: Int) {
        send(["t": "mon", "i": i])
    }

    func refresh() {
        decoder.reset()
    }

    private func send(_ msg: [String: Any]) {
        Core.shared.send(id, msg)
    }

    // MARK: - Mouse

    func move(to p: CGPoint) {
        pointer = CGPoint(x: min(max(p.x, 0), 1), y: min(max(p.y, 0), 1))
        send(["t": "mm", "x": Double(pointer.x), "y": Double(pointer.y)])
    }

    /// 0 left, 1 middle, 2 right (DOM numbering, as the desktop viewer).
    func button(_ b: Int, down: Bool) {
        if down { pressedButtons.insert(b) } else { pressedButtons.remove(b) }
        send(["t": "mb", "b": b, "d": down])
    }

    func click(_ b: Int = 0) {
        withLatched {
            button(b, down: true)
            button(b, down: false)
        }
    }

    /// In notches; positive = down / right.
    func wheel(dx: Int, dy: Int) {
        guard dx != 0 || dy != 0 else { return }
        send(["t": "wh", "dx": dx, "dy": dy])
    }

    // MARK: - Keyboard

    func key(_ code: String, down: Bool) {
        if down { pressedKeys.insert(code) } else { pressedKeys.remove(code) }
        send(["t": "k", "c": code, "d": down])
    }

    /// Press and release, with any latched modifiers held around it.
    func tap(_ code: String, shift: Bool = false) {
        withLatched {
            if shift { key("ShiftLeft", down: true) }
            key(code, down: true)
            key(code, down: false)
            if shift { key("ShiftLeft", down: false) }
        }
    }

    func toggleLatch(_ code: String) {
        if latched.contains(code) { latched.remove(code) } else { latched.insert(code) }
    }

    /// Ctrl+Alt+Canc (on a Mac host: the closest useful thing is Cmd+Opt+Esc).
    func ctrlAltDel() {
        let keys = hostOS == "macos" ? ["MetaLeft", "AltLeft", "Escape"] : ["ControlLeft", "AltLeft", "Delete"]
        keys.forEach { key($0, down: true) }
        keys.reversed().forEach { key($0, down: false) }
    }

    /// Type text from the on-screen keyboard.
    /// A host that announces `text` types whole strings with its own layout,
    /// accents included; older hosts get one key at a time. Enter and Tab stay
    /// keys, and so does everything while Ctrl/Alt/Cmd are latched (shortcuts).
    func type(_ text: String) {
        guard textSupported, latched.isEmpty else {
            for ch in text {
                if let (code, shift) = KeyMap.code(for: ch) { tap(code, shift: shift) }
            }
            return
        }
        var run = ""
        func flush() {
            while !run.isEmpty {
                let chunk = String(run.prefix(2000))
                send(["t": "tx", "s": chunk])
                run.removeFirst(chunk.count)
            }
        }
        for ch in text {
            switch ch {
            case "\n", "\r", "\r\n": flush(); tap("Enter", shift: false)
            case "\t": flush(); tap("Tab", shift: false)
            default: run.append(ch)
            }
        }
        flush()
    }

    private func withLatched(_ body: () -> Void) {
        let mods = latched.sorted()
        mods.forEach { key($0, down: true) }
        body()
        mods.reversed().forEach { key($0, down: false) }
        if !mods.isEmpty { latched.removeAll() }
    }

    func releaseAll() {
        pressedKeys.forEach { send(["t": "k", "c": $0, "d": false]) }
        pressedButtons.forEach { send(["t": "mb", "b": $0, "d": false]) }
        pressedKeys.removeAll()
        pressedButtons.removeAll()
        latched.removeAll()
    }
}

/// Characters from the iOS keyboard to `KeyboardEvent.code` (physical keys).
/// The host's own layout turns them into characters, as on the desktop: with a
/// US or Italian layout on the host, letters, digits, space and the common
/// punctuation come out right.
enum KeyMap {
    static func code(for ch: Character) -> (String, Bool)? {
        switch ch {
        case "\n", "\r": return ("Enter", false)
        case "\t": return ("Tab", false)
        case " ": return ("Space", false)
        default: break
        }
        guard let scalar = ch.unicodeScalars.first, ch.unicodeScalars.count == 1 else { return nil }
        let c = Character(scalar)
        if c.isASCII, c.isLetter {
            return ("Key" + String(c).uppercased(), c.isUppercase)
        }
        if c.isASCII, c.isNumber { return ("Digit\(c)", false) }
        return us[c]
    }

    private static let us: [Character: (String, Bool)] = [
        "-": ("Minus", false), "_": ("Minus", true), "=": ("Equal", false), "+": ("Equal", true),
        "[": ("BracketLeft", false), "{": ("BracketLeft", true), "]": ("BracketRight", false), "}": ("BracketRight", true),
        "\\": ("Backslash", false), "|": ("Backslash", true), ";": ("Semicolon", false), ":": ("Semicolon", true),
        "'": ("Quote", false), "\"": ("Quote", true), ",": ("Comma", false), "<": ("Comma", true),
        ".": ("Period", false), ">": ("Period", true), "/": ("Slash", false), "?": ("Slash", true),
        "`": ("Backquote", false), "~": ("Backquote", true),
        "!": ("Digit1", true), "@": ("Digit2", true), "#": ("Digit3", true), "$": ("Digit4", true),
        "%": ("Digit5", true), "^": ("Digit6", true), "&": ("Digit7", true), "*": ("Digit8", true),
        "(": ("Digit9", true), ")": ("Digit0", true),
    ]

    /// Hardware keyboard (iPad / Magic Keyboard): HID usage -> code.
    static func code(forHID usage: UIKeyboardHIDUsage) -> String? {
        let u = usage.rawValue
        switch u {
        case 0x04...0x1D: return "Key" + String(UnicodeScalar(UInt8(0x41 + u - 0x04)))
        case 0x1E...0x26: return "Digit\(u - 0x1D)"
        case 0x27: return "Digit0"
        case 0x3A...0x45: return "F\(u - 0x39)"
        default: break
        }
        return hid[u]
    }

    private static let hid: [Int: String] = [
        0x28: "Enter", 0x29: "Escape", 0x2A: "Backspace", 0x2B: "Tab", 0x2C: "Space", 0x2D: "Minus",
        0x2E: "Equal", 0x2F: "BracketLeft", 0x30: "BracketRight", 0x31: "Backslash", 0x32: "IntlHash",
        0x33: "Semicolon", 0x34: "Quote", 0x35: "Backquote", 0x36: "Comma", 0x37: "Period", 0x38: "Slash",
        0x39: "CapsLock", 0x46: "PrintScreen", 0x47: "ScrollLock", 0x48: "Pause", 0x49: "Insert",
        0x4A: "Home", 0x4B: "PageUp", 0x4C: "Delete", 0x4D: "End", 0x4E: "PageDown", 0x4F: "ArrowRight",
        0x50: "ArrowLeft", 0x51: "ArrowDown", 0x52: "ArrowUp", 0x64: "IntlBackslash",
        0xE0: "ControlLeft", 0xE1: "ShiftLeft", 0xE2: "AltLeft", 0xE3: "MetaLeft",
        0xE4: "ControlRight", 0xE5: "ShiftRight", 0xE6: "AltRight", 0xE7: "MetaRight",
    ]
}

/// One chat message in a session.
struct ChatLine: Identifiable, Equatable {
    let id = UUID()
    let text: String
    let mine: Bool
    let time = Date()
}
