import Foundation
import RFMobile

/// Bridge to the Rust viewer core (`crates/mobile`). One per process.
///
/// Events and video frames arrive on background threads: events are decoded
/// here and delivered on the main actor; frames go straight to the session's
/// decoder (which is thread-safe) to keep latency low.
final class Core {
    static let shared = Core()
    static let defaultServer = "wss://connect.remoteferry.com/ws"

    /// Main-actor handler for engine events.
    var onEvent: ((CoreEvent) -> Void)?
    /// Called on a background thread with each H.264 access unit (Annex-B).
    var onFrame: ((String, Data, UInt32, Bool) -> Void)?

    private var started = false

    func start(server: String, deviceName: String) {
        guard !started else { return }
        started = true
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("RemoteFerry", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // Not backed up to iCloud: the device key belongs to this device only.
        var url = dir
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)

        let ctx = Unmanaged.passUnretained(self).toOpaque()
        _ = rf_start(server, dir.path, deviceName, { ctx, json in
            guard let ctx, let json else { return }
            let core = Unmanaged<Core>.fromOpaque(ctx).takeUnretainedValue()
            let data = Data(bytes: json, count: strlen(json))
            guard let event = CoreEvent(json: data) else { return }
            DispatchQueue.main.async { core.onEvent?(event) }
        }, { ctx, session, bytes, len, ts, key in
            guard let ctx, let session, let bytes else { return }
            let core = Unmanaged<Core>.fromOpaque(ctx).takeUnretainedValue()
            core.onFrame?(String(cString: session), Data(bytes: bytes, count: len), ts, key != 0)
        }, ctx)
    }

    @discardableResult
    func connect(id: String, password: String) -> Bool {
        rf_connect(id, password) == 0
    }

    func send(_ session: String, _ message: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: message),
              let text = String(data: data, encoding: .utf8) else { return }
        rf_send(session, text)
    }

    func requestKeyframe(_ session: String) {
        rf_request_keyframe(session)
    }

    func close(_ session: String) {
        rf_close(session)
    }

    /// Ask which devices are online; the answer comes as `.presence`.
    @discardableResult
    func presence(_ ids: [String]) -> Bool {
        !ids.isEmpty && rf_presence(ids.joined(separator: ",")) == 1
    }

    /// `123456789` -> `123 456 789`; nil if not a valid ID.
    static func formatId(_ id: String) -> String? {
        guard let p = rf_format_id(id) else { return nil }
        defer { rf_free_string(p) }
        return String(cString: p)
    }
}

/// The events the app uses (see `crates/mobile/src/lib.rs`).
enum CoreEvent {
    case status(state: String, id: UInt32?)
    case offer(session: String, target: UInt32, hostName: String, hostOS: String)
    case failed(target: UInt32, reason: String, retryAfter: Int)
    case closed(session: String, reason: String)
    case peerState(session: String, state: String)
    case channelOpen(session: String)
    case control(session: String, message: [String: Any])
    case presence(online: Set<String>)

    init?(json: Data) {
        guard let o = (try? JSONSerialization.jsonObject(with: json)) as? [String: Any],
              let type = o["type"] as? String else { return nil }
        let session = o["session"] as? String ?? ""
        switch type {
        case "status":
            self = .status(state: o["state"] as? String ?? "offline", id: (o["id"] as? NSNumber)?.uint32Value)
        case "viewer_offer":
            self = .offer(session: session, target: (o["target"] as? NSNumber)?.uint32Value ?? 0,
                          hostName: o["host_name"] as? String ?? "", hostOS: o["host_os"] as? String ?? "")
        case "viewer_failed":
            self = .failed(target: (o["target"] as? NSNumber)?.uint32Value ?? 0,
                           reason: o["reason"] as? String ?? "server_error",
                           retryAfter: (o["retry_after_secs"] as? NSNumber)?.intValue ?? 0)
        case "viewer_closed":
            self = .closed(session: session, reason: o["reason"] as? String ?? "closed")
        case "peer_state":
            self = .peerState(session: session, state: o["state"] as? String ?? "")
        case "channel_open":
            self = .channelOpen(session: session)
        case "control":
            guard let msg = o["msg"] as? [String: Any] else { return nil }
            self = .control(session: session, message: msg)
        case "presence":
            let ids = (o["online"] as? [NSNumber] ?? []).map { String(format: "%09u", $0.uint32Value) }
            self = .presence(online: Set(ids))
        default:
            return nil
        }
    }
}
