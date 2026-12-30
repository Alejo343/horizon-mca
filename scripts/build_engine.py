#!/usr/bin/env python3
"""Compila Horizon 26.3 (`horizon-engine` headless o `horizon-client` offline)
con el Native Trait Mod `mca` enlazado estáticamente.

Funciona igual en GitHub Actions (Linux/Windows) y en una PC local con Rust.
"""

import argparse
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path

TARGETS = {
    "server": {
        "repo": "https://github.com/horizon-rust/horizon.git",
        "rev": "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0",
        "bin_name": "horizon-engine",
        "no_default_features": True,
    },
    "client": {
        "repo": "https://github.com/gerdaroot/Horizon-Offline-Launcher.git",
        "rev": "280c0ed1227262fda4972902acc7302334e3574d",
        "bin_name": "horizon-client",
        "no_default_features": False,
    },
}


ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")


def run(cmd: list[str], cwd: Path | None = None, env: dict[str, str] | None = None) -> None:
    print(f"+ {' '.join(cmd)}", flush=True)
    proc = subprocess.Popen(
        cmd,
        cwd=cwd,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    lines: list[str] = []
    assert proc.stdout is not None
    for line in proc.stdout:
        sys.stdout.write(line)
        sys.stdout.flush()
        lines.append(ANSI_RE.sub("", line).rstrip("\r\n"))
    rc = proc.wait()
    if rc != 0:
        blocks: list[str] = []
        i = 0
        while i < len(lines) and len(blocks) < 8:
            s = lines[i].lstrip()
            if s.startswith("error[") or s.startswith("error:"):
                chunk = " | ".join(x.strip() for x in lines[i : i + 6] if x.strip())
                blocks.append(chunk)
                i += 6
            else:
                i += 1
        for b in blocks:
            print(f"::error::{b}", flush=True)
        raise subprocess.CalledProcessError(rc, cmd)


def ensure_checkout(work_dir: Path, repo: str, rev: str) -> None:
    if (work_dir / ".git").exists():
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=work_dir, text=True).strip()
        if head == rev:
            run(["git", "reset", "--hard", rev], cwd=work_dir)
            run(["git", "clean", "-fd", "-e", "target"], cwd=work_dir)
            return
    work_dir.mkdir(parents=True, exist_ok=True)
    if not (work_dir / ".git").exists():
        run(["git", "init"], cwd=work_dir)
        run(["git", "remote", "add", "origin", repo], cwd=work_dir)
    run(["git", "fetch", "--depth", "1", "origin", rev], cwd=work_dir)
    run(["git", "checkout", "--force", "FETCH_HEAD"], cwd=work_dir)


def stage_native_mod(repo_root: Path, horizon_dir: Path, no_default_features: bool) -> None:
    stage = horizon_dir / "native-mods"
    if stage.exists():
        shutil.rmtree(stage)

    shutil.copytree(repo_root / "mca-native" / "mca-core", stage / "mca" / "mca-core")
    shutil.copytree(repo_root / "mca-native" / "api", stage / "mca" / "api")

    # Apuntar `horizon-client` al crate local del workspace para evitar doble compilación.
    api_toml_path = stage / "mca" / "api" / "Cargo.toml"
    api_toml = api_toml_path.read_text(encoding="utf-8")
    hc_dep = (
        'horizon-client = { path = "../../../crates/horizon-client", default-features = false }'
        if no_default_features
        else 'horizon-client = { path = "../../../crates/horizon-client" }'
    )
    api_toml = re.sub(r"^horizon-client\s*=.*$", hc_dep, api_toml, flags=re.MULTILINE)
    api_toml_path.write_text(api_toml, encoding="utf-8")

    # En el servidor (`--mode server`), permitir enviar `horizon:mod_net` a cualquier cliente
    # conectado (incluido Starling Android / Sunrise 26.3 cuyo brand es "sunrise", no "horizon").
    if no_default_features:
        native_net_rs = horizon_dir / "crates" / "horizon-client" / "src" / "game" / "native_net.rs"
        if native_net_rs.exists():
            nn_txt = native_net_rs.read_text(encoding="utf-8")
            old_filter = '.find(|g| g.placed && g.uuid == player && g.brand == "horizon")'
            new_filter = ".find(|g| g.placed && g.uuid == player)"
            if old_filter in nn_txt:
                native_net_rs.write_text(nn_txt.replace(old_filter, new_filter, 1), encoding="utf-8")

    # Generar crate binario mínimo tomando el `main.rs` exacto del commit base
    # (preserva el allocator y el marcador MOD_API_LEVEL de 9f42064 y 280c0ed).
    bin_dir = stage / "horizon-mca-bin"
    (bin_dir / "src").mkdir(parents=True, exist_ok=True)

    hc_bin_dep = (
        'horizon-client = { path = "../../crates/horizon-client", default-features = false }'
        if no_default_features
        else 'horizon-client = { path = "../../crates/horizon-client" }'
    )
    (bin_dir / "Cargo.toml").write_text(
        f"""[package]
name = "horizon-mca-bin"
version = "0.1.0"
edition = "2024"
publish = false

[features]
default = []
system-allocator = ["horizon-client/system-allocator"]
alloc-census = []

[dependencies]
{hc_bin_dep}
horizon-mods = {{ path = "../../crates/horizon-mods" }}
horizon-threads = {{ path = "../../crates/horizon-threads" }}
mod-mca = {{ path = "../mca/api" }}
""",
        encoding="utf-8",
    )

    upstream_main = (horizon_dir / "crates" / "horizon-client" / "src" / "main.rs").read_text(
        encoding="utf-8"
    )
    hook_boot = (
        'horizon_client::mod_api::name_mods(&["mca"]);\n'
        "    horizon_client::entry::main_with(std::sync::Arc::from([mod_mca::hooks()]));"
    )
    patched_main = upstream_main.replace("horizon_client::entry::main();", hook_boot, 1)
    if patched_main == upstream_main:
        raise RuntimeError("No se encontró `horizon_client::entry::main();` en crates/horizon-client/src/main.rs")
    (bin_dir / "src" / "main.rs").write_text(patched_main, encoding="utf-8")

    # En Windows, Horizon requiere 8 MB de stack en el hilo principal (el defecto de MSVC es 1 MB).
    (bin_dir / "build.rs").write_text(
        """fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let arg = match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => "/STACK:8388608",
            _ => "-Wl,--stack,8388608",
        };
        println!("cargo:rustc-link-arg-bin=horizon-mca-bin={arg}");
    }
}
""",
        encoding="utf-8",
    )

    # Registrar los 3 miembros en el Cargo.toml del workspace de Horizon.
    ws_toml_path = horizon_dir / "Cargo.toml"
    ws_toml = ws_toml_path.read_text(encoding="utf-8")
    additions = (
        '    "native-mods/mca/mca-core",\n'
        '    "native-mods/mca/api",\n'
        '    "native-mods/horizon-mca-bin",\n'
    )
    ws_toml = ws_toml.replace("members = [\n", f"members = [\n{additions}", 1)
    ws_toml_path.write_text(ws_toml, encoding="utf-8")


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["server", "client"], required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path, default=None)
    parser.add_argument("--profile", default="release")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    cfg = TARGETS[args.mode]
    work_dir = (args.work_dir or (repo_root / ".horizon-work" / args.mode)).resolve()
    out_dir = args.out.resolve()

    ensure_checkout(work_dir, cfg["repo"], cfg["rev"])
    stage_native_mod(repo_root, work_dir, cfg["no_default_features"])

    env = os.environ.copy()
    env.setdefault("HORIZON_TELEMETRY_URL", "off")
    env.setdefault("HORIZON_VERSION", f"mca-26.3-{args.mode}")
    env.setdefault("HORIZON_NIGHTLY", f"2026-11-13 {cfg['rev'][:7]}")

    cmd = ["cargo", "build", "--profile", args.profile, "-p", "horizon-mca-bin", "--bin", "horizon-mca-bin"]
    if cfg["no_default_features"]:
        cmd.append("--no-default-features")
    run(cmd, cwd=work_dir, env=env)

    exe_ext = ".exe" if platform.system() == "Windows" else ""
    built_bin = work_dir / "target" / args.profile / f"horizon-mca-bin{exe_ext}"
    if not built_bin.exists():
        raise FileNotFoundError(f"Binario compilado no encontrado: {built_bin}")

    out_dir.mkdir(parents=True, exist_ok=True)
    dest_name = f"{cfg['bin_name']}{exe_ext}"
    dest_bin = out_dir / dest_name
    shutil.copy2(built_bin, dest_bin)
    if platform.system() != "Windows":
        dest_bin.chmod(0o755)

    digest = sha256_file(dest_bin)
    (out_dir / "SHA256SUMS").write_text(f"{digest}  {dest_name}\n", encoding="utf-8")
    print(f"\nListo: {dest_bin}\nSHA-256: {digest}")


if __name__ == "__main__":
    main()
