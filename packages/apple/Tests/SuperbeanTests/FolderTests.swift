import Foundation
import Testing
@testable import Superbean

@Test func folderLoadsIncludesAndRejectsOutsideSymlink() async throws {
    let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let root = base.appendingPathComponent("ledger")
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: base) }

    let entry = root.appendingPathComponent("main.bean")
    try "include \"accounts.bean\"\n".write(to: entry, atomically: true, encoding: .utf8)
    try "2026-01-01 open Assets:Cash USD\n".write(
        to: root.appendingPathComponent("accounts.bean"), atomically: true, encoding: .utf8
    )
    let outside = base.appendingPathComponent("outside.bean")
    try "2026-01-01 open Assets:Outside USD\n".write(to: outside, atomically: true, encoding: .utf8)
    let link = root.appendingPathComponent("link.bean")
    try FileManager.default.createSymbolicLink(at: link, withDestinationURL: outside)

    let folder = try LedgerFolder(roots: [root])
    #expect(try await folder.load(entry: entry).count() == 1)
    #expect(try folder.exists(path: root.path))
    #expect(try folder.exists(path: entry.path))
    #expect(try !folder.exists(path: root.appendingPathComponent("main").path))
    #expect(try folder.exists(path: link.path) == false)
    #expect(throws: LedgerError.self) { try folder.read(path: link.path) }
    #expect(try folder.list(path: root.path).map(\.name) == ["accounts.bean", "main.bean"])
}

@Test func coordinatedWriteRejectsStaleHash() async throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let entry = root.appendingPathComponent("main.bean")
    let initial = "2026-01-01 open Assets:Cash USD\n"
    try initial.write(to: entry, atomically: true, encoding: .utf8)
    let folder = try LedgerFolder(roots: [root])
    let snapshot = try await folder.load(entry: entry)
    let edit = try await snapshot.edit(
        index: 0, operation: .insert(draft: Draft(date: "2026-01-01", metadata: [],
            kind: .open(account: "Assets:Bank", currencies: ["USD"], booking: nil)))
    )
    let changed = initial + "; outside change\n"
    try changed.write(to: entry, atomically: true, encoding: .utf8)
    do {
        try await folder.write(edit)
        Issue.record("A stale edit was saved")
    } catch LedgerError.Changed {}
    #expect(try String(contentsOf: entry, encoding: .utf8) == changed)
    try initial.write(to: entry, atomically: true, encoding: .utf8)
    try await folder.write(edit)
    #expect(try await folder.load(entry: entry).count() == 2)
}
