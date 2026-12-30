#!/usr/bin/env python3
"""Stage the pinned, unmodified Windows x64 loader. Only the build machine needs Python."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import urllib.request
import zipfile

HERE = Path(__file__).resolve().parent
LOCK = json.loads((HERE.parent / "crates/platform/me3.lock.json").read_text(encoding="utf-8"))
VERSION = LOCK["version"]
REPO = "https://github.com/garyttierney/me3"
URL = f"{REPO}/releases/download/v{VERSION}/me3-windows-amd64.zip"
DEST = HERE / "shell/me3"
# Explicit allowlist. Never package the installer, scripts, default profiles or branding.
FILES = ("bin/me3.exe", "bin/me3-launcher.exe", "bin/me3_mod_host.dll", "LICENSE-MIT", "LICENSE-APACHE")
NOTICE = (
    f"me3 {VERSION} for Windows x64\n{URL}\n{REPO}/tree/{LOCK['revision']}\n"
    f"Archive SHA-256: {LOCK['archive_sha256']}\n"
    "Unmodified binaries. See LICENSE-MIT and LICENSE-APACHE in this directory.\n"
).encode("utf-8")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_file(name, data):
    if digest(data) != LOCK["files"][name]:
        raise ValueError(f"me3 file failed SHA-256 verification: {name}")


def verify(root):
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"Not a me3 resource directory: {root}")
    entries = list(root.rglob("*"))
    if any(p.is_symlink() or getattr(p, "is_junction", lambda: False)() for p in entries):
        raise ValueError("Unexpected link in me3 resources")
    expected = set(FILES) | {"SOURCE.txt", "bin"}
    if {p.relative_to(root).as_posix() for p in entries} != expected:
        raise ValueError(f"Unexpected or missing files in {root}")
    for name in FILES:
        check_file(name, (root / name).read_bytes())
    if (root / "SOURCE.txt").read_bytes() != NOTICE:
        raise ValueError("me3 source notice does not match the pinned release")


def get_archive(path):
    limit = LOCK["archive_size"]
    if path:
        with path.open("rb") as f:
            data = f.read(limit + 1)
    else:
        print(f"Downloading {URL}", flush=True)
        with urllib.request.urlopen(URL, timeout=90) as response:
            if not response.geturl().startswith("https://"):
                raise ValueError("Refused an insecure download redirect")
            data = response.read(limit + 1)
    if len(data) != limit or digest(data) != LOCK["archive_sha256"]:
        raise ValueError("me3 archive failed size or SHA-256 verification")
    return data


def prepare(dest, archive):
    if dest.exists() or dest.is_symlink():
        # A clean, pinned copy makes subsequent builds offline. Never overwrite unknown files.
        verify(dest)
        if archive:
            get_archive(archive)
        return
    data = get_archive(archive)
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent, prefix=".staging-me3-") as staging:
        root = Path(staging) / "me3"
        (root / "bin").mkdir(parents=True)
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for name in FILES:
                content = z.read(name)
                check_file(name, content)
                (root / name).write_bytes(content)
        (root / "SOURCE.txt").write_bytes(NOTICE)
        verify(root)
        os.rename(root, dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--archive", type=Path, help="Use an already downloaded official ZIP")
    source.add_argument("--verify", type=Path, metavar="DIR", help="Check built resources offline")
    parser.add_argument("--output", type=Path, default=DEST, help="Staging directory")
    args = parser.parse_args()
    if set(FILES) != set(LOCK["files"]):
        raise ValueError("me3 lock file does not match the runtime allowlist")
    if args.verify:
        verify(args.verify)
    else:
        prepare(args.output, args.archive)
    print(f"Verified me3 {VERSION} (Windows x64) in {args.verify or args.output}")


if __name__ == "__main__":
    # Redirected Windows logs may use a code page that cannot print the MSI's 夜渡 folder.
    sys.stdout.reconfigure(errors="backslashreplace")
    try:
        main()
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as error:
        sys.exit(f"me3: {error}")
