import SwiftUI

/// Full-screen remote session: the remote screen plus a minimal toolbar
/// that collapses to a small tab.
struct SessionView: View {
    @EnvironmentObject var model: AppModel
    @ObservedObject var session: RemoteSession
    @State private var collapsed = false
    @State private var keyboard = false
    @State private var specialKeys = false
    @State private var zoomReset = 0
    @State private var confirmClose = false

    var body: some View {
        ZStack(alignment: .top) {
            RemoteScreen(session: session, keyboard: $keyboard, zoomResetToken: zoomReset)
                .ignoresSafeArea()

            if !session.receiving {
                VStack(spacing: 14) {
                    ProgressView().tint(.white).controlSize(.large)
                    Text("Connessione a \(session.name)…")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Theme.barText)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .allowsHitTesting(false)
            }

            VStack(spacing: 8) {
                if collapsed { collapsedTab } else { toolbar }
                if let warning = session.warning {
                    Text(warning)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Color(hex: 0x14213D))
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background(Color(hex: 0xFFE2B8), in: RoundedRectangle(cornerRadius: 10))
                        .onTapGesture { session.warning = nil }
                }
                if let toast = session.toast {
                    Text(toast)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Theme.barText)
                        .lineLimit(2)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background(Theme.bar, in: RoundedRectangle(cornerRadius: 10))
                        .padding(.horizontal, 16)
                        .transition(.opacity)
                        .onTapGesture {
                            if session.unread > 0 { session.chatOpen = true }
                            session.toast = nil
                        }
                }
            }
            .padding(.top, 6)
            .animation(.easeOut(duration: 0.2), value: session.toast)

            if specialKeys && !keyboard {
                VStack {
                    Spacer()
                    SpecialKeysBar(session: session, compact: false)
                }
                .ignoresSafeArea(edges: .bottom)
            }
        }
        .background(Color.black)
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .sheet(isPresented: $session.chatOpen) { ChatView(session: session) }
        .confirmationDialog("Chiudere la sessione con \(session.name)?", isPresented: $confirmClose, titleVisibility: .visible) {
            Button("Chiudi la sessione", role: .destructive) { model.endSession() }
            Button("Annulla", role: .cancel) {}
        }
    }

    private var collapsedTab: some View {
        Button { withAnimation(.snappy) { collapsed = false } } label: {
            HStack(spacing: 8) {
                Circle().fill(session.statsOK ? Color(hex: 0x3ECF7A) : Color(hex: 0xF0B45A)).frame(width: 7, height: 7)
                Text(session.name).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                Image(systemName: "chevron.down").font(.system(size: 12, weight: .bold))
            }
            .foregroundStyle(Theme.barText)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(Theme.bar, in: RoundedRectangle(cornerRadius: 14))
        }
        .accessibilityLabel("Mostra la barra dei comandi")
    }

    private var toolbar: some View {
        ViewThatFits(in: .horizontal) {
            toolbarRow(full: true)
            toolbarRow(full: false)
            ScrollView(.horizontal, showsIndicators: false) { toolbarRow(full: false) }
        }
    }

    private func toolbarRow(full: Bool) -> some View {
        HStack(spacing: 4) {
            barButton("chevron.up", "Riduci la barra") { withAnimation(.snappy) { collapsed = true } }
            barButton("keyboard", "Tastiera", active: keyboard) { keyboard.toggle() }
            barButton("command", "Tasti speciali", active: specialKeys) { specialKeys.toggle() }
            if session.monitors.count > 1 {
                Menu {
                    ForEach(Array(session.monitors.enumerated()), id: \.offset) { i, name in
                        Button { session.selectMonitor(i) } label: {
                            if i == session.activeMonitor { Label(name, systemImage: "checkmark") } else { Text(name) }
                        }
                    }
                } label: {
                    barIcon("display", badge: "\(session.activeMonitor + 1)")
                }
                .accessibilityLabel("Monitor \(session.activeMonitor + 1) di \(session.monitors.count)")
            }
            Menu {
                Toggle("Mostra il puntatore", isOn: $session.showPointer)
                Toggle("Riempi lo schermo", isOn: $session.fill)
                Button("Ripristina lo zoom", systemImage: "arrow.down.right.and.arrow.up.left") { zoomReset += 1 }
                Button("Aggiorna l'immagine", systemImage: "arrow.clockwise") { session.refresh() }
                if session.clipAvailable {
                    Section("Appunti") {
                        Toggle("Appunti condivisi", isOn: $session.clipSync)
                        Button("Invia i miei appunti", systemImage: "doc.on.clipboard") { session.sendClipboard() }
                    }
                }
            } label: {
                barIcon("viewfinder")
            }
            .accessibilityLabel("Vista: puntatore, bordi e appunti")
            if session.chatAvailable {
                Button { session.chatOpen = true } label: {
                    barIcon("bubble.left.and.bubble.right", badge: session.unread > 0 ? "\(min(session.unread, 9))" : nil)
                }
                .accessibilityLabel(session.unread > 0 ? "Chat, \(session.unread) messaggi non letti" : "Chat")
            }

            Rectangle().fill(.white.opacity(0.18)).frame(width: 1, height: 28).padding(.horizontal, 4)

            Menu {
                Picker("Qualità", selection: $session.quality) {
                    Text("Automatica").tag("auto")
                    Text("Velocità").tag("speed")
                    Text("Fluidità").tag("smooth")
                }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "waveform.path.ecg")
                    if full { Text(qualityName).lineLimit(1) }
                    Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold))
                }
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(.white.opacity(0.14), in: RoundedRectangle(cornerRadius: 11))
            }
            .accessibilityLabel("Qualità: \(qualityName)")

            if full, !session.stats.isEmpty {
                HStack(spacing: 6) {
                    Circle().fill(session.statsOK ? Color(hex: 0x3ECF7A) : Color(hex: 0xF0B45A)).frame(width: 7, height: 7)
                    Text(session.stats).font(Theme.mono(12)).foregroundStyle(Theme.barMuted).lineLimit(1)
                }
                .padding(.horizontal, 8)
                .accessibilityElement(children: .combine)
                .accessibilityLabel("Statistiche: \(session.stats)")
            }

            Button { confirmClose = true } label: {
                Image(systemName: "xmark").font(.system(size: 17, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 44, height: 44)
                    .background(Theme.brand, in: RoundedRectangle(cornerRadius: 11))
            }
            .accessibilityLabel("Chiudi la sessione")
        }
        .padding(6)
        .background(Theme.bar, in: RoundedRectangle(cornerRadius: 16))
        .shadow(color: .black.opacity(0.35), radius: 12, y: 6)
        .padding(.horizontal, 8)
    }

    private var qualityName: String {
        switch session.quality {
        case "speed": "Velocità"
        case "smooth": "Fluidità"
        default: "Automatica"
        }
    }

    private func barButton(_ icon: String, _ label: String, active: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) { barIcon(icon, active: active) }
            .accessibilityLabel(label)
            .accessibilityAddTraits(active ? .isSelected : [])
    }

    private func barIcon(_ icon: String, badge: String? = nil, active: Bool = false) -> some View {
        Image(systemName: icon)
            .font(.system(size: 18, weight: .medium))
            .foregroundStyle(Theme.barText)
            .frame(width: 44, height: 44)
            .background(active ? .white.opacity(0.14) : .clear, in: RoundedRectangle(cornerRadius: 11))
            .overlay(alignment: .bottomTrailing) {
                if let badge {
                    Text(badge).font(.system(size: 10, weight: .bold))
                        .foregroundStyle(Color(hex: 0x14213D))
                        .frame(minWidth: 15, minHeight: 15)
                        .background(Theme.accent, in: Capsule())
                        .offset(x: -3, y: -4)
                }
            }
    }
}

/// Ctrl, Alt, Cmd (latching), Esc, Tab, arrows, Ctrl+Alt+Canc and F1–F12.
struct SpecialKeysBar: View {
    @ObservedObject var session: RemoteSession
    /// Above the on-screen keyboard (transparent edges) or standalone.
    var compact: Bool

    var body: some View {
        VStack(spacing: 6) {
            ViewThatFits(in: .horizontal) {
                firstRow(spacers: true)
                ScrollView(.horizontal, showsIndicators: false) { firstRow(spacers: false) }
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(1...12, id: \.self) { n in
                        Button { session.tap("F\(n)") } label: {
                            Text("F\(n)").font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(Theme.barMuted)
                                .frame(minWidth: 52, minHeight: 44)
                                .background(Theme.fkey, in: RoundedRectangle(cornerRadius: 10))
                        }
                    }
                    key("Canc") { session.tap("Delete") }
                    key("Home") { session.tap("Home") }
                    key("Fine") { session.tap("End") }
                    key("Pag ↑") { session.tap("PageUp") }
                    key("Pag ↓") { session.tap("PageDown") }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity)
        .background(Color(hex: 0x14213D))
    }

    private func firstRow(spacers: Bool) -> some View {
            HStack(spacing: 6) {
                latch("Ctrl", "ControlLeft")
                latch("Alt", "AltLeft")
                latch(session.hostOS == "windows" ? "Win" : "Cmd", "MetaLeft")
                key("Esc") { session.tap("Escape") }
                key("Tab") { session.tap("Tab") }
                if spacers { Spacer(minLength: 0) }
                arrow("arrow.left", "Freccia sinistra", "ArrowLeft")
                arrow("arrow.up", "Freccia su", "ArrowUp")
                arrow("arrow.down", "Freccia giù", "ArrowDown")
                arrow("arrow.right", "Freccia destra", "ArrowRight")
                if spacers { Spacer(minLength: 0) }
                Button { session.ctrlAltDel() } label: {
                    Text(session.hostOS == "macos" ? "Cmd+Opt+Esc" : "Ctrl+Alt+Canc")
                        .font(.system(size: 14, weight: .bold))
                        .foregroundStyle(Color(hex: 0xF6A77A))
                        .lineLimit(1)
                        .padding(.horizontal, 12)
                        .frame(minHeight: 44)
                        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Theme.accent))
                }
            }
    }

    private func latch(_ title: String, _ code: String) -> some View {
        let on = session.latched.contains(code)
        return Button { session.toggleLatch(code) } label: {
            Text(title).font(.system(size: 14, weight: on ? .bold : .semibold))
                .foregroundStyle(on ? .white : Theme.barText)
                .frame(minWidth: 54, minHeight: 44)
                .background(on ? Theme.brand : Theme.key, in: RoundedRectangle(cornerRadius: 10))
        }
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func key(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Theme.barText)
                .padding(.horizontal, 8)
                .frame(minWidth: 54, minHeight: 44)
                .background(Theme.key, in: RoundedRectangle(cornerRadius: 10))
        }
    }

    private func arrow(_ icon: String, _ label: String, _ code: String) -> some View {
        Button { session.tap(code) } label: {
            Image(systemName: icon).font(.system(size: 16, weight: .semibold))
                .foregroundStyle(Theme.barText)
                .frame(width: 44, height: 44)
                .background(Theme.key, in: RoundedRectangle(cornerRadius: 10))
        }
        .accessibilityLabel(label)
    }
}
