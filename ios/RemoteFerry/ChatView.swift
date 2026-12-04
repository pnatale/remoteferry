import SwiftUI

/// Chat with the person at the remote computer, during a session.
struct ChatView: View {
    @ObservedObject var session: RemoteSession
    @Environment(\.dismiss) private var dismiss
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            if session.chat.isEmpty {
                                Text("Scrivi un messaggio a chi è davanti a \(session.name).")
                                    .font(.system(size: 15))
                                    .foregroundStyle(Theme.muted)
                                    .frame(maxWidth: .infinity)
                                    .padding(.top, 40)
                            }
                            ForEach(session.chat) { line in
                                bubble(line).id(line.id)
                            }
                        }
                        .padding(16)
                    }
                    .onAppear { scrollToEnd(proxy, animated: false) }
                    .onChange(of: session.chat.count) { _, _ in scrollToEnd(proxy, animated: true) }
                }

                HStack(spacing: 10) {
                    TextField("Messaggio", text: $draft, axis: .vertical)
                        .lineLimit(1...4)
                        .focused($focused)
                        .submitLabel(.send)
                        .onSubmit(send)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 11)
                        .background(Theme.input, in: RoundedRectangle(cornerRadius: 12))
                    Button(action: send) {
                        Image(systemName: "paperplane.fill")
                            .font(.system(size: 17, weight: .semibold))
                            .foregroundStyle(.white)
                            .frame(width: 44, height: 44)
                            .background(Theme.brand, in: RoundedRectangle(cornerRadius: 12))
                    }
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("Invia")
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(Theme.surface)
            }
            .background(Theme.background)
            .navigationTitle("Chat con \(session.name)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Fine") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .onAppear { session.chatOpen = true }
        .onDisappear { session.chatOpen = false }
    }

    private func bubble(_ line: ChatLine) -> some View {
        HStack {
            if line.mine { Spacer(minLength: 48) }
            VStack(alignment: line.mine ? .trailing : .leading, spacing: 3) {
                Text(line.text)
                    .font(.system(size: 16))
                    .foregroundStyle(line.mine ? .white : Theme.text)
                    .textSelection(.enabled)
                    .padding(.horizontal, 13)
                    .padding(.vertical, 9)
                    .background(line.mine ? Theme.brand : Theme.surface, in: RoundedRectangle(cornerRadius: 16))
                Text(line.time, style: .time)
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.muted)
            }
            if !line.mine { Spacer(minLength: 48) }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(line.mine ? "Tu: \(line.text)" : "\(session.name): \(line.text)")
    }

    private func send() {
        session.sendChat(draft)
        draft = ""
        focused = true
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy, animated: Bool) {
        guard let last = session.chat.last?.id else { return }
        if animated { withAnimation { proxy.scrollTo(last, anchor: .bottom) } } else { proxy.scrollTo(last, anchor: .bottom) }
    }
}
