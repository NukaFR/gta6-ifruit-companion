// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation
import Security
import UIKit
import ImageIO

final class NoRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
}

final class API {
    let pairing: Pairing
    private let session = URLSession(configuration: .ephemeral, delegate: NoRedirect(), delegateQueue: nil)
    init(_ pairing: Pairing) { self.pairing = pairing }
    deinit { session.invalidateAndCancel() }
    func request(_ path: String, method: String = "GET", query: [URLQueryItem] = []) async throws -> Data {
        let (data, response) = try await session.data(for: pairing.request(path, method: method, query: query))
        guard let r = response as? HTTPURLResponse, (200..<300).contains(r.statusCode), data.count < 256*1024 else { throw ProtocolError(message: "Le serveur n’a pas accepté la requête.") }
        return data
    }
    func status() async throws -> Status { try JSONDecoder().decode(Status.self, from: await request("/api/status")) }
    static func redeem(_ link: PairLink) async throws -> Pairing {
        let session = URLSession(configuration: .ephemeral, delegate: NoRedirect(), delegateQueue:nil)
        defer { session.invalidateAndCancel() }
        var r = URLRequest(url:link.base.appendingPathComponent("pair"),timeoutInterval:5)
        r.httpMethod = "POST"; r.setValue("Pair \(link.code)",forHTTPHeaderField:"Authorization")
        let (data,response) = try await session.data(for:r)
        guard (response as? HTTPURLResponse)?.statusCode == 200, data.count < 4096 else { throw ProtocolError(message:"Appairage refusé. Génère un nouveau QR.") }
        struct Reply: Decodable { let token,pin:String; let port:Int }
        let reply = try JSONDecoder().decode(Reply.self,from:data)
        guard (1...65535).contains(reply.port), var c = URLComponents(url:link.base,resolvingAgainstBaseURL:false) else { throw ProtocolError(message:"Réponse d’appairage invalide") }
        c.port = reply.port
        guard let base = c.url else { throw ProtocolError(message:"Adresse invalide") }
        let p = Pairing(base:base,token:reply.token,pin:reply.pin); try p.validate(); return p
    }
}

// Credentials never leave the device except in headers to the explicitly selected host.
enum Vault {
    static let query: [String:Any] = [kSecClass as String:kSecClassGenericPassword,kSecAttrService as String:"fr.nukafr.ifruitcompanion",kSecAttrAccount as String:"pairing"]
    static func save(_ p: Pairing) throws {
        let data = try JSONEncoder().encode(p)
        let updated = SecItemUpdate(query as CFDictionary,[kSecValueData as String:data] as CFDictionary)
        if updated == errSecItemNotFound {
            var q = query; q[kSecValueData as String] = data; q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            guard SecItemAdd(q as CFDictionary,nil) == errSecSuccess else { throw ProtocolError(message:"Impossible de sauvegarder dans le trousseau.") }
        } else if updated != errSecSuccess { throw ProtocolError(message:"Impossible de mettre à jour le trousseau.") }
    }
    static func load() -> Pairing? {
        var q = query; q[kSecReturnData as String] = true; q[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?; guard SecItemCopyMatching(q as CFDictionary,&result) == errSecSuccess, let d = result as? Data, let p = try? JSONDecoder().decode(Pairing.self,from:d), (try? p.validate()) != nil else { return nil }; return p
    }
    static func clear() { SecItemDelete(query as CFDictionary) }
}

struct VideoFrame {
    let image: UIImage
    let route: UInt32
    let stamp: TimeInterval
}

// URLSession handles TLS, HTTP chunking and cancellation. Some URLSession
// versions deliver each MIME part as a response; support both representations.
final class VideoStream: NSObject, URLSessionDataDelegate {
    let onFrame: (VideoFrame)->Void
    let onEnd: ()->Void
    private var parser = MultipartParser()
    private var part: Data? = nil
    private var partLength: Int? = nil
    private var session: URLSession?
    private let queue = OperationQueue()
    init(onFrame: @escaping(VideoFrame)->Void,onEnd:@escaping()->Void) { self.onFrame=onFrame;self.onEnd=onEnd;queue.maxConcurrentOperationCount=1 }
    func start(_ p: Pairing) throws {
        var r = try p.request("/stream"); r.timeoutInterval=6
        r.setValue("multipart/x-mixed-replace",forHTTPHeaderField:"Accept")
        let config = URLSessionConfiguration.ephemeral; config.timeoutIntervalForResource=86400
        let s=URLSession(configuration:config,delegate:self,delegateQueue:queue);session=s;s.dataTask(with:r).resume()
    }
    func stop() { session?.invalidateAndCancel();session=nil }
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping(URLRequest?)->Void) { completionHandler(nil) }
    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse, completionHandler: @escaping(URLSession.ResponseDisposition)->Void) {
        guard let http=response as? HTTPURLResponse, http.statusCode == 200 else { completionHandler(.cancel);return }
        let mime = response.mimeType?.lowercased() ?? ""
        if mime == "image/jpeg" {
            if let old=part, !old.isEmpty { emit(old) }
            part=Data(); let n=response.expectedContentLength
            guard n <= Int64(MultipartParser.maxFrame) else { completionHandler(.cancel); return }
            partLength = n>0 ? Int(n) : nil
        } else if mime == "multipart/x-mixed-replace" { part=nil;partLength=nil }
        else { completionHandler(.cancel);return }
        completionHandler(.allow)
    }
    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        if part != nil {
            part?.append(data)
            guard let p=part, p.count<=MultipartParser.maxFrame else { dataTask.cancel();return }
            if let n=partLength, p.count>=n { guard p.count==n else { dataTask.cancel();return }; emit(p);part=Data() }
        } else { do { if let last=try parser.append(data).last { emit(last) } } catch { dataTask.cancel() } }
    }
    private func emit(_ data:Data) {
        guard data.count>=4, data.starts(with:[255,216]), data.suffix(2)==Data([255,217]), let source=CGImageSourceCreateWithData(data as CFData,nil), let props=CGImageSourceCopyPropertiesAtIndex(source,0,nil) as? [CFString:Any], let w=props[kCGImagePropertyPixelWidth] as? Int, let h=props[kCGImagePropertyPixelHeight] as? Int, w>0,h>0,w<=4096,h<=4096,w*h<=4*1024*1024, let cg=CGImageSourceCreateImageAtIndex(source,0,[kCGImageSourceShouldCacheImmediately:true] as CFDictionary) else { return }
        onFrame(VideoFrame(image:UIImage(cgImage:cg),route:JPEG.route(data),stamp:ProcessInfo.processInfo.systemUptime))
    }
    func urlSession(_ session:URLSession,task:URLSessionTask,didCompleteWithError error:Error?) { onEnd();session.finishTasksAndInvalidate() }
}
