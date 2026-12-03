import Foundation
import Security

/// A device in Recenti / Rubrica.
struct Contact: Codable, Identifiable, Equatable {
    var id: String              // 9 digits, no spaces
    var name: String
    var favorite = false
    var saved = false           // in Rubrica (added or starred), not only recent
    var lastUsed: Date?
    var connections = 0
}

/// Contacts and recents, kept as JSON in Application Support.
final class ContactStore {
    private let url: URL

    init() {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("RemoteFerry", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        url = dir.appendingPathComponent("contacts.json")
    }

    func load() -> [Contact] {
        guard let data = try? Data(contentsOf: url) else { return [] }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return (try? decoder.decode([Contact].self, from: data)) ?? []
    }

    func save(_ contacts: [Contact]) {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        if let data = try? encoder.encode(contacts) {
            try? data.write(to: url, options: [.atomic, .completeFileProtection])
        }
    }
}

/// Remembered passwords, in the Keychain (this device only, not synced).
enum PasswordVault {
    private static let service = "com.remoteferry.app.password"

    static func get(_ id: String) -> String? {
        var query = base(id)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess,
              let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func set(_ id: String, _ password: String) {
        remove(id)
        var item = base(id)
        item[kSecValueData as String] = Data(password.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        SecItemAdd(item as CFDictionary, nil)
    }

    static func remove(_ id: String) {
        SecItemDelete(base(id) as CFDictionary)
    }

    private static func base(_ id: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: id]
    }
}

/// Small persisted preferences.
enum Prefs {
    private static let d = UserDefaults.standard

    static var seenGestures: Bool {
        get { d.bool(forKey: "seenGestures") }
        set { d.set(newValue, forKey: "seenGestures") }
    }
    static var showPointer: Bool {
        get { d.object(forKey: "showPointer") as? Bool ?? true }
        set { d.set(newValue, forKey: "showPointer") }
    }
    static var fillScreen: Bool {
        get { d.bool(forKey: "fillScreen") }
        set { d.set(newValue, forKey: "fillScreen") }
    }
    /// "trackpad" (default) or "direct".
    static var touchMode: String {
        get { d.string(forKey: "touchMode") ?? "trackpad" }
        set { d.set(newValue, forKey: "touchMode") }
    }
    /// "auto", "speed" or "smooth" (same values as the desktop viewer).
    static var quality: String {
        get { d.string(forKey: "quality") ?? "auto" }
        set { d.set(newValue, forKey: "quality") }
    }
    static var server: String {
        get { d.string(forKey: "server") ?? "" }
        set { d.set(newValue, forKey: "server") }
    }
    /// Clipboard sync with the remote computer (on unless turned off, like the desktop viewer).
    static var clipSync: Bool {
        get { d.object(forKey: "clipSync") as? Bool ?? true }
        set { d.set(newValue, forKey: "clipSync") }
    }
    static var pictureInPicture: Bool {
        get { d.object(forKey: "pip") as? Bool ?? true }
        set { d.set(newValue, forKey: "pip") }
    }
}
