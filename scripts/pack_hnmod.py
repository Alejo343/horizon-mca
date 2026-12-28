#!/usr/bin/env python3
"""Empaqueta `mca-native/` en un archivo `.hnmod` compatible con Horizon 26.3."""

import argparse
import json
import os
import zipfile
from pathlib import Path

HORIZON_COMMIT = "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0"
# Commit simbólico de horizon-mixins cuando el bundle solo usa trait `[api]` + `[[crate]]`.
MIXINS_COMMIT = "0000000000000000000000000000000000000000"
GAME_VERSION = "26.3"
MOD_ID = "mca"
MOD_VERSION = "0.1.0-alpha.0"

INCLUDE_EXTS = {".rs", ".toml", ".json", ".txt", ".md"}
INCLUDE_NAMES = {".gitignore", "horizon-mixin.toml", "Cargo.toml"}
EXCLUDE_DIRS = {"target", ".git", "__pycache__"}


def pack_hnmod(src_dir: Path, out_file: Path) -> None:
    out_file.parent.mkdir(parents=True, exist_ok=True)
    manifest = {
        "schema": 1,
        "id": MOD_ID,
        "version": MOD_VERSION,
        "game": GAME_VERSION,
        "horizon": HORIZON_COMMIT,
        "mixins": MIXINS_COMMIT,
    }
    tmp_file = out_file.with_suffix(".hnmod.partial")
    count = 0
    with zipfile.ZipFile(tmp_file, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("horizon-native.json", json.dumps(manifest, indent=2) + "\n")
        for root, dirs, files in os.walk(src_dir):
            dirs[:] = sorted(d for d in dirs if d not in EXCLUDE_DIRS)
            for fname in sorted(files):
                fpath = Path(root) / fname
                if fpath.suffix.lower() not in INCLUDE_EXTS and fname not in INCLUDE_NAMES:
                    continue
                rel = fpath.relative_to(src_dir).as_posix()
                zf.write(fpath, arcname=f"mixins/{MOD_ID}/{rel}")
                count += 1
    tmp_file.replace(out_file)
    print(f"Empaquetado {out_file} ({count} archivos fuente)")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--src", type=Path, default=Path("mca-native"))
    parser.add_argument("--out", type=Path, default=Path("dist/mca.hnmod"))
    args = parser.parse_args()
    pack_hnmod(args.src.resolve(), args.out.resolve())


if __name__ == "__main__":
    main()
