import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path


def run(*args):
    subprocess.run(args, check=True)


def pep440_version(version: str) -> str:
    """Convert Cargo SemVer (e.g. 0.2.0-rc.1) to a canonical PEP 440 wheel version."""
    match = re.fullmatch(r"(\d+\.\d+\.\d+)(?:-(alpha|beta|rc|dev)\.(\d+))?", version)
    if not match:
        raise ValueError(
            f"Unsupported Python wheel version {version!r}; expected X.Y.Z or X.Y.Z-(alpha|beta|rc|dev).N"
        )
    base, pre, num = match.groups()
    if pre is None:
        return base
    tag = {"alpha": "a", "beta": "b", "rc": "rc", "dev": ".dev"}[pre]
    return f"{base}{tag}{num}"


target = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
release = target / "release"
platform, tag, native = {
    "darwin": ("macos-arm64", "macosx_11_0_arm64", "libsuperbean_uniffi.dylib"),
    "linux": ("linux-x86_64", "linux_x86_64", "libsuperbean_uniffi.so"),
    "win32": ("windows-x86_64", "win_amd64", "superbean_uniffi.dll"),
}[sys.platform]
win = sys.platform == "win32"
suffix = ".exe" if win else ""
home = Path(os.environ["PYO3_PYTHON"]).parent
if not win:
    home = home.parent
assert sys.version_info[:3] == (3, 15, 3)
out = target / "dist"
root = target / platform
for folder in (out, root):
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir()
shutil.copytree(
    home, root / "python", symlinks=True, ignore=shutil.ignore_patterns("__pycache__")
)
shutil.copytree(
    "crates/python/compat/beancount",
    root / "compat/beancount",
    ignore=shutil.ignore_patterns("__pycache__"),
)
if win:
    for dll in home.glob("*.dll"):
        shutil.copy2(dll, root)
for name in ("superbean", "superbean-worker"):
    exe = root / (name + suffix)
    shutil.copy2(release / exe.name, exe)
    if sys.platform == "darwin":
        run(
            "install_name_tool",
            "-rpath",
            str(home / "lib"),
            "@executable_path/python/lib",
            exe,
        )
        run("codesign", "-fs", "-", exe)
    if sys.platform == "linux":
        run("patchelf", "--set-rpath", "$ORIGIN/python/lib", exe)

packages = json.loads(
    subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1"])
)["packages"]
version = next(p["version"] for p in packages if p["name"] == "superbean-cli")
(root / "superbean.version").write_text(
    f"{version} {platform} CPython 3.15.3+20261215\n"
)
licenses = root / "licenses"
licenses.mkdir()
for doc in ("LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_LICENSES.md"):
    shutil.copy2(doc, licenses / doc)
shutil.copy2(
    home / ("." if win else "lib/python3.15") / "LICENSE.txt", licenses / "CPython.txt"
)
with (licenses / "dependencies.txt").open("w", encoding="utf8") as f:
    for pkg in packages:
        if not pkg["source"]:
            continue
        key = pkg["name"] + "-" + pkg["version"]
        print(key, pkg["license"], file=f)
        for file in Path(pkg["manifest_path"]).parent.iterdir():
            if file.is_file() and file.name.upper().startswith(
                ("LICENSE", "NOTICE", "COPYING")
            ):
                shutil.copy2(file, licenses / (key + "-" + file.name))
run(sys.executable, "packages/desktop/layout.py", root)
if win:
    archive = out / (platform + ".zip")
    # Cargo can give vendored licenses a timestamp before the ZIP epoch.
    with zipfile.ZipFile(
        archive, "w", zipfile.ZIP_DEFLATED, strict_timestamps=False
    ) as z:
        for file in root.rglob("*"):
            z.write(file, file.relative_to(root))
else:
    archive = shutil.make_archive(str(out / platform), "gztar", root)
bindings = target / "generated"
lib = release / native
run(
    release / ("bindgen" + suffix),
    "generate",
    lib,
    "-n",
    "-o",
    bindings,
    "-l",
    "python",
    "-l",
    "kotlin",
)
shutil.copy2(lib, out)
if sys.platform == "linux":
    shutil.make_archive(str(out / "kotlin"), "zip", bindings, "uniffi")
wheel_version = pep440_version(version)
name = "superbean_uniffi-" + wheel_version
info = name + ".dist-info/"
wheel_tag = "py3-none-" + tag
wheel = out / (name + "-" + wheel_tag + ".whl")
with zipfile.ZipFile(wheel, "w", zipfile.ZIP_DEFLATED) as z:
    records = []

    def add(path, data):
        z.writestr(path, data)
        digest = (
            base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode().rstrip("=")
        )
        records.append(f"{path},sha256={digest},{len(data)}\n")

    add(native, lib.read_bytes())
    add("superbean_uniffi.py", (bindings / "superbean_uniffi.py").read_bytes())
    add(
        info + "METADATA",
        f"Metadata-Version: 2.1\nName: superbean-uniffi\nVersion: {wheel_version}\nLicense: MIT OR Apache-2.0\n".encode(),
    )
    add(
        info + "WHEEL",
        f"Wheel-Version: 1.0\nRoot-Is-Purelib: false\nTag: {wheel_tag}\n".encode(),
    )
    z.writestr(info + "RECORD", "".join(records) + info + "RECORD,,\n")
site = target / "wheel-test"
run(
    sys.executable,
    "-m",
    "pip",
    "install",
    "--no-index",
    "--upgrade",
    "--target",
    site,
    wheel,
)
subprocess.run(
    [sys.executable, "crates/uniffi/tests/check.py"],
    env=dict(os.environ, PYTHONPATH=str(site)),
    check=True,
)
run(sys.executable, "packages/desktop/test.py", archive)
run(sys.executable, "packages/desktop/conformance.py", archive)
