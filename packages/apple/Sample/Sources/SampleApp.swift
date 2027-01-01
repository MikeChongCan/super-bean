import SuperbeanWithPython
import Foundation
import SwiftUI
import UniformTypeIdentifiers

@main
struct SampleApp: App {
    var body: some Scene {
        WindowGroup {
            LedgerView()
                .task {
                    #if SUPERBEAN_FIXTURES
                    if ProcessInfo.processInfo.arguments.contains("--startup") {
                        await runStartupCheck()
                    } else if ProcessInfo.processInfo.arguments.contains("--fixtures") {
                        await runDeviceChecks()
                    }
                    #endif
                }
        }
    }
}

private struct LedgerView: View {
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @State private var folder: LedgerFolder?
    @State private var pluginRunner: PythonPlugins?
    @State private var entry: URL?
    @State private var choices: [URL] = []
    @State private var selectingEntry = false
    @State private var snapshot: LedgerSnapshot?
    @State private var diagnostics: [Diagnostic] = []
    @State private var balances: [BalanceRow] = []
    @State private var transactions: [Directive] = []
    @State private var directiveOffset: UInt32 = 0
    @State private var directiveCount: UInt64 = 0
    @State private var busy = false
    @State private var importing = false
    @State private var status = ""
    @State private var result = ""
    @State private var sql = "SELECT date, narration FROM #transactions"
    @State private var narration = ""
    @State private var amount = ""
    @State private var debit = "Expenses:Food"
    @State private var credit = "Assets:Cash"
    @State private var currency = "USD"

    var body: some View {
        NavigationStack {
            Form {
                Section("Ledger") {
                    Button("Open sample ledger") { perform(openExample) }
                    Button("Open ledger folder") { importing = true }
                    if busy { ProgressView("Loading...") }
                    if !status.isEmpty { Text(status) }
                }
                if snapshot != nil {
                    Section("Diagnostics") {
                        if diagnostics.isEmpty { Text("No diagnostics") }
                        ForEach(Array(diagnostics.enumerated()), id: \.offset) { item in
                            Text("\(URL(fileURLWithPath: item.element.filename).lastPathComponent):\(item.element.line) \(item.element.message)")
                        }
                    }
                    Section("Balances") {
                        ForEach(balances, id: \.account) { row in
                            if dynamicTypeSize.isAccessibilitySize {
                                VStack(alignment: .leading) {
                                    Text(row.account)
                                    Text(balanceText(row)).multilineTextAlignment(.trailing)
                                        .frame(maxWidth: .infinity, alignment: .trailing)
                                }.accessibilityElement(children: .combine)
                            } else {
                                HStack(alignment: .top) {
                                    Text(row.account).frame(maxWidth: .infinity, alignment: .leading)
                                    Text(balanceText(row)).multilineTextAlignment(.trailing)
                                        .frame(maxWidth: .infinity, alignment: .trailing)
                                }.accessibilityElement(children: .combine)
                            }
                        }
                    }
                    Section("Transactions") {
                        ForEach(transactions, id: \.index) { directive in
                            if case let .transaction(transaction) = directive.kind {
                                VStack(alignment: .leading) {
                                    Text("\(directive.date) \(transaction.narration)")
                                    ForEach(Array(transaction.postings.enumerated()), id: \.offset) { item in
                                        let posting = item.element
                                        VStack(alignment: .leading) {
                                            Text(posting.account).fixedSize(horizontal: false, vertical: true)
                                            Text("\(posting.amount.number) \(posting.amount.currency)")
                                                .frame(maxWidth: .infinity, alignment: .trailing)
                                        }.foregroundStyle(.secondary)
                                    }
                                }
                                .accessibilityElement(children: .combine)
                            }
                        }
                        if UInt64(directiveOffset) < directiveCount {
                            Button("Load more transactions") { perform(readTransactionPage) }
                        }
                    }
                    Section("BQL Query") {
                        TextField("Enter BQL query", text: $sql, axis: .vertical)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                        Button("Run query") { perform(query) }
                        if !result.isEmpty {
                            ScrollView(.horizontal) {
                                Text(result).font(.body.monospaced())
                            }
                            .accessibilityLabel("Query results")
                            .accessibilityValue(result)
                        }
                    }
                    Section("Add Transaction") {
                        TextField("Narration", text: $narration)
                        TextField("Debit account", text: $debit).autocorrectionDisabled()
                        TextField("Credit account", text: $credit).autocorrectionDisabled()
                        TextField("Amount", text: $amount).keyboardType(.decimalPad)
                        TextField("Currency", text: $currency).autocorrectionDisabled()
                        Button("Save transaction") { perform(addTransaction) }
                    }
                }
            }
            .disabled(busy)
            .navigationTitle("Superbean Sample")
            .fileImporter(isPresented: $importing, allowedContentTypes: [.folder]) { outcome in
                perform { try await openFolder(outcome.get()) }
            }
            .confirmationDialog("Select entry file", isPresented: $selectingEntry, titleVisibility: .visible) {
                ForEach(choices, id: \.self) { url in
                    Button(url.lastPathComponent) { perform { try await load(url) } }
                }
            }
        }
    }

    private func balanceText(_ row: BalanceRow) -> String {
        row.lots.map { lot in
            var text = "\(lot.units.number) \(lot.units.currency)"
            if let cost = lot.cost {
                let parts = ["\(cost.number) \(cost.currency)", cost.date, cost.label].compactMap { $0 }
                text += " {\(parts.joined(separator: ", "))}"
            }
            return text
        }.joined(separator: "\n")
    }

    private func perform(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        status = ""
        Task {
            defer { busy = false }
            do { try await operation() }
            catch let error as LedgerError {
                if case .Changed = error {
                    status = "File contents changed. Reopen the ledger before saving."
                } else {
                    status = String(describing: error)
                }
            } catch {
                status = error.localizedDescription
            }
        }
    }

    private func openExample() async throws {
        guard let resources = Bundle.main.resourceURL else { throw CocoaError(.fileNoSuchFile) }
        let bundled = resources.appendingPathComponent("Example")
        let documents = try FileManager.default.url(
            for: .documentDirectory, in: .userDomainMask, appropriateFor: nil, create: true
        )
        let example = documents.appendingPathComponent("Example")
        try await Task.detached {
            if !FileManager.default.fileExists(atPath: example.path) {
                try FileManager.default.copyItem(at: bundled, to: example)
            }
        }.value
        let runner = try PythonPlugins(moduleDirectory: resources.appendingPathComponent("Plugins"))
        try await openFolder(example, runner: runner)
    }

    private func openFolder(_ root: URL, runner: PythonPlugins? = nil) async throws {
        let selected = try LedgerFolder(roots: [root])
        let entries = try await Task.detached {
            try selected.list(path: root.path).filter {
                !$0.directory && $0.name.hasSuffix(".bean")
            }.map { root.appendingPathComponent($0.name) }
        }.value
        guard !entries.isEmpty else {
            status = "No .bean files found in this folder."
            return
        }
        folder = selected
        pluginRunner = runner
        entry = nil
        snapshot = nil
        result = ""
        if entries.count == 1 {
            try await load(entries[0])
        } else {
            choices = entries
            selectingEntry = true
        }
    }

    private func load(_ url: URL) async throws {
        guard let folder else { return }
        let loaded = try await folder.load(entry: url, runner: pluginRunner)
        let options = try await loaded.options()
        diagnostics = try await loaded.diagnostics(start: 0, count: .max)
        balances = try await loaded.accounts(at: nil, children: true, start: 0, count: .max)
        directiveCount = try await loaded.count()
        transactions = []
        directiveOffset = 0
        snapshot = loaded
        entry = url
        if let operating = options.operatingCurrency.first { currency = operating }
        try await readTransactionPage()
        status = "Loaded \(url.lastPathComponent)"
    }

    private func readTransactionPage() async throws {
        guard let snapshot else { return }
        repeat {
            let page = try await snapshot.directives(start: directiveOffset, count: 100)
            guard !page.isEmpty else { return }
            directiveOffset += UInt32(page.count)
            let matches = page.filter {
                if case .transaction = $0.kind { return true }
                return false
            }
            transactions.append(contentsOf: matches)
            if !matches.isEmpty { return }
        } while UInt64(directiveOffset) < directiveCount
    }

    private var today: String {
        let date = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: Date())
        return String(format: "%04d-%02d-%02d", date.year ?? 0, date.month ?? 0, date.day ?? 0)
    }

    private func query() async throws {
        guard let snapshot else { return }
        result = try await snapshot.query(sql, today: today).text
    }

    private func addTransaction() async throws {
        guard let folder, let snapshot, let entry else { return }
        let number = amount.trimmingCharacters(in: .whitespaces)
        guard number.range(of: #"^[0-9]+(\.[0-9]+)?$"#, options: .regularExpression) != nil,
              number.contains(where: { "123456789".contains($0) }),
              !narration.isEmpty, !debit.isEmpty, !credit.isEmpty, credit != debit, !currency.isEmpty else {
            status = "Please enter a narration, two distinct accounts, a positive amount, and a currency."
            return
        }
        let postings = [
            Posting(account: debit, amount: Amount(number: number, currency: currency),
                    cost: nil, price: nil, flag: nil, metadata: nil),
            Posting(account: credit, amount: Amount(number: "-" + number, currency: currency),
                    cost: nil, price: nil, flag: nil, metadata: nil),
        ]
        let draft = Draft(date: today, metadata: [], kind: .transaction(transaction: Transaction(
            flag: "*", payee: nil, narration: narration, tags: [], links: [], postings: postings
        )))
        let edit = try await snapshot.edit(index: directiveCount, operation: .insert(draft: draft))
        try await folder.write(edit)
        narration = ""
        amount = ""
        result = ""
        try await load(entry)
        status = "Transaction saved."
    }
}
