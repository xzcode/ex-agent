import Foundation
import Combine
import WebKit

struct SavedConnection: Identifiable, Codable, Equatable {
    let id: UUID
    var name: String
    let origin: String
    var address: ConnectionAddress? { ConnectionAddress(origin) }
}

@MainActor
final class ConnectionStore: ObservableObject {
    @Published private(set) var profiles: [SavedConnection]
    @Published private(set) var browser: WorkspaceBrowser?
    @Published private(set) var isChanging = false
    @Published private(set) var storageError: String?
    @Published var showingConnections = false
    private var generation = 0
    private let defaults: UserDefaults
    private let ownership: SessionOriginStore

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.ownership = SessionOriginStore(file: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("EXAgentMobile/cookie-origin.json"))
        if let data = defaults.data(forKey: "connectionProfiles"),
           let saved = try? JSONDecoder().decode([SavedConnection].self, from: data) {
            profiles = saved.filter { $0.address != nil && !$0.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        } else { profiles = [] }
    }

    func save(name: String, address: ConnectionAddress) -> SavedConnection {
        let profile = SavedConnection(id: profiles.first(where: { $0.origin == address.origin })?.id ?? UUID(),
                                      name: name.trimmingCharacters(in: .whitespacesAndNewlines), origin: address.origin)
        profiles.removeAll { $0.id == profile.id }
        profiles.insert(profile, at: 0)
        persist()
        return profile
    }

    func connect(_ profile: SavedConnection) {
        guard !isChanging, let address = profile.address else { return }
        storageError = nil
        if browser?.profile.origin == profile.origin { showingConnections = false; return }
        if browser == nil && ownership.canReuse(address) {
            browser = WorkspaceBrowser(profile: profile)
            showingConnections = false
            return
        }
        clearSession { [weak self] in
            guard let self else { return }
            do { try self.ownership.claimEmptyJar(address) }
            catch { self.storageError = NSLocalizedString("storage_failed", comment: ""); return }
            self.browser = WorkspaceBrowser(profile: profile)
            self.showingConnections = false
        }
    }

    func forget(_ profile: SavedConnection) {
        guard !isChanging else { return }
        let remove = { [weak self] in
            guard let self else { return }
            self.profiles.removeAll { $0.id == profile.id }
            self.persist()
        }
        if browser?.profile.id == profile.id || profile.address.map(ownership.canReuse) == true {
            clearSession(remove)
        } else { remove() }
    }

    func disconnect() { clearSession { [weak self] in self?.showingConnections = false } }

    private func clearSession(_ completion: @escaping @MainActor () -> Void) {
        guard !isChanging else { return }
        do { try ownership.invalidateBeforeClearing() }
        catch { storageError = NSLocalizedString("storage_failed", comment: ""); return }
        storageError = nil
        isChanging = true
        generation += 1
        let expected = generation
        browser?.invalidate()
        browser = nil
        WKWebsiteDataStore.default().removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) { [weak self] in
            Task { @MainActor in
                guard let self, self.generation == expected else { return }
                self.isChanging = false
                completion()
            }
        }
    }

    private func persist() {
        if let data = try? JSONEncoder().encode(profiles) { defaults.set(data, forKey: "connectionProfiles") }
    }
}
