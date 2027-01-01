#if SUPERBEAN_FIXTURES
import SuperbeanWithPython
import Darwin
import Foundation

private struct CheckFailure: Error {
    let detail: String
}

private func check(_ condition: Bool, _ detail: String) throws {
    guard condition else { throw CheckFailure(detail: detail) }
}

private final class TimedRunner: PluginRunner, @unchecked Sendable {
    private let runner: PythonPlugins
    private let lock = NSLock()
    private var firstSend: UInt64?
    private var lastReply: UInt64?

    init(_ runner: PythonPlugins) { self.runner = runner }

    func prestart() throws { try runner.prestart() }
    func beginLoad(paths: [String]) throws { try runner.beginLoad(paths: paths) }

    func send(frame: Data) throws {
        lock.withLock { if firstSend == nil { firstSend = DispatchTime.now().uptimeNanoseconds } }
        try runner.send(frame: frame)
    }

    func poll(timeoutMs: UInt64) throws -> Data? {
        let reply = try runner.poll(timeoutMs: timeoutMs)
        if reply != nil { lock.withLock { lastReply = DispatchTime.now().uptimeNanoseconds } }
        return reply
    }

    func endLoad() throws { try runner.endLoad() }

    var milliseconds: Double? {
        lock.withLock {
            guard let firstSend, let lastReply else { return nil }
            return Double(lastReply - firstSend) / 1_000_000
        }
    }
}

@MainActor
func runStartupCheck() async {
    do {
        guard let resources = Bundle.main.resourceURL else { throw CheckFailure(detail: "Missing resources") }
        let runner = try PythonPlugins(moduleDirectory: resources.appendingPathComponent("Plugins"))
        let start = DispatchTime.now().uptimeNanoseconds
        try runner.beginLoad(paths: [])
        let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
        try runner.endLoad()
        _ = try await checkSample(resources: resources)
        #if targetEnvironment(simulator)
        // simctl needs the process handle before the short-lived probe exits.
        try await Task.sleep(for: .seconds(1))
        #endif
        print("SUPERBEAN cold_interpreter_startup_ms=\(elapsed)")
        exit(0)
    } catch {
        print("SUPERBEAN FAIL \(error)")
        exit(1)
    }
}

@MainActor
func runDeviceChecks() async {
    do {
        guard let resources = Bundle.main.resourceURL else {
            throw CheckFailure(detail: "Missing app resources")
        }
        let coldSample = try await checkSample(resources: resources)
        let fixtures = resources.appendingPathComponent("Fixtures")
        let report = try await Task.detached {
            let plugins = resources.appendingPathComponent("Plugins")
            try checkMobilePrestart(
                holder: PythonPlugins(moduleDirectory: plugins), runner: PythonPlugins(moduleDirectory: plugins)
            )
            let runner = try PythonPlugins(moduleDirectory: fixtures.appendingPathComponent("plugins"))
            return try runFixtures(root: fixtures.path, runner: runner)
        }.value
        let pluginBenchmark = try await benchmarkPlugin(resources: resources)
        let documents = try FileManager.default.url(
            for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        guard var contents = try JSONSerialization.jsonObject(with: Data(report.utf8)) as? [String: Any],
              let failures = contents["failures"] as? [[String: Any]] else {
            throw CheckFailure(detail: "Invalid fixture report")
        }
        contents["cold_sample_load_ms"] = coldSample
        contents["plugin_10000_load_ms"] = pluginBenchmark.load
        contents["plugin_10000_roundtrip_ms"] = pluginBenchmark.roundtrip
        contents["native_10000_load_ms"] = pluginBenchmark.native
        contents["plugin_10000_p95_ms"] = pluginBenchmark.load.sorted()[18]
        contents["native_10000_p95_ms"] = pluginBenchmark.native.sorted()[18]
        let json = try JSONSerialization.data(withJSONObject: contents, options: [.sortedKeys])
        try json.write(to: documents.appendingPathComponent("fixtures.json"), options: .atomic)
        print("SUPERBEAN fixtures: \(contents["ledgers"] ?? "?") ledgers, \(contents["comparisons"] ?? "?") comparisons, \(failures.count) differences, 10,000 transactions \(contents["load_10000_ms"] ?? "?") ms")
        print("SUPERBEAN cold sample \(coldSample) ms. 10,000 with plugin \(pluginBenchmark.load) ms, round trip \(pluginBenchmark.roundtrip) ms")
        try await checkDeadlines()
        try check(failures.isEmpty, "Fixture comparison failed")
        print("SUPERBEAN PASS")
        exit(0)
    } catch {
        print("SUPERBEAN FAIL \(error)")
        exit(1)
    }
}

private func checkSample(resources: URL) async throws -> Double {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.copyItem(at: resources.appendingPathComponent("Example"), to: root)
    defer { try? FileManager.default.removeItem(at: root) }
    let entry = root.appendingPathComponent("main.bean")
    let folder = try LedgerFolder(roots: [root])
    let runner = try PythonPlugins(moduleDirectory: resources.appendingPathComponent("Plugins"))
    let start = DispatchTime.now().uptimeNanoseconds
    let snapshot = try await folder.load(entry: entry, runner: runner)
    let coldLoad = Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
    let errors = try await snapshot.diagnostics(start: 0, count: .max)
    try check(errors.isEmpty, "Sample diagnostics: \(errors)")
    let result = try await snapshot.query(
        "SELECT narration FROM #transactions", today: "2026-01-02"
    )
    try check(result.rows.count == 2, "Sample query did not return both transactions")
    try check(result.text.contains("Lunch · Python"), "Sample Python plugin did not mark the transaction")
    let transaction = Transaction(flag: "*", payee: nil, narration: "Tea", tags: [], links: [], postings: [
        Posting(account: "Expenses:Food", amount: Amount(number: "1.00", currency: "USD"),
                cost: nil, price: nil, flag: nil, metadata: nil),
        Posting(account: "Assets:Cash", amount: Amount(number: "-1.00", currency: "USD"),
                cost: nil, price: nil, flag: nil, metadata: nil),
    ])
    let draft = Draft(date: "2026-01-03", metadata: [], kind: .transaction(transaction: transaction))
    let edit = try await snapshot.edit(index: snapshot.count(), operation: .insert(draft: draft))
    try await folder.write(edit)
    let updated = try await folder.load(entry: entry, runner: runner)
    let changed = try await updated.query("SELECT narration FROM #transactions", today: "2026-01-03")
    try check(changed.rows.count == 3 && changed.text.contains("Tea · Python"), "Saved transaction is missing")
    print("SUPERBEAN sample load, plugin, BQL and edit passed")
    return coldLoad
}

private func benchmarkPlugin(resources: URL) async throws -> (load: [Double], roundtrip: [Double], native: [Double]) {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let ledger = "plugin \"sample_plugin\"\n2000-01-01 open Assets:A USD\n2000-01-01 open Equity:B USD\n"
        + String(repeating: "2000-01-02 * \"Test\"\n  Assets:A 1.00 USD\n  Equity:B -1.00 USD\n", count: 10_000)
    let entry = root.appendingPathComponent("main.bean")
    try ledger.write(to: entry, atomically: true, encoding: .utf8)
    let folder = try LedgerFolder(roots: [root])
    let plainEntry = root.appendingPathComponent("plain.bean")
    try String(ledger.dropFirst("plugin \"sample_plugin\"\n".count)).write(to: plainEntry, atomically: true, encoding: .utf8)
    var loads: [Double] = [], roundtrips: [Double] = [], native: [Double] = []
    for _ in 0..<20 {
        var start = DispatchTime.now().uptimeNanoseconds
        let plain = try await folder.load(entry: plainEntry)
        native.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000)
        let count = try await plain.count()
        try check(count == 10_002, "Native transaction count differs")
        let runner = TimedRunner(try PythonPlugins(
            moduleDirectory: resources.appendingPathComponent("Plugins"), deadlineMilliseconds: 30_000
        ))
        start = DispatchTime.now().uptimeNanoseconds
        let snapshot = try await folder.load(entry: entry, runner: runner, prestartPython: true)
        loads.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1_000_000)
        let errors = try await snapshot.diagnostics(start: 0, count: .max)
        let table = try await snapshot.query(
            "SELECT count(*) FROM #transactions WHERE narration = 'Test · Python'", today: "2000-01-02"
        )
        guard errors.isEmpty, table.rows == [[.integer(value: "10000")]], let roundtrip = runner.milliseconds else {
            throw CheckFailure(detail: "10,000-transaction plugin result differs: \(errors), \(table.rows)")
        }
        roundtrips.append(roundtrip)
    }
    return (loads, roundtrips, native)
}

private func checkDeadlines() async throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let folder = try LedgerFolder(roots: [root])
    let entry = root.appendingPathComponent("main.bean")
    let runner = try PythonPlugins(moduleDirectory: root, deadlineMilliseconds: 100)
    let ledger = """
        2026-01-01 open Assets:Cash USD
        2026-01-01 open Equity:Opening USD
        2026-01-01 * "Initial"
          Assets:Cash 1.00 USD
          Equity:Opening -1.00 USD

        """
    try """
        __plugins__ = ("apply",)

        def apply(entries, options):
            while True:
                pass
        """.write(to: root.appendingPathComponent("spin.py"), atomically: true, encoding: .utf8)
    try """
        import time
        __plugins__ = ("apply",)

        def apply(entries, options):
            time.sleep(1)
            return entries, []
        """.write(to: root.appendingPathComponent("sleeping.py"), atomically: true, encoding: .utf8)
    try """
        from beancount.core import data
        __plugins__ = ("apply",)
        called = 0

        def apply(entries, options):
            global called
            called += 1
            return [
                value._replace(narration=str(called)) if isinstance(value, data.Transaction) else value
                for value in entries
            ], []
        """.write(to: root.appendingPathComponent("counting.py"), atomically: true, encoding: .utf8)

    func load(_ prefix: String) async throws -> LedgerSnapshot {
        try (prefix + ledger).write(to: entry, atomically: true, encoding: .utf8)
        return try await folder.load(entry: entry, runner: runner)
    }

    func checkTimedOut(_ names: String, losing worker: Bool) async throws {
        let start = DispatchTime.now().uptimeNanoseconds
        let result = try await load(names)
        let elapsed = (DispatchTime.now().uptimeNanoseconds - start) / 1_000_000
        let errors = try await result.diagnostics(start: 0, count: .max)
        try check(errors.contains {
            let message = $0.message.lowercased()
            return message.contains("timed out") || message.contains("deadline")
        }, "Missing timeout diagnostic: \(errors)")
        try check(elapsed < 900, "Application waited for the long C call")
        if worker {
            let previous = try await result.query("SELECT narration FROM #transactions", today: "2026-01-01")
            try check(previous.rows == [[.text(value: "1")]], "Last plugin result was lost")
        }
        print("SUPERBEAN \(worker ? "C deadline" : "trace deadline") \(elapsed) ms")
    }

    _ = try await load("plugin \"counting\"\n")
    try ("plugin \"spin\"\n" + ledger).write(to: entry, atomically: true, encoding: .utf8)
    let cancelled = Task { try await folder.load(entry: entry, runner: runner) }
    try await Task.sleep(for: .milliseconds(20))
    cancelled.cancel()
    do {
        _ = try await cancelled.value
        throw CheckFailure(detail: "Cancellation returned a snapshot")
    } catch LedgerError.Cancelled {}
    let restarted = try await load("plugin \"counting\"\n")
    let restartOutput = try await restarted.query("SELECT narration FROM #transactions", today: "2026-01-01")
    let restartErrors = try await restarted.diagnostics(start: 0, count: .max)
    try check(restartOutput.rows == [[.text(value: "1")]], "Plugin did not restart after cancellation: \(restartOutput.rows), \(restartErrors)")
    print("SUPERBEAN cancellation and restart passed")
    try await checkTimedOut("plugin \"spin\"\n", losing: false)
    for _ in 0..<2 {
        let loaded = try await load("plugin \"counting\"\n")
        let output = try await loaded.query("SELECT narration FROM #transactions", today: "2026-01-01")
        try check(output.rows == [[.text(value: "1")]], "Plugin did not restart with fresh module state")
    }
    try await checkTimedOut("plugin \"counting\"\nplugin \"sleeping\"\n", losing: true)
    try await Task.sleep(for: .milliseconds(1_050))
    let disabled = try await load("plugin \"counting\"\n")
    let errors = try await disabled.diagnostics(start: 0, count: .max)
    try check(errors.contains { $0.message.lowercased().contains("disable") }, "Python was enabled after the C deadline: \(errors)")
    print("SUPERBEAN Python stays disabled after a blocked plugin")
}
#endif
