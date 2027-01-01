$ErrorActionPreference = 'Stop'
$cache = Join-Path $env:RUNNER_TOOL_CACHE superbean-desktop
$env:RUSTUP_HOME = "$cache\rustup"
$env:CARGO_HOME = "$cache\cargo"
$env:Path = "$env:CARGO_HOME\bin;$env:Path"
$work = (Get-Location).Path
$env:CARGO_TARGET_DIR = "$work\target\desktop"
$env:PYO3_PYTHON = "$work\python\python.exe"
$env:PYTHONUTF8 = "1"
$env:Path = "$work\python;$env:Path"
$env:RUSTUP_TOOLCHAIN = '1.95.0'
function Invoke-Checked {
    $program = $args[0]
    $parameters = @($args[1..($args.Count - 1)])
    & $program @parameters
    if ($LASTEXITCODE -ne 0) { throw "$program failed ($LASTEXITCODE)" }
}
if (!(Test-Path "$env:CARGO_HOME\bin\rustup.exe")) {
    Invoke-Checked curl.exe -fsSL --retry 3 https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe -o rustup-init.exe
    Invoke-Checked .\rustup-init.exe -y --profile minimal --no-modify-path --default-toolchain none
}
Invoke-Checked rustup toolchain install 1.95.0 --profile minimal
Invoke-Checked curl.exe -fsSL --retry 3 'https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.15.3%2B20261215-x86_64-pc-windows-msvc-install_only_stripped.tar.gz' -o python.tar.gz
if ((Get-FileHash python.tar.gz).Hash -ne '54093039080d089b12c3f769ce81cbe7f5b1508de1b228acd9f336d5d41d01ae') { throw 'Python checksum' }
Invoke-Checked tar.exe -xzf python.tar.gz
Invoke-Checked cargo build --locked --release -p superbean-cli -p superbean-python -p superbean-uniffi --features "superbean-cli/python,superbean-uniffi/bindgen"
Invoke-Checked $env:PYO3_PYTHON packages/desktop/package.py
Invoke-Checked cargo test --locked --workspace --lib
