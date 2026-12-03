import SwiftUI
import UIKit

/// App state: connection status, contacts, the password request and the
/// running session.
@MainActor
final class AppModel: ObservableObject {
    @Published var status = "connecting"          // connecting | online | offline
    @Published var contacts: [Contact] = []
    @Published var passwordRequest: PasswordRequest?
    @Published var session: RemoteSession?
    @Published var alert: String?
    @Published var showGestures = !Prefs.seenGestures
    /// IDs known to be online; nil when the server cannot tell.
    @Published var online: Set<String>?
    private var presenceTimer: Timer?

    private let store = ContactStore()
    /// The connect attempt waiting for the host (target ID -> request).
    private var connecting: PasswordRequest?

    struct PasswordRequest: Identifiable, Equatable {
        let id: String              // device ID, digits only
        var name: String
        var password = ""
        var remember = true
        var busy = false
        var error: String?
    }

    init() {
        contacts = store.load()
        let core = Core.shared
        core.onEvent = { [weak self] in self?.handle($0) }
        core.onFrame = { [weak self] session, data, ts, key in
            // Background thread: hand the frame straight to the decoder.
            self?.decoder(for: session)?.decode(data, rtpTimestamp: ts, keyframe: key)
        }
        let server = Prefs.server.isEmpty ? Core.defaultServer : Prefs.server
        core.start(server: server, deviceName: UIDevice.current.name)
    }

    // Read from the frame thread: the decoder is set once per session.
    nonisolated(unsafe) private var decoders: [String: VideoDecoder] = [:]
    private let decodersLock = NSLock()
    nonisolated private func decoder(for session: String) -> VideoDecoder? {
        decodersLock.lock(); defer { decodersLock.unlock() }
        return decoders[session]
    }
    private func setDecoder(_ d: VideoDecoder?, for session: String) {
        decodersLock.lock(); defer { decodersLock.unlock() }
        decoders[session] = d
    }

    // MARK: - Connecting

    /// Normalize what the user typed or pasted; nil if it is not an ID.
    static func normalize(_ input: String) -> String? {
        let digits = input.filter(\.isNumber)
        return Core.formatId(digits) != nil ? digits : nil
    }

    func name(for id: String) -> String {
        contacts.first { $0.id == id }?.name ?? (Core.formatId(id) ?? id)
    }

    /// Start a connection: always through the password sheet (prefilled when saved).
    func requestConnect(_ input: String) {
        guard let id = Self.normalize(input) else {
            alert = "L'ID deve avere 9 cifre."
            return
        }
        let saved = PasswordVault.get(id)
        passwordRequest = PasswordRequest(id: id, name: name(for: id), password: saved ?? "", remember: true)
    }

    func submitPassword() {
        guard var req = passwordRequest, !req.password.isEmpty else { return }
        req.busy = true
        req.error = nil
        passwordRequest = req
        connecting = req
        if !Core.shared.connect(id: req.id, password: req.password) {
            req.busy = false
            req.error = "ID non valido."
            passwordRequest = req
            connecting = nil
        }
    }

    func cancelPassword() {
        passwordRequest = nil
        connecting = nil
    }

    // MARK: - Presence

    /// Ask the server which contacts are online; repeated every 30 s.
    func refreshPresence() {
        if presenceTimer == nil {
            presenceTimer = Timer.scheduledTimer(withTimeInterval: 30, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.refreshPresence() }
            }
        }
        guard session == nil, !inBackground else { return }
        if !Core.shared.presence(contacts.map(\.id)) && contacts.isEmpty == false { online = nil }
    }

    // MARK: - Contacts

    func toggleFavorite(_ id: String) {
        guard let i = contacts.firstIndex(where: { $0.id == id }) else { return }
        contacts[i].favorite.toggle()
        if contacts[i].favorite { contacts[i].saved = true }
        store.save(contacts)
    }

    func addContact(id input: String, name: String) -> Bool {
        guard let id = Self.normalize(input) else { return false }
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        if let i = contacts.firstIndex(where: { $0.id == id }) {
            contacts[i].saved = true
            if !trimmed.isEmpty { contacts[i].name = trimmed }
        } else {
            contacts.append(Contact(id: id, name: trimmed.isEmpty ? (Core.formatId(id) ?? id) : trimmed, saved: true))
        }
        store.save(contacts)
        return true
    }

    func remove(_ id: String) {
        contacts.removeAll { $0.id == id }
        PasswordVault.remove(id)
        store.save(contacts)
    }

    func rename(_ id: String, to name: String) {
        guard let i = contacts.firstIndex(where: { $0.id == id }) else { return }
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        contacts[i].name = trimmed
        contacts[i].saved = true
        store.save(contacts)
    }

    private func recordRecent(id: String, hostName: String) {
        if let i = contacts.firstIndex(where: { $0.id == id }) {
            contacts[i].lastUsed = Date()
            contacts[i].connections += 1
            // Keep a name the user chose; replace only the bare ID.
            if contacts[i].name == Core.formatId(id), !hostName.isEmpty { contacts[i].name = hostName }
        } else {
            contacts.append(Contact(id: id, name: hostName.isEmpty ? (Core.formatId(id) ?? id) : hostName,
                                    lastUsed: Date(), connections: 1))
        }
        store.save(contacts)
    }

    // MARK: - Session

    func endSession() {
        guard let s = session else { return }
        s.releaseAll()
        Core.shared.close(s.id)
        finish(s.id)
    }

    private func finish(_ sessionId: String) {
        guard let s = session, s.id == sessionId else { return }
        s.stop()
        setDecoder(nil, for: sessionId)
        session = nil
    }

    // MARK: - Background

    private var inBackground = false
    private var backgroundTask: UIBackgroundTaskIdentifier = .invalid
    /// A session lost while in the background: reconnect when the app is back.
    private var reconnectTarget: String?

    func scenePhase(_ phase: ScenePhase) {
        switch phase {
        case .background:
            inBackground = true
            // Without Picture in Picture iOS gives about 30 seconds before suspending.
            if session != nil, backgroundTask == .invalid {
                backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "session") { [weak self] in
                    self?.endBackgroundTask()
                }
            }
        case .active:
            inBackground = false
            endBackgroundTask()
            refreshPresence()
            session?.refresh()
            if let target = reconnectTarget {
                reconnectTarget = nil
                if let pw = PasswordVault.get(target) {
                    let req = PasswordRequest(id: target, name: name(for: target), password: pw, remember: true)
                    connecting = req
                    Core.shared.connect(id: target, password: pw)
                } else {
                    requestConnect(target)
                }
            }
        default:
            break
        }
    }

    private func endBackgroundTask() {
        if backgroundTask != .invalid {
            UIApplication.shared.endBackgroundTask(backgroundTask)
            backgroundTask = .invalid
        }
    }

    func gesturesSeen() {
        Prefs.seenGestures = true
        showGestures = false
    }

    // MARK: - Events

    private func handle(_ event: CoreEvent) {
        switch event {
        case let .status(state, _):
            status = state
            if state == "online" { refreshPresence() }

        case let .presence(ids):
            online = ids

        case let .offer(sessionId, target, hostName, hostOS):
            let id = String(format: "%09u", target)
            if let req = connecting, req.id == id {
                if req.remember { PasswordVault.set(id, req.password) } else { PasswordVault.remove(id) }
            }
            connecting = nil
            passwordRequest = nil
            recordRecent(id: id, hostName: hostName)
            let s = RemoteSession(id: sessionId, target: id, name: name(for: id), hostOS: hostOS)
            setDecoder(s.decoder, for: sessionId)
            session = s

        case let .failed(target, reason, retry):
            let id = String(format: "%09u", target)
            let text = Self.failureText(reason, retry: retry)
            if var req = passwordRequest, req.id == id {
                req.busy = false
                req.error = text
                if reason == "wrong_password" { req.password = "" }
                passwordRequest = req
            } else {
                alert = text
            }
            connecting = nil

        case let .closed(sessionId, reason):
            guard let s = session, s.id == sessionId else { return }
            finish(sessionId)
            if inBackground, reason != "closed_by_viewer", reason != "closed_by_host" {
                reconnectTarget = s.target
                return
            }
            switch reason {
            case "closed_by_viewer": break
            case "closed_by_host": alert = "Il partner ha chiuso la sessione."
            default: alert = "Connessione persa."
            }

        case let .peerState(sessionId, state):
            guard let s = session, s.id == sessionId else { return }
            if state == "failed" {
                Core.shared.close(sessionId)
                finish(sessionId)
                if inBackground { reconnectTarget = s.target } else { alert = "Connessione persa." }
            } else {
                s.peerState = state
            }

        case let .channelOpen(sessionId):
            session.flatMap { $0.id == sessionId ? $0 : nil }?.channelOpened()

        case let .control(sessionId, msg):
            session.flatMap { $0.id == sessionId ? $0 : nil }?.control(msg)
        }
    }

    static func failureText(_ reason: String, retry: Int) -> String {
        switch reason {
        case "wrong_password": return "Password errata."
        case "too_many_attempts":
            return retry > 0 ? "Troppi tentativi. Riprova tra \(Self.duration(retry))." : "Troppi tentativi. Riprova più tardi."
        case "busy": return "Il dispositivo ha già una sessione in corso."
        case "rejected": return "Il partner ha rifiutato la connessione."
        case "offline": return "Il dispositivo non è online."
        case "rate_limited": return "Troppe richieste. Riprova tra poco."
        case "timeout": return "Il dispositivo non risponde."
        case "webrtc_error": return "Impossibile avviare il video. Riprova."
        case "version_mismatch", "protocol_error": return "Versioni incompatibili: aggiorna RemoteFerry sul computer."
        default: return "Connessione non riuscita."
        }
    }

    private static func duration(_ s: Int) -> String {
        s < 90 ? "\(s) secondi" : "\((s + 59) / 60) minuti"
    }
}
