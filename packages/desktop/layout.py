import sys
from pathlib import Path

root = Path(sys.argv[1])
suffix = ".exe" if sys.platform == "win32" else ""
expected = {
    "compat",
    "licenses",
    "python",
    "superbean.version",
    "superbean" + suffix,
    "superbean-worker" + suffix,
}
if suffix:
    expected.update(p.name for p in (root / "python").glob("*.dll"))
for folder, allowed in [(root, expected), (root / "compat", {"beancount"})]:
    names = {p.name for p in folder.iterdir()}
    if names != allowed:
        sys.exit(f"Unexpected archive layout in {folder}: {names ^ allowed}")
