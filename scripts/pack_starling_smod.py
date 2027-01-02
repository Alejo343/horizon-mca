#!/usr/bin/env python3
"""Sincroniza `mca-core`, `ui.rs`, `assets/` y `data/` en `mca-starling/` y empaqueta
un mod nativo unificado `mca-starling.smod` compatible con Starling Android (`v0.9.3` / Sunrise `e8f7d15`).

Uso:
    python3 scripts/pack_starling_smod.py --sync-only   # prepara mca-starling/ para `cargo sunrise-mod check`
    python3 scripts/pack_starling_smod.py --out dist/mca-starling.smod
"""

import argparse
import os
import re
import shutil
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MCA_CORE_SRC = ROOT / "mca-native" / "mca-core" / "src"
MCA_UI_SRC = ROOT / "mca-native" / "api" / "src" / "ui.rs"
MCA_CONTENT = ROOT / "mca-content"
STARLING_DIR = ROOT / "mca-starling"

UI_ADAPTER = """use mod_api::{ClientHost, DrawContext, Identifier, ScreenView};
use crate::core::{ClientToServer, TrackedVillagerEntry};
use crate::core::books::{BookTheme, BookViewData};
use crate::core::catalog::SpecialTradeOffer;
use crate::core::chores::Chore;
use crate::core::family::{FamilyTreeSummary, MoveState};
use crate::core::interaction::{Analysis, DialoguePromptData};
use crate::core::village::{BlueprintSummary, Rank};
use crate::core::villager::{AgeStage, Gender, RelationshipState, VillagerData};

type HudBatch = ();
type NativeScreenView<'a> = ScreenView<'a>;

struct Text(String);
impl Text {
    fn literal(s: impl Into<String>) -> Self {
        Self(s.into())
    }
}

struct UiHost<'a> {
    client: &'a dyn ClientHost,
    draw: &'a mut dyn DrawContext,
}

impl<'a> UiHost<'a> {
    #[inline]
    fn opaque(rgb_or_argb: u32) -> u32 {
        if rgb_or_argb <= 0x00FF_FFFF {
            0xFF00_0000 | rgb_or_argb
        } else {
            rgb_or_argb
        }
    }

    fn fill(&mut self, _batch: &mut HudBatch, rect: [f32; 4], argb: u32) {
        self.draw.fill(rect, argb);
    }

    fn gui_nine_slice(&mut self, _batch: &mut HudBatch, sprite: &str, rect: [f32; 4], tint: u32) {
        // Sunrise resuelve sprites del atlas GUI por id sin prefijo `gui/sprites/`
        // (ej. `"widget/button"`, `"widget/button_highlighted"`, `"widget/button_disabled"`).
        let key = sprite.strip_prefix("gui/sprites/").unwrap_or(sprite);
        self.draw.gui_nine_slice(key, rect, tint);
    }

    fn sprite(
        &mut self,
        _batch: &mut HudBatch,
        name: &str,
        src: [f32; 4],
        dst: [f32; 4],
    ) -> bool {
        self.draw.sprite_region(name, src, dst, None)
    }

    fn text(&mut self, _batch: &mut HudBatch, text: &str, at: [f32; 2], color: u32, shadow: bool) {
        self.draw.text(text, at, Self::opaque(color), shadow);
    }

    fn text_width(&self, s: &str) -> f32 {
        self.draw.text_width_styled(&mod_api::Text::literal(s))
    }

    fn item(&mut self, _batch: &mut HudBatch, item_id: &str, at: [f32; 2], size: f32) -> bool {
        let Ok(id) = Identifier::parse(item_id) else {
            return false;
        };
        let Some(key) = self.client.item_key(&id) else {
            return false;
        };
        self.draw.item(key, at, size)
    }

    fn gui_tooltip(&mut self, _batch: &mut HudBatch, lines: &[Text], at: [f32; 2]) {
        if lines.is_empty() {
            return;
        }
        let max_w = lines
            .iter()
            .map(|l| self.text_width(&l.0))
            .fold(0.0f32, f32::max);
        let bw = max_w + 10.0;
        let bh = (lines.len() as f32) * 11.0 + 6.0;
        let [sw, sh] = self.draw.size();
        let bx = (at[0] + 10.0).min((sw - bw - 4.0).max(4.0));
        let by = (at[1] - 12.0).clamp(4.0, (sh - bh - 4.0).max(4.0));
        self.draw.fill([bx, by, bw, bh], 0xF010_0010);
        self.draw.fill([bx, by, bw, 1.0], 0xCC50_00FF);
        self.draw.fill([bx, by + bh - 1.0, bw, 1.0], 0xCC28_007F);
        self.draw.fill([bx, by, 1.0, bh], 0xCC3C_00BF);
        self.draw.fill([bx + bw - 1.0, by, 1.0, bh], 0xCC3C_00BF);
        for (i, line) in lines.iter().enumerate() {
            self.draw.text(
                &line.0,
                [bx + 5.0, by + 4.0 + (i as f32) * 11.0],
                0xFFFF_FFFF,
                true,
            );
        }
    }
}
"""


def sync_core() -> None:
    dst = STARLING_DIR / "src" / "core"
    if dst.exists():
        shutil.rmtree(dst)
    dst.mkdir(parents=True)

    for src_file in sorted(MCA_CORE_SRC.glob("*.rs")):
        content = src_file.read_text(encoding="utf-8")
        # Reescribir `crate::` a `crate::core::` (sin duplicar si ya dice `crate::core::`).
        content = re.sub(r"\bcrate::(?!core::)", "crate::core::", content)
        # Reemplazar `env!("CARGO_PKG_VERSION")` mantiene la versión de `mca-starling/Cargo.toml` (1.0.0).
        out_name = "mod.rs" if src_file.name == "lib.rs" else src_file.name
        (dst / out_name).write_text(content, encoding="utf-8")


def sync_ui() -> None:
    src = MCA_UI_SRC.read_text(encoding="utf-8")
    # Sustituir bloque de imports superior por `UI_ADAPTER`
    m = re.search(
        r"use horizon_client::mod_api::\{Host, HudBatch, NativeScreenView, Text\};.*?use mca_core::villager::\{AgeStage, Gender, RelationshipState, VillagerData\};",
        src,
        flags=re.DOTALL,
    )
    if not m:
        raise RuntimeError("No se encontró el bloque de imports esperado en mca-native/api/src/ui.rs")
    out = src[: m.start()] + UI_ADAPTER + src[m.end() :]

    # Adaptar firmas de helpers internos (`host: &dyn Host` -> `host: &mut UiHost<'_>`)
    out = out.replace("host: &dyn Host,", "host: &mut UiHost<'_>,")
    out = out.replace(
        "pub fn render_interact_screen(\n    host: &mut UiHost<'_>,\n    batch: &mut HudBatch,\n    screen: &NativeScreenView<'_>,\n    state: &InteractUiState,\n) {",
        "pub fn render_interact_screen(\n    client: &dyn ClientHost,\n    draw: &mut dyn DrawContext,\n    screen: &NativeScreenView<'_>,\n    state: &InteractUiState,\n) {\n    let mut ui_host = UiHost { client, draw };\n    let host = &mut ui_host;\n    let batch = &mut ();",
    )

    (STARLING_DIR / "src" / "ui.rs").write_text(out, encoding="utf-8")


def sync_content() -> None:
    for folder in ("assets", "data"):
        dst = STARLING_DIR / folder
        if dst.exists():
            shutil.rmtree(dst)
        shutil.copytree(MCA_CONTENT / folder, dst)
    # En Sunrise 26.3 los registros van bajo `data/mca/sunrise/`, NO `data/mca/horizon/`.
    old_reg = STARLING_DIR / "data" / "mca" / "horizon"
    new_reg = STARLING_DIR / "data" / "mca" / "sunrise"
    if old_reg.exists():
        if new_reg.exists():
            shutil.rmtree(new_reg)
        old_reg.rename(new_reg)


def pack_smod(out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    manifest = (STARLING_DIR / "sunrise-mod.toml").read_text(encoding="utf-8")
    # En el `.smod` empaquetado Sunrise espera `api = "0.2"` y `capabilities = ["registries"]`.
    if 'api = "' not in manifest:
        manifest = manifest.replace(
            'side = "both"\n',
            'side = "both"\napi = "0.2"\ncapabilities = ["registries"]\n',
        )

    tmp = out_path.with_suffix(".smod.partial")
    count = 0
    with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("sunrise-mod.toml", manifest)
        count += 1
        for top in ("Cargo.toml", "Cargo.lock", "src", "assets", "data"):
            p = STARLING_DIR / top
            if not p.exists():
                continue
            if p.is_file():
                zf.write(p, arcname=top)
                count += 1
            else:
                for root, dirs, files in os.walk(p):
                    dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "target")
                    for fname in sorted(files):
                        fp = Path(root) / fname
                        if fp.is_symlink():
                            continue
                        rel = fp.relative_to(STARLING_DIR).as_posix()
                        zf.write(fp, arcname=rel)
                        count += 1
    tmp.replace(out_path)
    print(f"Empaquetado {out_path} ({count} archivos, {out_path.stat().st_size / (1024*1024):.2f} MiB)")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--sync-only", action="store_true")
    parser.add_argument("--out", type=Path, default=STARLING_DIR / "dist" / "mca-starling.smod")
    args = parser.parse_args()

    sync_core()
    sync_ui()
    sync_content()
    print("Sincronizados src/core/, src/ui.rs, assets/ y data/mca/sunrise/ en mca-starling/.")
    if not args.sync_only:
        pack_smod(args.out.resolve())


if __name__ == "__main__":
    main()
