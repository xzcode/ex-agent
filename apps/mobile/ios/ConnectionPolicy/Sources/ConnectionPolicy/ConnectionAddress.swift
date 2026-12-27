import Foundation

public struct ConnectionAddress: Equatable, Sendable {
    public let origin: String
    public let host: String
    public let port: Int
    public var entryURL: URL { URL(string: origin + "/")! }

    public init?(_ input: String) {
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = Self.parts(text), parts.query == nil, parts.fragment == nil,
              ["", "/", "/index.html"].contains(parts.percentEncodedPath),
              let address = Self.origin(text) else { return nil }
        self = address
    }

    private init(origin: String, host: String, port: Int) {
        self.origin = origin; self.host = host; self.port = port
    }

    public func allows(_ url: URL) -> Bool { Self.origin(url.absoluteString)?.origin == origin }

    /// Refresh only a canonical workspace display route. Do not keep arbitrary
    /// paths, queries, credentials or unknown fragment keys.
    public func reloadURL(_ current: URL?) -> URL {
        guard let current, allows(current), let parts = Self.parts(current.absoluteString),
              parts.percentEncodedQuery == nil, ["", "/", "/index.html"].contains(parts.percentEncodedPath),
              let fragment = parts.percentEncodedFragment,
              fragment.range(of: #"^session=[A-Za-z0-9_-]{1,128}(&view=(conversation|details|activity|results|changes))?$"#,
                             options: .regularExpression) != nil else { return entryURL }
        return URL(string: entryURL.absoluteString + "#" + fragment) ?? entryURL
    }
    public func allows(_ value: String) -> Bool { Self.origin(value)?.origin == origin }
    public static func isExternalHTTPS(_ url: URL) -> Bool { origin(url.absoluteString) != nil }

    private static func parts(_ value: String) -> URLComponents? {
        guard (1...4096).contains(value.utf8.count),
              value.unicodeScalars.allSatisfy({ $0.value > 32 && $0.value < 127 && $0.value != 92 }) else { return nil }
        return URLComponents(string: value)
    }

    private static func origin(_ value: String) -> ConnectionAddress? {
        guard let parts = parts(value), parts.scheme?.lowercased() == "https",
              parts.user == nil, parts.password == nil, var host = parts.host,
              parts.url != nil else { return nil }
        if host.hasPrefix("[") && host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
        host = host.lowercased()
        guard !host.isEmpty, !host.hasSuffix("."), !host.contains("%") else { return nil }
        let authority = value.dropFirst("https://".count).prefix { !"/?#".contains($0) }
        guard !authority.hasSuffix(":"), !authority.contains("%") else { return nil }
        if host.contains(":") {
            guard host.unicodeScalars.allSatisfy({ CharacterSet(charactersIn: "0123456789abcdef:.").contains($0) }) else { return nil }
        } else {
            guard host.split(separator: ".", omittingEmptySubsequences: false).allSatisfy({ label in
                !label.isEmpty && !label.hasPrefix("-") && !label.hasSuffix("-") &&
                label.unicodeScalars.allSatisfy { CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyz0123456789-").contains($0) }
            }) else { return nil }
        }
        let port = parts.port ?? 443
        guard (1...65535).contains(port) else { return nil }
        let hostPart = host.contains(":") ? "[\(host)]" : host
        return ConnectionAddress(origin: "https://" + hostPart + (port == 443 ? "" : ":\(port)"), host: host, port: port)
    }
}
