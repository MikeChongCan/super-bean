import SuperbeanPythonFFI
import Darwin
import Foundation

/// Use with trusted Python code. Native Python runs with the application's permissions.
public final class PythonPlugins: PluginRunner, @unchecked Sendable {
    private let home: URL
    private let moduleDirectory: URL
    private let deadlineMilliseconds: UInt64
    private let lock = NSLock()
    private enum Session {
        case starting
        case active
        case failed(LedgerError)
    }
    private var sessions: [mach_port_t: Session] = [:]

    private var caller: mach_port_t { pthread_mach_thread_np(pthread_self()) }

    public init(moduleDirectory: URL, bundle: Bundle = .main, deadlineMilliseconds: UInt64 = 1_500) throws {
        guard moduleDirectory.isFileURL, deadlineMilliseconds > 0, let resources = bundle.resourceURL else {
            throw LedgerError.Io(detail: "Invalid Python runtime configuration")
        }
        home = resources.appendingPathComponent("python", isDirectory: true)
        self.moduleDirectory = moduleDirectory
        self.deadlineMilliseconds = deadlineMilliseconds
    }

    public func prestart() throws {
        try lock.withLock {
            guard sessions[caller] == nil else {
                throw LedgerError.Io(detail: "Python is already loading a ledger")
            }
            let compat = home.appendingPathComponent("compat")
            if let error = bc_prestart(home.path, compat.path, moduleDirectory.path, deadlineMilliseconds) {
                let detail = String(cString: error)
                // No reservation was made. beginLoad can try again after file I/O.
                if detail == "Python already in use" { return }
                sessions[caller] = .failed(.Io(detail: detail))
            } else {
                sessions[caller] = .starting
            }
        }
    }

    public func beginLoad(paths: [String]) throws {
        try lock.withLock {
            if case .failed? = sessions[caller] { return }
            if case .starting? = sessions[caller] {
                if let error = bc_wait_ready() {
                    sessions[caller] = .failed(.Io(detail: String(cString: error)))
                } else {
                    sessions[caller] = .active
                }
                return
            }
            guard sessions[caller] == nil else {
                throw LedgerError.Io(detail: "Python is already loading a ledger")
            }
            let compat = home.appendingPathComponent("compat")
            if let error = bc_begin(home.path, compat.path, moduleDirectory.path, deadlineMilliseconds) {
                sessions[caller] = .failed(.Io(detail: String(cString: error)))
            } else {
                sessions[caller] = .active
            }
        }
    }

    public func send(frame: Data) throws {
        try lock.withLock {
            try checkActive()
            try frame.withUnsafeBytes { bytes in
                if let error = bc_send(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count) {
                    throw LedgerError.Io(detail: String(cString: error))
                }
            }
        }
    }

    public func poll(timeoutMs: UInt64) throws -> Data? {
        try lock.withLock {
            try checkActive()
            var bytes: UnsafeMutablePointer<UInt8>?
            var length = 0
            if let error = bc_poll(timeoutMs, &bytes, &length) {
                throw LedgerError.Io(detail: String(cString: error))
            }
            guard let bytes else { return nil }
            defer { bc_free(bytes, length) }
            return Data(bytes: bytes, count: length)
        }
    }

    public func endLoad() throws {
        lock.withLock {
            switch sessions.removeValue(forKey: caller) {
            case .active?, .starting?: bc_end()
            default: break
            }
        }
    }

    private func checkActive() throws {
        switch sessions[caller] {
        case .active: return
        case let .failed(error): throw error
        case nil, .starting: throw LedgerError.WorkerProtocol
        }
    }
}
