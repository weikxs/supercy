import Foundation

/// What the history panel lists: the history, or one snippet group.
public enum PanelSource: Equatable {
    case history
    case group(String)
}

/// The snippet groups and their snippets as the panel uses them (FR-9.5). Every change goes
/// straight to the core; the groups are re-read after each one.
public final class SnippetShelf {
    private let engine: SupercyEngine
    /// Snippets listed at a time.
    static let limit: UInt32 = 200
    public private(set) var groups: [SnippetGroup] = []

    public init(engine: SupercyEngine) {
        self.engine = engine
        reloadGroups()
    }

    public func reloadGroups() {
        groups = (try? engine.snippetGroups()) ?? []
    }

    /// The history first, then each group.
    public var sources: [PanelSource] {
        [.history] + groups.map { .group($0.id) }
    }

    /// The source `step` places after `current`, wrapping around.
    public func source(from current: PanelSource, step: Int) -> PanelSource {
        let all = sources
        let index = all.firstIndex(of: current) ?? 0
        let count = all.count
        return all[((index + step) % count + count) % count]
    }

    public func group(_ id: String) -> SnippetGroup? {
        groups.first { $0.id == id }
    }

    /// The snippets of `group` matching `query` (all when it is empty).
    public func snippets(in group: String, query: String, mode: SearchMode) -> [Snippet] {
        (try? engine.searchSnippets(query: query, mode: mode, groupId: group, limit: Self.limit)) ?? []
    }

    // MARK: Changes (each throws the core's error, whose message can be shown)

    @discardableResult
    public func createGroup(named name: String) throws -> String {
        let id = try engine.createSnippetGroup(name: name)
        reloadGroups()
        return id
    }

    public func renameGroup(_ id: String, to name: String) throws {
        try engine.renameSnippetGroup(id: id, name: name)
        reloadGroups()
    }

    public func deleteGroup(_ id: String) throws {
        try engine.deleteSnippetGroup(id: id)
        reloadGroups()
    }

    @discardableResult
    public func add(title: String, text: String, to group: String) throws -> String {
        let id = try engine.addSnippet(groupId: group, title: title, text: text)
        reloadGroups()
        return id
    }

    public func update(_ id: String, title: String, text: String) throws {
        try engine.updateSnippet(id: id, title: title, text: text)
    }

    public func delete(_ id: String) throws {
        try engine.deleteSnippet(id: id)
        reloadGroups()
    }

    /// The row title of a snippet: its title, or the first line of its text.
    public static func title(of snippet: Snippet) -> String {
        if !snippet.title.isEmpty { return snippet.title }
        let line = snippet.text.split(separator: "\n", omittingEmptySubsequences: true).first.map(String.init) ?? ""
        return line.trimmingCharacters(in: .whitespaces)
    }
}
