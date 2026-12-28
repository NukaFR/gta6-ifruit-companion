// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation

struct ProtocolError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

struct Pairing: Codable, Equatable {
    var base: URL
    var token: String
    var pin: String
    var auth: String { "Bearer \(token):\(pin)" }
    static func privateHost(_ host: String) -> Bool {
        // This personal prototype accepts only literal LAN / Tailscale IPv4 endpoints.
        let fields = host.split(separator: ".", omittingEmptySubsequences: false)
        guard fields.count == 4, fields.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isASCII) && $0.allSatisfy(\.isNumber) }),
              let a = UInt8(fields[0]), let b = UInt8(fields[1]), UInt8(fields[2]) != nil, UInt8(fields[3]) != nil else { return false }
        return a == 10 || (a == 172 && (16...31).contains(b)) || (a == 192 && b == 168) || (a == 100 && (64...127).contains(b))
    }
    static func endpoint(_ input: String) throws -> URL {
        let s = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard var c = URLComponents(string: s.contains("://") ? s : "http://" + s),
              c.scheme == "http" || c.scheme == "https", let host = c.host, privateHost(host),
              c.user == nil, c.password == nil, (c.path.isEmpty || c.path == "/"), c.query == nil, c.fragment == nil else {
            throw ProtocolError(message: "Saisis une adresse IPv4 privée, par exemple http://192.168.1.32:8768.")
        }
        c.port = c.port ?? 8768
        guard let port = c.port, (1...65535).contains(port), let url = c.url else { throw ProtocolError(message: "Port invalide.") }
        return url
    }
    static func credential(_ s: String) -> Bool {
        !s.isEmpty && s.utf8.count <= 256 && s.utf8.allSatisfy { $0 > 32 && $0 < 127 && $0 != 58 }
    }
    func validate() throws {
        _ = try Self.endpoint(base.absoluteString)
        guard Self.credential(token), token.count >= 16, pin.count == 4, pin.utf8.allSatisfy({ (48...57).contains($0) }) else { throw ProtocolError(message: "Jeton ou PIN invalide.") }
    }
    func request(_ path: String, method: String = "GET", query: [URLQueryItem] = []) throws -> URLRequest {
        guard var c = URLComponents(url: base, resolvingAgainstBaseURL: false) else { throw ProtocolError(message: "Adresse invalide") }
        c.path = path; c.queryItems = query.isEmpty ? nil : query
        guard let url = c.url else { throw ProtocolError(message: "Adresse invalide") }
        var r = URLRequest(url: url, timeoutInterval: 5)
        r.httpMethod = method; r.setValue(auth, forHTTPHeaderField: "Authorization")
        return r
    }
}

struct PairLink {
    let base: URL
    let code: String
    static func parse(_ raw: String) throws -> PairLink {
        guard let c = URLComponents(string: raw.trimmingCharacters(in: .whitespacesAndNewlines)) else { throw ProtocolError(message: "Lien invalide.") }
        var host: String?; var code: String?
        if c.scheme == "ifruit", c.host == "pair" {
            host = c.queryItems?.first(where: { $0.name == "host" })?.value
            code = c.queryItems?.first(where: { $0.name == "code" })?.value
        } else if c.path == "/setup", c.query == nil {
            var base = c; base.path = ""; base.fragment = nil
            host = base.string; code = c.fragment
        }
        guard let host = host, let code = code, code.count == 32, code.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else { throw ProtocolError(message: "Code QR expiré ou lien non reconnu.") }
        return PairLink(base: try Pairing.endpoint(host), code: code)
    }
}

struct Status: Decodable {
    let phone_visible, game_hooked, viewer, stowing, touch, view_only, scoped_input, frame_routes, camera, menu_touch, managed_app, back_only, landscape: Bool?
    let standby_notices, ws, call_handoff, confirm_touch: Bool?
    let ended_call_id: Int?
    let route_id: UInt32?
    let app: String?
    let notice: Notice?
    struct Notice: Decodable { let id: Int; let kind: String; let name: String; let body: String? }
    var route: UInt32 { route_id ?? 0 }
    var ready: Bool { phone_visible == true && game_hooked == true && viewer != false && stowing != true && view_only != true && scoped_input == true && frame_routes == true && route > 0 }
}

// Native host includes a stamped JPEG APP15 marker. Match the displayed frame to
// the current route before accepting input; never send an unstamped command.
enum JPEG {
    static let marker = Data([255,216,255,239,0,16,73,70,82,84,49,58])
    static func route(_ bytes: Data) -> UInt32 {
        guard bytes.count >= 22, bytes.prefix(12) == marker, bytes[bytes.startIndex+20] == 255,
              let hex = String(data: bytes.dropFirst(12).prefix(8), encoding: .ascii),
              hex.utf8.allSatisfy({ (48...57).contains($0) || (65...70).contains($0) }) else { return 0 }
        return UInt32(hex,radix:16) ?? 0
    }
}

struct MultipartParser {
    private var buffer = Data()
    private var length: Int?
    private let separator = Data([13,10,13,10])
    static let maxFrame = 4*1024*1024
    mutating func append(_ data: Data) throws -> [Data] {
        buffer.append(data)
        guard buffer.count <= Self.maxFrame + 128*1024 else { throw ProtocolError(message:"Flux vidéo trop volumineux") }
        var frames: [Data] = []
        while true {
            if length == nil {
                guard let range = buffer.range(of: separator) else {
                    if buffer.count > 16*1024 { throw ProtocolError(message:"En-tête vidéo invalide") }; break
                }
                guard range.lowerBound-buffer.startIndex <= 16*1024,
                      let head = String(data: buffer[..<range.lowerBound],encoding:.ascii) else { throw ProtocolError(message:"En-tête vidéo invalide") }
                buffer.removeSubrange(..<range.upperBound)
                let lines = head.components(separatedBy:"\r\n")
                let sizes = lines.compactMap { line -> Int? in
                    let p = line.split(separator:":",maxSplits:1)
                    guard p.count == 2, p[0].lowercased() == "content-length" else { return nil }
                    return Int(p[1].trimmingCharacters(in:.whitespaces))
                }
                guard sizes.count == 1, let size = sizes.first, (1...Self.maxFrame).contains(size) else { throw ProtocolError(message:"Taille d’image invalide") }
                length = size
            }
            guard let size = length, buffer.count >= size else { break }
            let jpeg = Data(buffer.prefix(size)); buffer.removeFirst(size); length = nil
            if jpeg.starts(with:[255,216]), jpeg.suffix(2) == Data([255,217]) { frames.append(jpeg) }
        }
        return frames
    }
}
