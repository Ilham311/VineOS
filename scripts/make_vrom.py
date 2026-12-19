#!/usr/bin/env python3
"""Builds a test .vrom package in the shape ROMRepository imports.

ROMRepository.readVromManifest reads a zip and decodes its manifest.json as
VromManifestEntry, with ignoreUnknownKeys=true. Everything else in the zip
is passed through untouched. This script therefore produces:

  manifest.json   metadata, exactly the fields the app decodes
  rootfs/         a directory tree standing in for an unpacked rootfs
  README          explains that this is a fixture, not a bootable image

It is deliberately not a disk image. Building an ext4 rootfs needs
mke2fs with root on Linux, which a stock runner provides only through
sudo, and a real ROM needs an AOSP tree that this project does not carry.
The fixture exists to exercise the import path and the manifest schema.

Usage: make_vrom.py --out /path/to/test.vrom [--id test-alpha]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import zipfile
from datetime import date
from pathlib import Path


MANIFEST_FIELDS = (
    # Mirrors VromManifestEntry in ROMRepository.kt:213. An id is added for
    # the caller's convenience; the app ignores unknown keys.
    "id",
    "displayName",
    "androidVersion",
    "apiLevel",
    "supportedAbis",
    "has32BitSupport",
    "releaseDate",
)

ROOTFS_TREE = {
    "system/bin": "",
    "system/etc": "",
    "system/lib64": "",
    "vendor/etc": "",
    "data/local/tmp": "",
    "dev": "",
    "proc": "",
}

README = """\
VineOS test package.

This .vrom is a fixture for the import path, not a bootable ROM.
It carries a manifest the app can decode and an empty rootfs tree.
Replace rootfs/ with a real unpacked system image to boot it in a
container, and keep manifest.json's fields in sync with that image.
"""


def manifest(rom_id: str) -> dict:
    return {
        "id": rom_id,
        "displayName": "VineOS Test Image",
        "androidVersion": "9",
        "apiLevel": 28,
        "supportedAbis": ["arm64-v8a", "armeabi-v7a"],
        "has32BitSupport": True,
        "releaseDate": date.today().isoformat(),
    }


def build(out: Path, rom_id: str) -> None:
    data = manifest(rom_id)
    text = json.dumps(data, indent=2, sort_keys=True) + "\n"
    digest = hashlib.sha256(text.encode()).hexdigest()

    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr("manifest.json", text)
        z.writestr("README", README)
        for d in ROOTFS_TREE:
            z.writestr(f"rootfs/{d}/", b"")
        z.writestr("rootfs/build.prop", "ro.build.version.sdk=28\n")

    print(f"wrote {out} ({out.stat().st_size} bytes)")
    print(f"manifest.json sha256 {digest}")
    for k in MANIFEST_FIELDS:
        if k not in data:
            raise SystemExit(f"manifest missing required field: {k}")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--id", default="test-alpha")
    args = ap.parse_args()
    build(args.out, args.id)


if __name__ == "__main__":
    main()
