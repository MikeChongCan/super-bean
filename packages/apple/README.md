# Apple Package

Prebuilt XCFrameworks (`SuperbeanFFI.xcframework.zip`, `SuperbeanPythonFFI.xcframework.zip`, `Python.xcframework.zip`), `superbean-apple-swift.tar.gz`, and SwiftPM checksums (`XCFRAMEWORK_CHECKSUMS.txt`) are published on every **Canary** and **Release** build at [GitHub Releases](https://github.com/MikeChongCan/superbean/releases).

To build from source on an Apple Silicon Mac supporting arm64 iOS devices, iOS Simulator, and macOS, install Xcode, XcodeGen, `super-build`, `simslim`, `jq`, and Rust, then run from the repository root:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin
packages/apple/Scripts/build
```

Outputs are written under `packages/apple/Artifacts`. Add `packages/apple` as a local Swift package in Xcode and select one product per app:

- `Superbean` — core engine without Python. Build only this product with `packages/apple/Scripts/build core`.
- `SuperbeanWithPython` — full Swift API plus `PythonPlugins` using CPython 3.15.3 (official python.org XCFramework on iOS; standalone CPython framework on macOS).

When selecting `SuperbeanWithPython`, add a Bash Run Script build phase placed after **Copy Bundle Resources** and disable **User Script Sandboxing** on the target so the script can write and sign extensions inside the app bundle:

```sh
"$PROJECT_DIR/<relative-path>/packages/apple/Scripts/install-python"
```

Xcode embeds the Python framework while the script installs the standard library, binary extensions, and the compat package. iOS extensions are wrapped as signed frameworks. Bundle trusted pure-Python plugins in app resources. Plugins run with the host app's permissions.

```swift
import SuperbeanWithPython

let folder = try LedgerFolder(roots: [selectedFolderURL])
let entry = selectedFolderURL.appendingPathComponent("main.bean")
let plugins = try PythonPlugins(moduleDirectory: bundledPluginFolderURL)
let snapshot = try await folder.load(entry: entry, runner: plugins)
let diagnostics = try await snapshot.diagnostics(start: 0, count: 100)
let table = try await snapshot.query("BALANCES", today: "2026-12-25")
```

For core-only usage, import `Superbean` and omit `runner`. Keep security-scoped URLs returned by the document picker: `LedgerFolder` activates security scope around file operations and verifies resolved symlink targets remain within authorized roots. `snapshot.edit` produces edits carrying the original file's SHA-256; `folder.write` verifies the hash during coordinated writes before atomically replacing the file.

Python runs on a dedicated thread. If prestart finds the host busy, startup retries when the first Python plugin runs; loads without Python still release the host. Each load clears plugin modules and resets `Decimal` state. Call `snapshot.accounts(children: true, start: 0, count: .max)` for rolled-up parent balances. Pure-Python timeouts stop via trace hooks; stuck C calls retain the prior committed result, report a timeout, and disable Python until app restart.

## Sample App and Device Checks

```sh
# Generate the sample Xcode project (or run scheme SuperbeanSample with super-build).
xcodegen generate --spec packages/apple/Sample/project.yml
packages/apple/Scripts/test-mac
```

The sample app opens a user-selected folder or copies a bundled sample ledger, displaying diagnostics, balances, transactions, BQL query results, and an add-transaction form. The bundled plugin appends `· Python` to transaction narrations. User-selected folders load with Python disabled.

Device conformance uses a separate QA project that bundles third-party test plugins only in QA builds:

```sh
packages/apple/Scripts/build fixtures
packages/apple/Scripts/stage-fixtures
packages/apple/Scripts/test-device sim
IOS_DEVICE=<device-name-or-udid> TEAM=<development-team-id> packages/apple/Scripts/test-device phone
```

The simulator script creates and deletes a temporary simulator; the device script targets only the unlocked device named by `IOS_DEVICE` and verifies the QA app is uninstalled afterward. JSON reports and timings are written to `Artifacts`. Run `packages/apple/Scripts/build` afterward to restore regular products.
