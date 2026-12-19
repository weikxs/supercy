import Foundation

/// A published release.
public struct ReleaseInfo: Equatable {
    /// Its version, without the leading "v".
    public let version: String
    /// Its page on GitHub.
    public let page: URL
}

/// What an update check found.
public enum UpdateCheckResult: Equatable {
    /// This is the newest version (or newer).
    case upToDate(current: String)
    /// A newer release exists.
    case available(ReleaseInfo)
    /// Nothing has been published yet.
    case noRelease
    /// The check did not get an answer.
    case failed
}

/// Fetches a URL: `URLSession` in the app, a fake in tests.
public protocol ReleaseFetching {
    /// Calls back with the body and HTTP status, or `nil` when there was no answer.
    func fetch(_ request: URLRequest, completion: @escaping ((data: Data, status: Int)?) -> Void)
}

/// Asks GitHub whether a newer Supercy was released (FR-8.15). Only when the user chooses
/// Check for Updates (Q9: never in the background). The one request carries no user data:
/// no cookies, no identifiers, nothing from the history; it is answered on the main thread.
public final class UpdateChecker {
    public static let latestReleaseURL = URL(string: "https://api.github.com/repos/weikxs/supercy/releases/latest")!
    /// Release pages must be on GitHub; anything else in the answer is ignored.
    static let pageHost = "github.com"
    private let fetcher: ReleaseFetching

    public init(fetcher: ReleaseFetching) {
        self.fetcher = fetcher
    }

    /// Checks once and calls back on the main thread.
    public func check(currentVersion: String, completion: @escaping (UpdateCheckResult) -> Void) {
        fetcher.fetch(Self.request()) { answer in
            let result = answer.map { Self.result(data: $0.data, status: $0.status, current: currentVersion) } ?? .failed
            DispatchQueue.main.async { completion(result) }
        }
    }

    /// The request: GitHub's public release API, without cookies or cache.
    static func request() -> URLRequest {
        var request = URLRequest(url: latestReleaseURL, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 15)
        request.httpShouldHandleCookies = false
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("Supercy", forHTTPHeaderField: "User-Agent")
        return request
    }

    /// Reads GitHub's answer.
    static func result(data: Data, status: Int, current: String) -> UpdateCheckResult {
        if status == 404 { return .noRelease }
        guard status == 200,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let tag = object["tag_name"] as? String,
              let link = object["html_url"] as? String,
              let page = URL(string: link), page.scheme == "https", page.host == pageHost else { return .failed }
        let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
        guard isNewer(version, than: current) else { return .upToDate(current: current) }
        return .available(ReleaseInfo(version: version, page: page))
    }

    /// Whether version `a` is newer than `b`: numeric parts compared in order; a pre-release
    /// ("1.0.0-beta.1") comes before its release.
    static func isNewer(_ a: String, than b: String) -> Bool {
        let (aCore, aPre) = split(a)
        let (bCore, bPre) = split(b)
        for index in 0..<max(aCore.count, bCore.count) {
            let x = index < aCore.count ? aCore[index] : 0
            let y = index < bCore.count ? bCore[index] : 0
            if x != y { return x > y }
        }
        switch (aPre, bPre) {
        case (nil, .some): return true
        case let (.some(x), .some(y)): return x.compare(y, options: .numeric) == .orderedDescending
        default: return false
        }
    }

    private static func split(_ version: String) -> (core: [Int], pre: String?) {
        let parts = version.split(separator: "-", maxSplits: 1).map(String.init)
        let core = (parts.first ?? "").split(separator: ".").map { Int($0) ?? 0 }
        return (core, parts.count > 1 ? parts[1] : nil)
    }
}

/// Fetches with an ephemeral `URLSession`: nothing is stored, no cookies are sent.
public final class URLSessionReleaseFetcher: ReleaseFetching {
    private let session = URLSession(configuration: .ephemeral)

    public init() {}

    /// A session lives until invalidated; the request under way still finishes.
    deinit { session.finishTasksAndInvalidate() }

    public func fetch(_ request: URLRequest, completion: @escaping ((data: Data, status: Int)?) -> Void) {
        session.dataTask(with: request) { data, response, _ in
            guard let data, let status = (response as? HTTPURLResponse)?.statusCode else {
                completion(nil)
                return
            }
            completion((data, status))
        }.resume()
    }
}
