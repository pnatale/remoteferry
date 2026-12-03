import SwiftUI

/// "Password per Ufficio Rossi (222 333 444)".
struct PasswordSheet: View {
    @EnvironmentObject var model: AppModel
    @State private var reveal = false
    @FocusState private var focused: Bool

    var body: some View {
        if let req = model.passwordRequest {
            VStack(alignment: .leading, spacing: 18) {
                HStack(alignment: .top, spacing: 14) {
                    Image(systemName: "lock")
                        .font(.system(size: 22, weight: .medium))
                        .foregroundStyle(Theme.avatarText)
                        .frame(width: 48, height: 48)
                        .background(Theme.avatarBackground, in: RoundedRectangle(cornerRadius: 14))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        let shownId = Core.formatId(req.id) ?? req.id
                        (req.name == shownId
                            ? Text("Password per ") + Text(shownId).font(Theme.mono(19, .bold))
                            : Text("Password per \(req.name) ") + Text("(\(shownId))").font(Theme.mono(18, .semibold)))
                            .font(.system(size: 19, weight: .bold))
                            .foregroundStyle(Theme.text)
                            .accessibilityAddTraits(.isHeader)
                        Text("Inserisci la password monouso mostrata sul computer del partner, o la password per l'accesso non presidiato.")
                            .font(.system(size: 14))
                            .foregroundStyle(Theme.muted)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                VStack(alignment: .leading, spacing: 6) {
                    Text("Password").font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.muted)
                    HStack(spacing: 0) {
                        Group {
                            if reveal {
                                TextField("", text: binding(\.password, req))
                            } else {
                                SecureField("", text: binding(\.password, req))
                            }
                        }
                        .font(Theme.mono(20))
                        .foregroundStyle(Theme.text)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .textContentType(.password)
                        .focused($focused)
                        .submitLabel(.go)
                        .onSubmit { model.submitPassword() }
                        .accessibilityLabel("Password")
                        Button { reveal.toggle() } label: {
                            Image(systemName: reveal ? "eye.slash" : "eye")
                                .foregroundStyle(Theme.muted)
                                .frame(width: 44, height: 44)
                        }
                        .accessibilityLabel(reveal ? "Nascondi password" : "Mostra password")
                    }
                    .padding(.leading, 14)
                    .padding(.trailing, 4)
                    .frame(height: 52)
                    .overlay(RoundedRectangle(cornerRadius: 12)
                        .strokeBorder(req.error != nil ? Theme.danger : Theme.brand, lineWidth: 2))
                    if let error = req.error {
                        Text(error).font(.system(size: 14, weight: .semibold)).foregroundStyle(Theme.danger)
                    }
                }

                Toggle(isOn: binding(\.remember, req)) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Ricorda la password").font(.system(size: 15, weight: .semibold)).foregroundStyle(Theme.text)
                        Text("Salvata nel Portachiavi di questo dispositivo").font(.system(size: 13)).foregroundStyle(Theme.muted)
                    }
                }
                .tint(Theme.brand)

                HStack(spacing: 10) {
                    Button("Annulla") { model.cancelPassword() }
                        .buttonStyle(SecondaryButtonStyle(height: 52))
                        .fixedSize()
                    Button {
                        model.submitPassword()
                    } label: {
                        HStack(spacing: 8) {
                            if req.busy { ProgressView().tint(.white) }
                            Text(req.busy ? "Connessione…" : "Connetti")
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(req.password.isEmpty || req.busy)
                    .frame(maxWidth: .infinity)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 24)
            .padding(.bottom, 12)
            .frame(maxHeight: .infinity, alignment: .top)
            .presentationBackground(Theme.surface)
            .presentationDetents([.height(440), .large])
            .presentationDragIndicator(.visible)
            .onAppear { focused = true }
        }
    }

    /// The sheet can still draw once more after the request is gone (it closes
    /// when the session opens): fall back to the last request it showed.
    private func binding<T>(_ path: WritableKeyPath<AppModel.PasswordRequest, T>, _ last: AppModel.PasswordRequest) -> Binding<T> {
        Binding(get: { model.passwordRequest?[keyPath: path] ?? last[keyPath: path] },
                set: { if model.passwordRequest != nil { model.passwordRequest![keyPath: path] = $0 } })
    }
}

/// First launch: how the touch screen drives the remote pointer.
struct GesturesView: View {
    @EnvironmentObject var model: AppModel
    @State private var mode = Prefs.touchMode

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("COME SI USA").font(.system(size: 12, weight: .bold)).tracking(0.9).foregroundStyle(Theme.link)
                    Text(mode == "direct" ? "Tocca dove vuoi cliccare" : "Lo schermo diventa un trackpad")
                        .font(.system(size: 28, weight: .bold)).foregroundStyle(Theme.text)
                    Text(mode == "direct"
                         ? "Il puntatore va dove tocchi: comodo su iPad e con schermi remoti piccoli."
                         : "Muovi il puntatore del computer remoto come su un portatile: il dito non deve stare sopra ciò che vuoi cliccare.")
                        .font(.system(size: 15)).foregroundStyle(Theme.muted)
                }

                VStack(spacing: 0) {
                    row("hand.tap", "Tocca", "Clic sinistro · doppio tocco per il doppio clic")
                    row("hand.point.up.left.and.text", "Tieni premuto", "Clic destro")
                    row("hand.draw", "Due dita in su o in giù", "Scorri la pagina · tocco con due dita = clic destro")
                    row("arrow.up.left.and.arrow.down.right", "Pizzica", "Ingrandisci e rimpicciolisci lo schermo remoto")
                    row("cursorarrow.motionlines", mode == "direct" ? "Trascina" : "Trascina con un dito",
                        mode == "direct" ? "Tieni premuto il tasto sinistro e trascina"
                                         : "Sposta il puntatore · tocca e trascina per selezionare", last: true)
                }
                .padding(.horizontal, 16)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: 16))
                .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(Theme.border))

                Picker("Modalità", selection: $mode) {
                    Text("Trackpad").tag("trackpad")
                    Text("Tocco diretto").tag("direct")
                }
                .pickerStyle(.segmented)
                .onChange(of: mode) { _, v in Prefs.touchMode = v }

                Button("Ho capito") { model.gesturesSeen() }
                    .buttonStyle(PrimaryButtonStyle(height: 54))
                    .frame(maxWidth: .infinity)
                    .padding(.top, 8)
                Text("Puoi rivederli e cambiare modalità in Impostazioni.")
                    .font(.system(size: 13)).foregroundStyle(Theme.muted)
                    .frame(maxWidth: .infinity)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 40)
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity)
        }
        .background(Theme.background.ignoresSafeArea())
    }

    private func row(_ icon: String, _ title: String, _ detail: String, last: Bool = false) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon)
                .font(.system(size: 22))
                .foregroundStyle(Theme.avatarText)
                .frame(width: 52, height: 52)
                .background(Theme.avatarBackground, in: RoundedRectangle(cornerRadius: 14))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.system(size: 16, weight: .bold)).foregroundStyle(Theme.text)
                Text(detail).font(.system(size: 14)).foregroundStyle(Theme.muted)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 12)
        .overlay(alignment: .bottom) { if !last { Rectangle().fill(Theme.border).frame(height: 1) } }
        .accessibilityElement(children: .combine)
    }
}

struct SettingsView: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var touch = Prefs.touchMode
    @State private var pip = Prefs.pictureInPicture
    @State private var server = Prefs.server

    var body: some View {
        NavigationStack {
            Form {
                Section("Sessione") {
                    Picker("Comandi touch", selection: $touch) {
                        Text("Trackpad").tag("trackpad")
                        Text("Tocco diretto").tag("direct")
                    }
                    .onChange(of: touch) { _, v in Prefs.touchMode = v }
                    Toggle("Picture in Picture uscendo dall'app", isOn: $pip)
                        .onChange(of: pip) { _, v in Prefs.pictureInPicture = v }
                        .tint(Theme.brand)
                    Button("Rivedi i gesti") {
                        dismiss()
                        model.showGestures = true
                    }
                }
                Section {
                    TextField(Core.defaultServer, text: $server)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .onSubmit { Prefs.server = server.trimmingCharacters(in: .whitespaces) }
                } header: {
                    Text("Server")
                } footer: {
                    Text("Lascia vuoto per il server pubblico. Vale dal prossimo avvio dell'app.")
                }
                Section {
                    LabeledContent("Versione", value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
                    Link("remoteferry.com", destination: URL(string: "https://remoteferry.com")!)
                }
            }
            .navigationTitle("Impostazioni")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Fine") {
                        Prefs.server = server.trimmingCharacters(in: .whitespaces)
                        dismiss()
                    }
                }
            }
        }
    }
}
