"""Check each Android .so, including extensions stored in asset ZIPs."""

import argparse
import io
import struct
import sys
from pathlib import Path
from zipfile import ZipFile

PAGE = 16384
ELF_HEADER = struct.Struct("<16sHHIQQQIHHHHHH")
PROGRAM_HEADER = struct.Struct("<IIQQQQQQ")


def check_so(name, content):
    header = ELF_HEADER.unpack_from(content)
    if header[0][:6] != b"\x7fELF\x02\x01" or header[2] not in (62, 183):
        raise ValueError(f"{name}: expected Android arm64 or x86_64 ELF")
    load_segments = 0
    for offset in range(header[5], header[5] + header[9] * header[10], header[9]):
        segment = PROGRAM_HEADER.unpack_from(content, offset)
        if segment[0] == 1:
            load_segments += 1
            if segment[-1] < PAGE or (segment[2] - segment[3]) % PAGE != 0:
                raise ValueError(f"{name}: PT_LOAD segment is not 16 KB aligned")
    if load_segments == 0:
        raise ValueError(f"{name}: no PT_LOAD segment")


def scan(file, name):
    result = []
    with ZipFile(file) as archive:
        for path in archive.namelist():
            if path.endswith(".so"):
                check_so(f"{name}:{path}", archive.read(path))
                result.append(path)
            elif path.endswith(("runtime.zip", "superbean-fixtures.zip")):
                result += scan(io.BytesIO(archive.read(path)), f"{name}:{path}")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--release-only",
        action="store_true",
        help="verify release artifacts only and assert QA APK/fixtures are absent",
    )
    parser.add_argument("artifacts", type=Path)
    args = parser.parse_args()
    artifacts = args.artifacts
    core, = artifacts.rglob("superbean-core-*.aar")
    python, = artifacts.rglob("superbean-python-*.aar")
    names = scan(core, core.name)
    assert set(names) == {
        "jni/arm64-v8a/libsuperbean_uniffi.so",
        "jni/x86_64/libsuperbean_uniffi.so",
    }, names
    python_names = scan(python, python.name)
    assert "jni/arm64-v8a/libsuperbean_python_android.so" in python_names, python_names
    assert "lib/python3.15/lib-dynload/_decimal.so" in python_names, python_names
    if args.release_only:
        assert not (artifacts / "superbean-qa.apk").exists(), "QA APK must not exist in release-only mode"
        kinds = ("sample",)
    else:
        kinds = ("sample", "qa")
    for kind in kinds:
        apk = artifacts / f"superbean-{kind}.apk"
        names = scan(apk, apk.name)
        assert "lib/arm64-v8a/libjnidispatch.so" in names, names
        assert "lib/arm64-v8a/libsuperbean_uniffi.so" in names, names
        assert "lib/arm64-v8a/libsuperbean_python_android.so" in names, names
        with ZipFile(apk) as archive:
            fixtures = "assets/superbean-fixtures.zip" in archive.namelist()
            assert fixtures == (kind == "qa")
            qa_plugin = "assets/qa_timeout.py" in archive.namelist()
            assert qa_plugin == (kind == "qa")
    print("All Android ELF load segments are aligned to 16 KB")


if __name__ == "__main__":
    main()
