import SwiftUI
import UIKit
import WebKit

struct RootView: View {
    @ObservedObject var store: ConnectionStore
    @Environment(\.scenePhase) private var scenePhase
    var body: some View {
        ZStack {
            if store.isChanging {
                ProgressView("clearing").padding(24)
            } else if let browser = store.browser {
                BrowserScreen(store: store, model: browser)
            } else {
                ConnectionListScreen(store: store)
            }
        }
        .sheet(isPresented: $store.showingConnections) { ConnectionListScreen(store: store) }
        .onChange(of: scenePhase) { phase in
            if phase != .active { store.browser?.cancelDialog() }
        }
    }
}

private enum ConnectionAlert: Identifiable {
    case invalidName, invalidAddress, connect(SavedConnection), forget(SavedConnection)
    var id: String {
        switch self {
        case .invalidName: return "name"
        case .invalidAddress: return "address"
        case .connect(let profile): return "connect-\(profile.id)"
        case .forget(let profile): return "forget-\(profile.id)"
        }
    }
}

struct ConnectionListScreen: View {
    @ObservedObject var store: ConnectionStore
    @Environment(\.scenePhase) private var scenePhase
    @State private var name = ""
    @State private var address = ""
    @State private var alert: ConnectionAlert?

    var body: some View {
        NavigationStack {
            Form {
                if let message = store.storageError {
                    Section { Text(message).foregroundStyle(.red) }
                }
                Section {
                    VStack(alignment: .leading, spacing: 14) {
                        Image("BrandIcon").resizable().frame(width: 64, height: 64).accessibilityHidden(true)
                        Text("EX Agent").font(.largeTitle.bold())
                        Text("connection_intro").font(.title3)
                        Text("connection_help").font(.subheadline).foregroundStyle(.secondary)
                    }.padding(.vertical, 10)
                }
                if !store.profiles.isEmpty {
                    Section("saved_connections") {
                        ForEach(store.profiles) { profile in
                            VStack(alignment: .leading, spacing: 8) {
                                Text(profile.name).font(.headline)
                                Text(profile.origin).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                                HStack {
                                    Button(store.browser?.profile.origin == profile.origin ? "return_workspace" : "connect") { connect(profile) }
                                        .buttonStyle(.borderedProminent)
                                    Spacer()
                                    Button("forget", role: .destructive) { alert = .forget(profile) }.buttonStyle(.bordered)
                                }
                            }.padding(.vertical, 6)
                        }
                    }
                }
                Section {
                    TextField("connection_name", text: $name)
                        .textInputAutocapitalization(.words).autocorrectionDisabled()
                        .accessibilityIdentifier("connection-name")
                    TextField("connection_placeholder", text: $address)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .textContentType(.URL).submitLabel(.go).onSubmit(saveAndConnect)
                        .accessibilityLabel(Text("connection_address"))
                        .accessibilityIdentifier("connection-address")
                    Button("save_connect", action: saveAndConnect).frame(maxWidth: .infinity, minHeight: 36)
                        .buttonStyle(.borderedProminent).accessibilityIdentifier("save-connect")
                } header: { Text("new_connection") } footer: { Text("clear_notice").padding(.top, 4) }
                Section {
                    let version = Bundle.main.object(forInfoDictionaryKey: "EXReleaseVersion") as? String ?? "Unknown"
                    let revision = Bundle.main.object(forInfoDictionaryKey: "EXBuildRevision") as? String ?? "development"
                    Text(String(format: NSLocalizedString("preview_build", comment: ""), version, String(revision.prefix(8))))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .navigationTitle("connections")
            .toolbar {
                if store.browser != nil {
                    ToolbarItem(placement: .confirmationAction) { Button("done") { store.showingConnections = false } }
                }
            }
            .disabled(store.isChanging)
            .alert(item: $alert) { value in
                switch value {
                case .invalidName:
                    return Alert(title: Text("connection_name"), message: Text("invalid_name"), dismissButton: .default(Text("confirm")))
                case .invalidAddress:
                    return Alert(title: Text("connection_address"), message: Text("invalid_address"), dismissButton: .default(Text("confirm")))
                case .connect(let profile):
                    return Alert(title: Text("connect"), message: Text("clear_notice"), primaryButton: .default(Text("connect")) { store.connect(profile) }, secondaryButton: .cancel(Text("cancel")))
                case .forget(let profile):
                    return Alert(title: Text("forget"), message: Text("forget_notice"), primaryButton: .destructive(Text("forget")) { store.forget(profile) }, secondaryButton: .cancel(Text("cancel")))
                }
            }
        }
        .onChange(of: scenePhase) { phase in if phase != .active { alert = nil } }
        .onDisappear { alert = nil }
    }

    private func connect(_ profile: SavedConnection) {
        if let browser = store.browser, browser.profile.origin != profile.origin { alert = .connect(profile) }
        else { store.connect(profile) }
    }

    private func saveAndConnect() {
        guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { alert = .invalidName; return }
        guard let parsed = ConnectionAddress(address) else { alert = .invalidAddress; return }
        connect(store.save(name: name, address: parsed))
    }
}

private enum BrowserAction: String, Identifiable {
    case reload, disconnect
    var id: String { rawValue }
}

struct BrowserScreen: View {
    @ObservedObject var store: ConnectionStore
    @ObservedObject var model: WorkspaceBrowser
    @Environment(\.scenePhase) private var scenePhase
    @State private var action: BrowserAction?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Button {
                    model.cancelDialog()
                    if model.webView.canGoBack { model.goBack() } else { store.showingConnections = true }
                } label: { Image(systemName: "chevron.left").frame(width: 36, height: 44) }
                    .accessibilityLabel(Text("back"))
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.profile.name).font(.headline).lineLimit(1)
                    Text(model.profile.origin).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                }.frame(maxWidth: .infinity, alignment: .leading)
                Menu {
                    Button("connections") { model.cancelDialog(); store.showingConnections = true }
                    Button("reload") { model.cancelDialog(); action = .reload }
                    Button("disconnect", role: .destructive) { model.cancelDialog(); action = .disconnect }
                } label: { Image(systemName: "ellipsis.circle").frame(width: 44, height: 44) }
                    .accessibilityLabel(Text("more_actions"))
            }.padding(.horizontal, 8)
                .background(Color(uiColor: .secondarySystemBackground))
                .alert(item: $action) { value in
                    switch value {
                    case .reload:
                        return Alert(title: Text("reload"), message: Text("reload_notice"), primaryButton: .default(Text("reload")) { model.reload() }, secondaryButton: .cancel(Text("cancel")))
                    case .disconnect:
                        return Alert(title: Text("disconnect"), message: Text("disconnect_notice"), primaryButton: .destructive(Text("disconnect")) { store.disconnect() }, secondaryButton: .cancel(Text("cancel")))
                    }
                }
            if model.loading { ProgressView().progressViewStyle(.linear).frame(height: 3) }
            if let message = store.storageError {
                Text(message).font(.subheadline).foregroundStyle(.red).padding(12)
            }
            if let failure = model.failure {
                VStack(spacing: 8) {
                    Text(failure).font(.subheadline).accessibilityAddTraits(.updatesFrequently)
                    Button("retry", action: model.reload).buttonStyle(.bordered)
                }.frame(maxWidth: .infinity).padding(16).background(Color(uiColor: .secondarySystemBackground))
            }
            WorkspaceWebView(model: model)
                .alert(item: $model.dialog) { dialog in
                    if dialog.decision {
                        return Alert(title: Text("EX Agent"), message: Text(dialog.message), primaryButton: .default(Text("confirm")) { dialog.finish(true) }, secondaryButton: .cancel(Text("cancel")) { dialog.finish(false) })
                    }
                    return Alert(title: Text("EX Agent"), message: Text(dialog.message), dismissButton: .default(Text("confirm")) { dialog.finish(true) })
                }
        }
        .alert(item: $model.externalLink) { link in
            Alert(title: Text("external_link"), message: Text(NSLocalizedString("external_notice", comment: "") + "\n\n" + link.url.absoluteString),
                  primaryButton: .default(Text("open_browser")) { UIApplication.shared.open(link.url) }, secondaryButton: .cancel(Text("cancel")))
        }
        .onChange(of: scenePhase) { phase in
            if phase != .active { action = nil; model.cancelDialog() }
        }
        .onDisappear { action = nil; model.cancelDialog() }
    }
}
