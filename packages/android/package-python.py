"""Build the runtime assets with the same bytecode magic as Android CPython."""

import hashlib
import subprocess
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

host, stdlib, decimal, compat, output = (Path(arg).resolve() for arg in sys.argv[1:])
output.mkdir(parents=True, exist_ok=True)
native = output / "runtime.zip"
bytecode = output / "python315.zip"
paths = sorted(p for p in stdlib.rglob("*") if p.is_file())

sources = []
with ZipFile(native, "w", ZIP_DEFLATED) as out:
    for path in paths:
        name = path.relative_to(stdlib)
        if name.parts[0] in {"test", "__pycache__"} or "__pycache__" in name.parts:
            continue
        if name.parts[0] == "lib-dynload" or name.suffix == ".json":
            if not name.name.startswith(("_test", "xxlimited", "_xxsubtype", "_xxtest")):
                out.write(path, Path("lib/python3.15") / name)
        else:
            sources.append((path, name))
    out.write(decimal, "lib/python3.15/lib-dynload/_decimal.so")
    for path in sorted(compat.rglob("*.py")):
        out.write(path, Path("compat") / path.relative_to(compat))

# The build interpreter has frozen imports and the target's bytecode format.
subprocess.run(
    [host, "-S", "-c", r"""
import sys, _frozen_importlib_external as loader
for line in sys.stdin:
    name = line.rstrip("\n")
    with open(name, "rb") as src:
        code = compile(src.read(), name, "exec")
    with open(name + "c", "wb") as dst:
        dst.write(loader._code_to_timestamp_pyc(code))
"""],
    input="".join(str(name) + "\n" for _, name in sources if name.suffix == ".py"),
    text=True,
    cwd=stdlib,
    check=True,
)

# Android stores the outer asset compressed. Leave the inner ZIP seekable.
with ZipFile(bytecode, "w") as out:
    for path, name in sources:
        if name.suffix == ".py":
            out.write(str(path) + "c", str(name) + "c")
        elif name.suffix != ".pyc":
            out.write(path, name)

digest = hashlib.sha256()
for path in (native, bytecode):
    digest.update(path.read_bytes())
(output / "version").write_text(digest.hexdigest() + "\n")
