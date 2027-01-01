import Foundation

let sample = try String(contentsOfFile: "crates/uniffi/tests/sample.bean", encoding: .utf8)
let number = "12345678901234567890123456.00"

struct Failure: Error, CustomStringConvertible {
    let description = "foreign failure"
}

final class Files: FileSource {
    let text: String?
    let gate: @Sendable () -> Void
    init(_ text: String?, gate: @escaping @Sendable () -> Void = {}) {
        self.text = text
        self.gate = gate
    }
    func read(path: String) throws -> FileData {
        gate()
        guard let text else { throw Failure() }
        return FileData(bytes: Data((path == "/part" ? sample : text).utf8), modifiedNs: 0)
    }
    func list(path: String) -> [Child] { [Child(name: "part", directory: false)] }
    func exists(path: String) -> Bool { path == "/part" }
}

func load(_ text: String?) throws -> Ledger {
    try Loader().load(file: "/root", roots: ["/"], files: Files(text), runner: nil)
}

func pages(_ s: Ledger, count: Int) throws {
    let size = try s.count()
    precondition(size == count)
    for i in stride(from: 0, to: count, by: 1024) {
        let page = try s.directives(start: UInt32(i), count: 1024)
        precondition(page.count == min(1024, count - i))
        for (j, row) in page.enumerated() {
            precondition(row.index == i + j)
            if count == 100_000 { precondition(row.line == i + j + 1) }
        }
    }
    let empty = try s.directives(start: UInt32(count), count: 1)
    precondition(empty.isEmpty)
}

func measure<T>(_ name: String, _ work: () throws -> T) rethrows -> T {
    let start = DispatchTime.now().uptimeNanoseconds
    let result = try work()
    let elapsed = DispatchTime.now().uptimeNanoseconds - start
    var usage = rusage()
    precondition(getrusage(RUSAGE_SELF, &usage) == 0)
    print("\(name) \(Double(elapsed) / 1e6) ms, process peak RSS \(usage.ru_maxrss) bytes")
    return result
}

func benchmark() throws {
    let lines = sample.split(separator: "\n")
    let text = lines.prefix(2).joined(separator: "\n") + "\n" +
        String(repeating: lines.dropFirst(2).joined(separator: "\n") + "\n", count: 10_000)
    let ledger = try measure("Swift load 10000 transactions") { try load(text) }
    let errors = try ledger.errors(start: 0, count: 1)
    precondition(errors.isEmpty, "\(errors)")
    try measure("Swift read 10002 directives") { try pages(ledger, count: 10_002) }
}

if CommandLine.arguments.contains("--benchmark") {
    try benchmark()
    exit(0)
}

let s = try load("include \"pa*\"\nplugin \"missing_plugin\"\n")
let errors = try s.errors(start: 0, count: 10)
precondition(errors.map(\.code) == ["plugin-unavailable"])
let d = try s.directives(start: 2, count: 1)[0]
guard case .transaction(let tx) = d.kind else { fatalError() }
precondition(tx.narration == "東京 ☕" && tx.postings[0].amount.number == number)
let table = try s.query(sql: "select position limit 1", today: d.date, numberify: false)
guard case .position(let lot) = table.rows[0][0] else { fatalError() }
precondition(lot.units.number == number)
let draft = Draft(date: d.date, metadata: [], kind: .commodity(currency: "CAD"))
for op in [Operation.insert(draft: draft), .replace(draft: draft), .delete] {
    let e = try s.edit(index: d.index, operation: op)
    precondition(e.filename == "/part" && e.hash.count == 32)
    let out = try applyEdit(edit: e, current: sample)
    precondition(out.contains("commodity CAD") == (op != .delete))
    precondition(out.contains("東京") == (op == .insert(draft: draft)))
    do {
        _ = try applyEdit(edit: e, current: sample + " ")
        fatalError("stale edit")
    } catch LedgerError.Changed {}
}
let failure = try load(nil).errors(start: 0, count: 1)
precondition(failure[0].message.contains("foreign failure"), "\(failure)")
let loader = Loader()
let entered = DispatchSemaphore(value: 0)
let release = DispatchSemaphore(value: 0)
DispatchQueue.global().async {
    precondition(entered.wait(timeout: .now() + 10) == .success)
    loader.cancel()
    release.signal()
}
let files = Files(sample) {
    entered.signal()
    precondition(release.wait(timeout: .now() + 10) == .success)
}
do {
    _ = try loader.load(file: "/root", roots: ["/"], files: files, runner: nil)
    fatalError("not cancelled")
} catch LedgerError.Cancelled {}
try pages(load(String(repeating: "2025-01-01 event \"a\" \"b\"\n", count: 100_000)), count: 100_000)
print("Swift passed")
