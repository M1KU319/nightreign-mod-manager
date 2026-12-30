#!/usr/bin/env python3
"""Verify the runtime in each Windows installer without starting NIGHTFERRY or a game."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
RELEASE = HERE / "target/release"


def only(paths, description):
    found = list(paths)
    if len(found) != 1:
        raise SystemExit(f"Expected exactly one {description}, found {found}")
    return found[0]


def verify_payload(root):
    executable = only(root.rglob("me3/bin/me3.exe"), "bundled me3.exe")
    directory = executable.parents[1]
    if not (directory.parent / "nightferry-shell.exe").is_file():
        raise SystemExit("The me3 directory must be next to nightferry-shell.exe")
    subprocess.run([sys.executable, HERE / "prepare-me3.py", "--verify", directory], check=True)


def main():
    nsis = only((RELEASE / "bundle/nsis").glob("*.exe"), "NSIS installer")
    msi = only((RELEASE / "bundle/msi").glob("*.msi"), "MSI installer")
    seven_zip = shutil.which("7z") or r"C:\Program Files\7-Zip\7z.exe"
    with tempfile.TemporaryDirectory(prefix="nightferry-check-") as tmp:
        files = Path(tmp) / "nsis"
        subprocess.run([seven_zip, "x", "-y", f"-o{files}", nsis], check=True, timeout=150)
        verify_payload(files)
        image = Path(tmp) / "msi"
        # Administrative extraction creates an image, not a user installation.
        subprocess.run(["msiexec.exe", "/a", msi, "/qn", "/norestart",
                        f"TARGETDIR={image}"], check=True, timeout=150)
        verify_payload(image)


if __name__ == "__main__":
    main()
