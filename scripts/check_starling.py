#!/usr/bin/env python3
"""Verifica la compilación de `mca-starling/` contra el SDK exacto de Starling v0.9.3 (`e8f7d15`)
en tu PC (WSL2/Linux) y empaqueta `dist/mca-starling.smod` listo para importar en Starling Android.
"""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

STARLING_REPO = "https://github.com/starling-client/starling.git"
STARLING_REV = "e8f7d1528fd3384287110e52b62f770e0bae0df6"
ROOT = Path(__file__).resolve().parent.parent
STARLING_MOD = ROOT / "mca-starling"


def run(cmd: list[str], cwd: Path | None = None) -> None:
    print(f"+ {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=cwd, check=True)


def ensure_starling_checkout(sdk_dir: Path) -> None:
    if (sdk_dir / ".git").exists():
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=sdk_dir, text=True).strip()
        if head == STARLING_REV:
            return
    sdk_dir.mkdir(parents=True, exist_ok=True)
    if not (sdk_dir / ".git").exists():
        run(["git", "init"], cwd=sdk_dir)
        run(["git", "remote", "add", "origin", STARLING_REPO], cwd=sdk_dir)
    run(["git", "fetch", "--depth", "1", "origin", STARLING_REV], cwd=sdk_dir)
    run(["git", "checkout", "--force", "FETCH_HEAD"], cwd=sdk_dir)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--sdk-dir",
        type=Path,
        default=Path.home() / "horizon-mods" / "cache" / "starling-e8f7d15",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=STARLING_MOD / "dist" / "mca-starling.smod",
    )
    args = parser.parse_args()

    # 1. Sincronizar src/core, src/ui.rs, assets y data/mca/sunrise
    run([sys.executable, str(ROOT / "scripts" / "pack_starling_smod.py"), "--sync-only"])

    # 2. Preparar checkout shallow de Starling e8f7d15 y apuntar `.sunrise/sdk/api` hacia sus crates
    sdk_dir = args.sdk_dir.resolve()
    ensure_starling_checkout(sdk_dir)
    sdk_link = STARLING_MOD / ".sunrise" / "sdk" / "api"
    sdk_link.parent.mkdir(parents=True, exist_ok=True)
    if sdk_link.is_symlink() or sdk_link.exists():
        if sdk_link.is_symlink() or sdk_link.is_file():
            sdk_link.unlink()
        else:
            shutil.rmtree(sdk_link)
    os.symlink(sdk_dir, sdk_link)

    # 3. Compilar (`cargo check`) y ejecutar tests unitarios (`cargo test`)
    run(["cargo", "check", "--manifest-path", str(STARLING_MOD / "Cargo.toml")])
    run(["cargo", "test", "--manifest-path", str(STARLING_MOD / "Cargo.toml")])

    # 4. Empaquetar `mca-starling.smod` limpio (sin `.sunrise/`)
    run(
        [
            sys.executable,
            str(ROOT / "scripts" / "pack_starling_smod.py"),
            "--out",
            str(args.out.resolve()),
        ]
    )


if __name__ == "__main__":
    main()
