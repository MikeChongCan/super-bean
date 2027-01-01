import SuperbeanWithPython
import Foundation

// MOBILE-19. Hold the shared host only while the second load tries to prestart it.
private final class BusyAtPrestart: PluginRunner {
    init(holder: PythonPlugins, runner: PythonPlugins) { self.holder = holder; self.runner = runner }
    let holder: PythonPlugins
    let runner: PythonPlugins

    func prestart() throws {
        try holder.beginLoad(paths: [])
        try runner.prestart()
        try holder.endLoad()
    }

    func beginLoad(paths: [String]) throws { try runner.beginLoad(paths: paths) }
    func send(frame: Data) throws { try runner.send(frame: frame) }
    func poll(timeoutMs: UInt64) throws -> Data? { try runner.poll(timeoutMs: timeoutMs) }
    func endLoad() throws { try runner.endLoad() }
}

@main
struct MacSmoke {
    static func main() async throws {
        let resources = Bundle.main.resourceURL!
        let directory = resources.appendingPathComponent("Example")
        let folder = try LedgerFolder(roots: [directory])
        let plugins = resources.appendingPathComponent("Plugins")
        let runner = try PythonPlugins(moduleDirectory: plugins)
        let busy = try BusyAtPrestart(holder: PythonPlugins(moduleDirectory: plugins), runner: runner)
        for worker: any PluginRunner in [runner, busy] {
            let result = try await folder.load(entry: directory.appendingPathComponent("main.bean"), runner: worker)
            let errors = try await result.diagnostics(start: 0, count: .max)
            let table = try await result.query("SELECT narration FROM #transactions", today: "2026-01-03")
            guard errors.isEmpty, table.rows.count == 2, table.text.contains("Lunch · Python") else {
                print("SUPERBEAN macOS sample plugin failed: \(errors)")
                exit(1)
            }
        }
        print("SUPERBEAN macOS plugin PASS")
    }
}
