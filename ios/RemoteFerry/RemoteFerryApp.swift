import AVFoundation
import SwiftUI

@main
struct RemoteFerryApp: App {
    @StateObject private var model = AppModel()
    @Environment(\.scenePhase) private var phase

    init() {
        // Picture in Picture needs an active playback audio session (nothing is played).
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback, options: [.mixWithOthers])
        try? AVAudioSession.sharedInstance().setActive(true)
    }

    var body: some Scene {
        WindowGroup {
            HomeView()
                .environmentObject(model)
                .sheet(isPresented: Binding(get: { model.passwordRequest != nil },
                                            set: { if !$0 { model.cancelPassword() } })) {
                    PasswordSheet().environmentObject(model)
                }
                .fullScreenCover(item: $model.session) { session in
                    SessionView(session: session).environmentObject(model)
                }
                .fullScreenCover(isPresented: $model.showGestures) {
                    GesturesView().environmentObject(model)
                }
                .alert(model.alert ?? "", isPresented: Binding(get: { model.alert != nil },
                                                               set: { if !$0 { model.alert = nil } })) {
                    Button("OK", role: .cancel) {}
                }
                .tint(Theme.brand)
        }
        .onChange(of: phase) { _, p in model.scenePhase(p) }
    }
}
