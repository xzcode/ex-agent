import Foundation

/// An atomic origin marker attributes an OS-managed cookie jar, never a server permission.
public final class SessionOriginStore {
    private let file: URL

    public init(file: URL) { self.file = file }

    public func canReuse(_ address: ConnectionAddress) -> Bool {
        guard let data = try? Data(contentsOf: file),
              let origin = try? JSONDecoder().decode(String?.self, from: data) else { return false }
        return origin == address.origin
    }

    public func invalidateBeforeClearing() throws { try write(nil) }
    public func claimEmptyJar(_ address: ConnectionAddress) throws { try write(address.origin) }

    private func write(_ origin: String?) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true,
                                               attributes: [.posixPermissions: 0o700])
        try JSONEncoder().encode(origin).write(to: file, options: .atomic)
    }
}
