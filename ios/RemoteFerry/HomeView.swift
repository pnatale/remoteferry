import SwiftUI

/// Home: connect by ID, Recenti / Rubrica. Two columns on iPad.
struct HomeView: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var partnerId = ""
    @State private var tab = Tab.recent
    @State private var search = ""
    @State private var adding = false
    @State private var settings = false
    @FocusState private var idFocused: Bool

    enum Tab { case recent, book }

    var body: some View {
        VStack(spacing: 0) {
            header
            if sizeClass == .regular {
                HStack(alignment: .top, spacing: 20) {
                    VStack(spacing: 20) {
                        connectCard
                        tipCard
                        Spacer(minLength: 0)
                        footer
                    }
                    .frame(width: 380)
                    listCard
                }
                .padding(.horizontal, 28)
                .padding(.vertical, 24)
            } else {
                VStack(spacing: 16) {
                    connectCard
                    listCard
                    footer
                }
                .padding(16)
            }
        }
        .background(Theme.background.ignoresSafeArea())
        .sheet(isPresented: $adding) { AddContactSheet().environmentObject(model) }
        .sheet(isPresented: $settings) { SettingsView().environmentObject(model) }
    }

    // MARK: header

    private var header: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 4) {
                Image("Logo").resizable().frame(width: 30, height: 30).accessibilityHidden(true)
                Text("RemoteFerry").font(.system(size: 20, weight: .bold)).padding(.leading, 6)
                Spacer()
                if sizeClass == .regular { statusPill }
                Button { settings = true } label: {
                    Image(systemName: "gearshape").font(.system(size: 20)).frame(width: 44, height: 44)
                }
                .accessibilityLabel("Impostazioni")
            }
            if sizeClass != .regular { statusPill }
        }
        .foregroundStyle(.white)
        .padding(.horizontal, sizeClass == .regular ? 28 : 16)
        .padding(.top, 8)
        .padding(.bottom, 14)
        .background(Theme.header.ignoresSafeArea(edges: .top))
    }

    private var statusPill: some View {
        let (color, text): (Color, String) = switch model.status {
        case "online": (Color(hex: 0x3ECF7A), "Online · pronto")
        case "offline": (Color(hex: 0xF0B45A), "Offline · nuovo tentativo…")
        default: (Color(hex: 0x9AA6B8), "Connessione al server…")
        }
        return HStack(spacing: 8) {
            Circle().fill(color).frame(width: 8, height: 8)
            Text(text).font(.system(size: 13))
        }
        .padding(.horizontal, 12).padding(.vertical, 6)
        .background(.white.opacity(0.1), in: Capsule())
        .accessibilityElement(children: .combine)
    }

    // MARK: cards

    private var connectCard: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                SectionLabel("Controlla un dispositivo remoto")
                HStack(spacing: 10) {
                    TextField("ID del partner", text: $partnerId)
                        .keyboardType(.numberPad)
                        .textContentType(.oneTimeCode)
                        .font(Theme.mono(18))
                        .foregroundStyle(Theme.text)
                        .focused($idFocused)
                        .padding(.horizontal, 14)
                        .frame(height: 52)
                        .background(Theme.input, in: RoundedRectangle(cornerRadius: 12))
                        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.border))
                        .onChange(of: partnerId) { _, v in
                            // Keep only digits, shown in groups of three.
                            let digits = String(v.filter(\.isNumber).prefix(9))
                            let grouped = stride(from: 0, to: digits.count, by: 3).map {
                                let s = digits.index(digits.startIndex, offsetBy: $0)
                                let e = digits.index(s, offsetBy: min(3, digits.count - $0))
                                return String(digits[s..<e])
                            }.joined(separator: " ")
                            if grouped != v { partnerId = grouped }
                        }
                        .accessibilityLabel("ID del partner")
                    Button("Connetti") {
                        idFocused = false
                        model.requestConnect(partnerId)
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    .disabled(partnerId.filter(\.isNumber).count != 9)
                    .opacity(partnerId.filter(\.isNumber).count == 9 ? 1 : 0.6)
                }
            }
        }
    }

    private var tipCard: some View {
        Card(padding: 20) {
            VStack(alignment: .leading, spacing: 12) {
                SectionLabel("Comandi")
                HStack(spacing: 12) {
                    Image(systemName: "hand.point.up.left")
                        .font(.system(size: 20))
                        .foregroundStyle(Theme.avatarText)
                        .frame(width: 44, height: 44)
                        .background(Theme.avatarBackground, in: RoundedRectangle(cornerRadius: 12))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(Prefs.touchMode == "direct" ? "Tocco diretto" : "Trackpad")
                            .font(.system(size: 15, weight: .bold)).foregroundStyle(Theme.text)
                        Text("Funzionano anche mouse, trackpad e tastiera collegati all'iPad")
                            .font(.system(size: 13)).foregroundStyle(Theme.muted)
                    }
                }
                Button("Rivedi i gesti") { model.showGestures = true }
                    .font(.system(size: 14, weight: .bold))
                    .foregroundStyle(Theme.link)
                    .frame(minHeight: 44)
            }
        }
    }

    private var listCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Picker("Elenco", selection: $tab) {
                    Text("Recenti").tag(Tab.recent)
                    Text("Rubrica").tag(Tab.book)
                }
                .pickerStyle(.segmented)
                Button("+ Aggiungi") { adding = true }
                    .buttonStyle(SecondaryButtonStyle())
            }
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(Theme.muted)
                TextField("Cerca per nome o ID", text: $search)
                    .foregroundStyle(Theme.text)
                    .autocorrectionDisabled()
            }
            .padding(.horizontal, 12)
            .frame(height: 44)
            .background(Theme.input, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.border))

            if rows.isEmpty {
                Text(emptyText)
                    .font(.system(size: 14))
                    .foregroundStyle(Theme.muted)
                    .frame(maxWidth: .infinity, minHeight: 120)
                    .multilineTextAlignment(.center)
                Spacer(minLength: 0)
            } else {
                List {
                    ForEach(rows) { c in
                        ContactRow(contact: c, wide: sizeClass == .regular)
                            .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                            .listRowBackground(Theme.surface)
                            .listRowSeparatorTint(Theme.border)
                            .swipeActions {
                                Button("Elimina", role: .destructive) { model.remove(c.id) }
                            }
                    }
                }
                .listStyle(.plain)
                .scrollContentBackground(.hidden)
            }
        }
        .padding(.top, 16)
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Theme.surface, in: RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(Theme.border))
    }

    private var footer: some View {
        HStack(spacing: 6) {
            Image(systemName: "lock").font(.system(size: 12))
            Text("Connessioni cifrate end-to-end")
        }
        .font(.system(size: 12))
        .foregroundStyle(Theme.muted)
        .frame(maxWidth: .infinity, alignment: sizeClass == .regular ? .leading : .center)
    }

    private var rows: [Contact] {
        let q = search.lowercased().filter { !$0.isWhitespace }
        var list = model.contacts.filter { tab == .recent ? $0.lastUsed != nil : $0.saved }
        if !q.isEmpty {
            list = list.filter { $0.name.lowercased().filter { !$0.isWhitespace }.contains(q) || $0.id.contains(q) }
        }
        if tab == .recent {
            return list.sorted { ($0.lastUsed ?? .distantPast) > ($1.lastUsed ?? .distantPast) }
        }
        return list.sorted { $0.favorite != $1.favorite ? $0.favorite : $0.name.localizedCompare($1.name) == .orderedAscending }
    }

    private var emptyText: String {
        if !search.isEmpty { return "Nessun risultato." }
        return tab == .recent
            ? "Qui compariranno i dispositivi a cui ti colleghi."
            : "Aggiungi i dispositivi che usi spesso, o tocca la stella in Recenti."
    }
}

struct ContactRow: View {
    @EnvironmentObject var model: AppModel
    let contact: Contact
    var wide: Bool

    var body: some View {
        HStack(spacing: 4) {
            Button { model.requestConnect(contact.id) } label: {
                HStack(spacing: 12) {
                    Text(initials)
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(Theme.avatarText)
                        .frame(width: 44, height: 44)
                        .background(Theme.avatarBackground, in: RoundedRectangle(cornerRadius: 12))
                        .overlay(alignment: .bottomTrailing) {
                            if let isOnline {
                                Circle()
                                    .fill(isOnline ? Color(hex: 0x1F9D55) : Color(hex: 0x9AA6B8))
                                    .frame(width: 12, height: 12)
                                    .overlay(Circle().strokeBorder(Theme.surface, lineWidth: 2))
                                    .offset(x: 3, y: 3)
                            }
                        }
                    VStack(alignment: .leading, spacing: 3) {
                        Text(contact.name).font(.system(size: 16, weight: .bold)).foregroundStyle(Theme.text).lineLimit(1)
                        HStack(spacing: 0) {
                            // The ID and the status never shrink: the time goes first.
                            Text(Core.formatId(contact.id) ?? contact.id).font(Theme.mono(13))
                                .fixedSize()
                            if let isOnline {
                                Text(" · ")
                                Text(isOnline ? "Online" : "Offline")
                                    .fontWeight(.semibold)
                                    .foregroundStyle(isOnline ? Theme.ok : Theme.muted)
                                    .fixedSize()
                            }
                            if let meta { Text(" · " + meta) }
                        }
                        .font(.system(size: 13))
                        .foregroundStyle(Theme.muted)
                        .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, 12)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Connetti a \(contact.name)")

            Button { model.toggleFavorite(contact.id) } label: {
                Image(systemName: contact.favorite ? "star.fill" : "star")
                    .font(.system(size: 18))
                    .foregroundStyle(contact.favorite ? Theme.star : Theme.muted)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(contact.favorite ? "Togli dai preferiti" : "Aggiungi ai preferiti")

            if wide {
                Button("Connetti") { model.requestConnect(contact.id) }
                    .buttonStyle(SecondaryButtonStyle())
            }
        }
        .contextMenu {
            Button("Rinomina", systemImage: "pencil") { renaming = true }
            Button("Elimina", systemImage: "trash", role: .destructive) { model.remove(contact.id) }
        }
        .alert("Rinomina", isPresented: $renaming) {
            TextField("Nome", text: $newName)
            Button("Salva") { model.rename(contact.id, to: newName) }
            Button("Annulla", role: .cancel) {}
        }
        .onAppear { newName = contact.name }
    }

    @State private var renaming = false
    @State private var newName = ""

    private var isOnline: Bool? {
        model.online.map { $0.contains(contact.id) }
    }

    private var initials: String {
        let words = contact.name.split(separator: " ").filter { $0.first?.isLetter == true }
        if words.isEmpty { return String(contact.name.prefix(2)) }
        return words.prefix(2).compactMap { $0.first.map { String($0).uppercased() } }.joined()
    }

    private var meta: String? {
        guard let d = contact.lastUsed else { return nil }
        let rel = RelativeDateTimeFormatter()
        rel.locale = Locale(identifier: "it_IT")
        rel.unitsStyle = .full
        var s = rel.localizedString(for: d, relativeTo: Date())
        if contact.connections > 1 { s += " · \(contact.connections) connessioni" }
        return s
    }
}

struct AddContactSheet: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var id = ""
    @State private var name = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("ID del partner", text: $id).keyboardType(.numberPad).font(Theme.mono(17))
                    TextField("Nome (facoltativo)", text: $name)
                } footer: {
                    if let error { Text(error).foregroundStyle(Theme.danger) }
                }
            }
            .navigationTitle("Aggiungi alla rubrica")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Annulla") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Salva") {
                        if model.addContact(id: id, name: name) { dismiss() } else { error = "L'ID deve avere 9 cifre." }
                    }
                }
            }
        }
        .presentationDetents([.medium])
    }
}
