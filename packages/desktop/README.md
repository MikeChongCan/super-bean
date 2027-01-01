# Desktop Packages

Download prebuilt archives from [GitHub Releases](https://github.com/MikeChongCan/superbean/releases) (**Canary** rolling pre-release for non-doc commits on `main`, or tagged **`vX.Y.Z`** releases), or build locally with `scripts/package-core-cli.py` (standalone zero-Python CLI), `packages/desktop/unix.sh`, `packages/desktop/windows.ps1`, and `packages/desktop/jar.sh`.

Extract the Python-enabled desktop bundle (`superbean-desktop-*`) into a new directory and keep the entire directory intact—no system Python installation or environment variables are required. Standalone core CLI archives (`superbean-cli-*`) contain only the single `superbean` binary (100% MIT/Apache-2.0, zero Python).

| Platform | Archive | Check Command (from extracted directory) |
| --- | --- | --- |
| Apple Silicon macOS | `macos-arm64.tar.gz` | `./superbean check "ledger.bean"` |
| Linux x86_64 | `linux-x86_64.tar.gz` | `./superbean check "ledger.bean"` |
| Windows x64 | `windows-x86_64.zip` | `.\superbean.exe check "ledger.bean"` |

Keep ledgers outside the installation directory and pass their full paths. Use `superbean format` to print formatted output or `superbean query "ledger.bean" "SELECT account"` to query accounts. Only run trusted Python plugins—they have the current user's filesystem permissions.

License notices for `superbean` (`MIT OR Apache-2.0`), CPython (`PSF-2.0`), and all bundled crates are placed under `licenses/`.

To upgrade, exit the program, extract into a new directory, verify your ledger, and remove the old directory. Uninstall by deleting the installation directory. The bundle version is recorded in `superbean.version`.

## Language Bindings

- **Python**: Inside a virtual environment, run `python -m pip install --force-reinstall <wheel>.whl`, then `import superbean_uniffi`. Uninstall with `python -m pip uninstall superbean-uniffi`.
- **Kotlin/JVM**: Place `superbean.jar` in your project's `libs/` directory and add:
  - `implementation(files("libs/superbean.jar"))`
  - `implementation("net.java.dev.jna:jna:5.17.0")`
  Targets Kotlin 2.2.21. Replace or delete the JAR and dependency to upgrade or uninstall.

## Verification

From the repository root using Python 3.15.3:

```sh
python packages/desktop/test.py <archive-path>
```

The smoke script extracts the archive into a temporary directory and checks CLI commands, Unicode paths, plugin execution, Ctrl-C cleanup, and timeouts (~30 s).
