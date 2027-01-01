"""Read GPG ledgers with the host's GPG installation."""

import shutil
from pathlib import Path


def is_gpg_installed():
    return shutil.which("gpg") is not None


def is_encrypted_file(filename):
    path = Path(filename)
    if path.suffix == ".asc":
        with path.open("rb") as stream:
            return b"-----BEGIN PGP MESSAGE-----" in stream.read(4096)
    return path.suffix == ".gpg"


def read_encrypted_file(filename):
    import subprocess

    result = subprocess.run(
        ["gpg", "--batch", "--decrypt", "--", str(filename)],
        capture_output=True,
        check=False,
    )
    if result.returncode:
        raise OSError(result.stderr.decode(errors="replace"))
    return result.stdout.decode("utf-8")
