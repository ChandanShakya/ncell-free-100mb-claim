#!/usr/bin/env python3
"""Build one-file Python GUI/TUI binaries with PyInstaller.

Usage: python3 python/build-binaries.py [output-dir]
Default output dir: dist/ in the repo root. GUI is windowed
(--noconsole), TUI is console. Names: python-gui, python-tui
(+ .exe on Windows). Run on each OS to build for that OS;
PyInstaller does not cross-compile.
"""

import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def build(entry, name, windowed, out_dir):
    cmd = [sys.executable, "-m", "PyInstaller", "--onefile", "--clean",
           "--noconfirm", "--name", name,
           "--distpath", str(out_dir),
           "--workpath", str(out_dir / ".pyinstaller-work" / name),
           "--specpath", str(out_dir / ".pyinstaller-work"),
           "--paths", str(HERE),
           "--hidden-import", "claim_core",
           "--add-data",
           f"{HERE.parent / 'shared' / 'matcher-fixtures.json'}"
           f"{';' if sys.platform == 'win32' else ':'}shared"]
    if windowed:
        cmd.append("--noconsole")
    cmd.append(str(entry))
    print("+", " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True)


def main():
    out_dir = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 \
        else HERE.parent / "dist"
    out_dir.mkdir(parents=True, exist_ok=True)
    build(HERE / "gui" / "ncell_claim_gui.py", "python-gui", True, out_dir)
    build(HERE / "tui" / "ncell_claim_tui.py", "python-tui", False, out_dir)
    for path in sorted(out_dir.glob("python-*")):
        if path.is_file():
            print(f"{path.name}: {path.stat().st_size} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
