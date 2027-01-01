import Foundation

/// Keep the original picker URLs. Security scopes belong to those URLs.
public final class LedgerFolder: FileSource {
    private let roots: [URL]

    public init(roots: [URL]) throws {
        guard !roots.isEmpty, roots.allSatisfy(\.isFileURL) else {
            throw LedgerError.Io(detail: "Select at least one ledger folder")
        }
        self.roots = roots
    }

    public func load(entry: URL, runner: (any PluginRunner)? = nil, prestartPython: Bool = false) async throws -> LedgerSnapshot {
        let loader = Loader()
        if prestartPython { loader.prestartPython() }
        let work = Task.detached {
            try self.withAccess {
                let file = try self.authorized(entry.path)
                let roots = self.roots.map { $0.resolvingSymlinksInPath().path }
                return try LedgerSnapshot(loader.load(
                    file: file.path, roots: roots, files: self, runner: runner
                ))
            }
        }
        return try await withTaskCancellationHandler {
            try await work.value
        } onCancel: {
            loader.cancel()
        }
    }

    public func read(path: String) throws -> FileData {
        try withAccess {
            try checkedIO {
                let file = try authorized(path)
                let values = try file.resourceValues(forKeys: [.isRegularFileKey, .contentModificationDateKey])
                guard values.isRegularFile == true else { throw CocoaError(.fileReadNoSuchFile) }
                let seconds = values.contentModificationDate?.timeIntervalSince1970 ?? 0
                return try FileData(bytes: Data(contentsOf: file), modifiedNs: Int64(exactly: (seconds * 1_000_000_000).rounded()) ?? 0)
            }
        }
    }

    public func list(path: String) throws -> [Child] {
        try withAccess {
            try checkedIO {
                let folder = try authorized(path)
                let children = try FileManager.default.contentsOfDirectory(
                    at: folder, includingPropertiesForKeys: nil
                )
                return try children.compactMap { child in
                    guard let target = try? authorized(child.path) else { return nil }
                    let values = try target.resourceValues(forKeys: [.isDirectoryKey])
                    return Child(name: child.lastPathComponent, directory: values.isDirectory == true)
                }.sorted { $0.name < $1.name }
            }
        }
    }

    public func exists(path: String) throws -> Bool {
        withAccess {
            guard let url = try? authorized(path) else { return false }
            return FileManager.default.fileExists(atPath: url.path)
        }
    }

    /// Coordinate the hash check and atomic replacement with document providers.
    public func write(_ edit: Edit) async throws {
        try await Task.detached {
            try self.withAccess {
                try self.checkedIO {
                    let target = try self.authorized(edit.filename)
                    var error: NSError?
                    var outcome: Result<Void, Error>?
                    NSFileCoordinator().coordinate(writingItemAt: target, options: .forReplacing, error: &error) { url in
                        outcome = Result {
                            let destination = try self.authorized(url.path)
                            let bytes = try Data(contentsOf: destination)
                            guard let current = String(data: bytes, encoding: .utf8) else {
                                throw CocoaError(.fileReadInapplicableStringEncoding)
                            }
                            let updated = try applyEdit(edit: edit, current: current)
                            try Data(updated.utf8).write(to: destination, options: .atomic)
                        }
                    }
                    if let error { throw error }
                    guard let outcome else { throw CocoaError(.fileWriteUnknown) }
                    try outcome.get()
                }
            }
        }.value
    }

    private func withAccess<T>(_ operation: () throws -> T) rethrows -> T {
        let scoped = roots.filter { $0.startAccessingSecurityScopedResource() }
        defer { for root in scoped.reversed() { root.stopAccessingSecurityScopedResource() } }
        return try operation()
    }

    private func authorized(_ path: String) throws -> URL {
        guard path.hasPrefix("/") else { throw LedgerError.Io(detail: "Expected an absolute path") }
        let url = URL(fileURLWithPath: path).resolvingSymlinksInPath()
        let components = url.pathComponents
        guard roots.contains(where: { components.starts(with: $0.resolvingSymlinksInPath().pathComponents) }) else {
            throw LedgerError.Io(detail: "Path is outside the authorized folders")
        }
        return url
    }

    private func checkedIO<T>(_ body: () throws -> T) throws -> T {
        do { return try body() }
        catch let error as LedgerError { throw error }
        catch { throw LedgerError.Io(detail: error.localizedDescription) }
    }
}

public struct LedgerSnapshot: Sendable {
    private let snapshot: Ledger

    fileprivate init(_ snapshot: Ledger) { self.snapshot = snapshot }

    public func count() async throws -> UInt64 {
        try await Task.detached { try snapshot.count() }.value
    }

    public func directives(start: UInt32, count: UInt32) async throws -> [Directive] {
        try await Task.detached { try snapshot.directives(start: start, count: count) }.value
    }

    public func diagnostics(start: UInt32, count: UInt32) async throws -> [Diagnostic] {
        try await Task.detached { try snapshot.errors(start: start, count: count) }.value
    }

    public func prices(start: UInt32, count: UInt32) async throws -> [Price] {
        try await Task.detached { try snapshot.prices(start: start, count: count) }.value
    }

    public func accounts(at: String? = nil, children: Bool = false, start: UInt32, count: UInt32) async throws -> [BalanceRow] {
        try await Task.detached { try snapshot.accounts(at: at, children: children, start: start, count: count) }.value
    }

    public func options() async throws -> Options {
        try await Task.detached { try snapshot.options() }.value
    }

    public func query(_ sql: String, today: String, numberify: Bool = false) async throws -> Table {
        try await Task.detached { try snapshot.query(sql: sql, today: today, numberify: numberify) }.value
    }

    public func edit(index: UInt64, operation: Operation) async throws -> Edit {
        try await Task.detached { try snapshot.edit(index: index, operation: operation) }.value
    }
}
