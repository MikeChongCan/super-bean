import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

windows = os.name == "nt"


def alive(pid):
    if windows:
        import ctypes

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.OpenProcess.restype = ctypes.c_void_p
        handle = kernel.OpenProcess(0x100000, False, pid)
        if not handle:
            assert ctypes.get_last_error() == 87
            return False
        handle = ctypes.c_void_p(handle)
        try:
            return kernel.WaitForSingleObject(handle, 0) == 258
        finally:
            kernel.CloseHandle(handle)
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False


def interrupt(cli, book):
    if not windows:
        signal.signal(signal.SIGINT, signal.SIG_DFL)
    marker = book.with_suffix(".pid")
    with subprocess.Popen([cli, "check", book], start_new_session=not windows) as proc:
        try:
            for _ in range(200):
                if marker.exists() and marker.stat().st_size:
                    break
                assert proc.poll() is None
                time.sleep(0.05)
            pid = int(marker.read_text())
            assert alive(pid)
            if windows:
                import ctypes

                kernel = ctypes.windll.kernel32
                assert kernel.SetConsoleCtrlHandler(None, True)
                assert kernel.GenerateConsoleCtrlEvent(0, 0)
            else:
                os.killpg(proc.pid, signal.SIGINT)
            assert proc.wait(timeout=5) != 0
            for _ in range(100):
                if not alive(pid):
                    return
                time.sleep(0.05)
            raise AssertionError(f"worker {pid} survived Ctrl-C")
        finally:
            if proc.poll() is None:
                proc.kill()


if sys.argv[1] == "--interrupt":
    interrupt(Path(sys.argv[2]), Path(sys.argv[3]))
    sys.exit(0)


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp) / "移动 ledger"
    shutil.unpack_archive(sys.argv[1], root)
    cli = root / ("superbean.exe" if windows else "superbean")
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith(("PYTHON", "SUPERBEAN", "LD_", "DYLD_"))
    }
    if windows:
        env["PATH"] = str(Path(os.environ["SystemRoot"]) / "System32")

    def run(*args, status=0):
        p = subprocess.run(
            [cli, *args], check=False, cwd=tmp, env=env, capture_output=True, timeout=50
        )
        assert p.returncode == status, (args, p)
        return (p.stdout + p.stderr).decode("utf8")

    folder = Path(tmp) / "中文 账本"
    folder.mkdir()
    book = folder / "账.bean"
    book.write_bytes("2000-01-01 open Assets:现金\r\n".encode())
    run("check", book, status=1)
    data = '2000-01-01 open Assets:A现金\n2000-01-01 open Equity:B\n2000-01-02 * "茶"\n  Assets:A现金 1 USD\n  Equity:B\n'
    book.write_bytes(data.replace("\n", "\r\n").encode())
    run("check", book)
    assert "茶" in run("format", book)
    assert "Assets:A现金" in run("query", book, "SELECT account")
    if windows:
        # Use a private console so the runner keeps its code page.
        cmd = root / "console.cmd"
        cmd.write_bytes(
            b'@chcp 437 >nul\r\n@"%~dp0superbean.exe" format "%~dp0input.bean" >"%~dp0out.txt"\r\n'
        )
        (root / "input.bean").write_bytes(book.read_bytes())
        subprocess.run(
            ["cmd.exe", "/d", "/c", str(cmd)],
            creationflags=subprocess.CREATE_NEW_CONSOLE,
            env=env,
            check=True,
            timeout=10,
        )
        assert "茶" in (root / "out.txt").read_text(encoding="utf8")
        deep = root / ("a" * 150) / ("b" * 100)
        deep.mkdir(parents=True)
        (deep / "Part.bean").write_bytes(book.read_bytes())
        (deep / "main.bean").write_bytes(b'include "part.bean"\r\n')
        run("check", deep / "main.bean")
    book.write_text(
        'option "insert_pythonpath" "TRUE"\nplugin "probe"\n' + data, encoding="utf8"
    )
    plugin = folder / "probe.py"
    plugin.write_text(
        """import sys, pathlib, beancount
__plugins__ = ["run"]
def run(entries, options):
    assert sys.version_info[:3] == (3,15,3)
    assert pathlib.Path(sys.prefix).resolve() == pathlib.Path(__file__).resolve().parents[1] / '移动 ledger' / 'python'
    pathlib.Path(__file__).with_suffix('.ok').touch()
    return entries, []
""",
        encoding="utf8",
    )
    with subprocess.Popen([cli, "check", book], env=env, cwd=tmp) as first:
        run("check", book)
        assert first.wait(timeout=40) == 0
    assert plugin.with_suffix(".ok").exists()
    plugin.write_text(
        """import os, subprocess, pathlib, time
__plugins__ = ["run"]
def run(entries, options):
    if os.name == 'nt':
        marker = pathlib.Path(__file__).with_suffix('.lost')
        child = subprocess.Popen([str(marker.parents[1]/'移动 ledger'/'python'/'python.exe'), '-c',
            'import time,pathlib,sys; time.sleep(32); pathlib.Path(sys.argv[1]).touch()',str(marker)])
        marker.with_suffix('.started').touch()
    while True: time.sleep(1)
""",
        encoding="utf8",
    )
    timeout_plugin = plugin.read_bytes()
    plugin.write_text(
        """import os, pathlib, time
__plugins__ = ["run"]
def run(entries, options):
    pathlib.Path(__file__).with_name("账.pid").write_text(str(os.getpid()))
    while True: time.sleep(1)
""",
        encoding="utf8",
    )
    subprocess.run(
        [sys.executable, Path(__file__).resolve(), "--interrupt", cli, book],
        cwd=tmp,
        env=env,
        check=True,
        timeout=25,
        creationflags=subprocess.CREATE_NEW_CONSOLE if windows else 0,
    )
    plugin.write_bytes(timeout_plugin)
    msg = run("check", book, status=1)
    assert "timed out" in msg, msg
    if windows:
        time.sleep(4)
        assert (
            plugin.with_suffix(".started").exists()
            and not plugin.with_suffix(".lost").exists()
        )
    print("desktop smoke passed")
