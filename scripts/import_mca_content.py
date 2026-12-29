#!/usr/bin/env python3
"""Importa y convierte los assets y datos de MCA Reborn (rama oficial 26.3 / 8.2.3+26.3, GPL-3.0)
al formato Content Mod (.hmod API 0.2) de Horizon 26.3 (resourcepack 97.1, datapack 121.0).
"""

import argparse
import json
import shutil
import struct
import zlib
from pathlib import Path
from typing import Any

# 15 bloques de BlocksMCA.java
BLOCKS: dict[str, dict[str, Any]] = {
    "rose_gold_block": {
        "template": "minecraft:gold_block",
        "properties": {
            "hardness": 3.0,
            "explosion_resistance": 6.0,
            "requires_tool": True,
            "sounds": "minecraft:gold_block",
        },
        "item": True,
    },
    "infernal_flame": {
        "template": "minecraft:soul_fire",
        "properties": {
            "light": 12,
            "occludes": False,
        },
        "item": False,
    },
}

HEADSTONES = [
    ("gravelling_headstone", "minecraft:stone", 2.0),
    ("upright_headstone", "minecraft:stone", 2.5),
    ("slanted_headstone", "minecraft:stone", 2.5),
    ("cross_headstone", "minecraft:stone", 2.5),
    ("wall_headstone", "minecraft:stone", 2.5),
    ("cobblestone_upright_headstone", "minecraft:cobblestone", 2.5),
    ("cobblestone_slanted_headstone", "minecraft:cobblestone", 2.5),
    ("wooden_upright_headstone", "minecraft:oak_planks", 1.5),
    ("wooden_slanted_headstone", "minecraft:oak_planks", 1.5),
    ("golden_upright_headstone", "minecraft:gold_block", 3.0),
    ("golden_slanted_headstone", "minecraft:gold_block", 3.0),
    ("deepslate_upright_headstone", "minecraft:deepslate", 3.5),
    ("deepslate_slanted_headstone", "minecraft:deepslate", 3.5),
]

for hs_id, hs_sound, hs_hard in HEADSTONES:
    BLOCKS[hs_id] = {
        "template": "minecraft:carved_pumpkin",
        "properties": {
            "hardness": hs_hard,
            "explosion_resistance": 6.0,
            "sounds": hs_sound,
            "occludes": False,
        },
        "shapes": {"default": [[0.125, 0.0, 0.125, 0.875, 0.875, 0.875]]},
        "item": True,
    }

# 42 ítems independientes (los otros 14 se generan vía `"item": true` en BLOCKS).
ITEMS: dict[str, dict[str, Any]] = {
    # Huevos generadores
    "male_villager_spawn_egg": {"template": "minecraft:villager_spawn_egg", "max_stack_size": 64},
    "female_villager_spawn_egg": {"template": "minecraft:villager_spawn_egg", "max_stack_size": 64},
    "male_zombie_villager_spawn_egg": {"template": "minecraft:zombie_villager_spawn_egg", "max_stack_size": 64},
    "female_zombie_villager_spawn_egg": {"template": "minecraft:zombie_villager_spawn_egg", "max_stack_size": 64},
    "grim_reaper_spawn_egg": {"template": "minecraft:wither_skeleton_spawn_egg", "max_stack_size": 64},
    # Bebés
    "baby_boy": {"template": "minecraft:paper", "max_stack_size": 1, "rarity": "uncommon"},
    "baby_girl": {"template": "minecraft:paper", "max_stack_size": 1, "rarity": "uncommon"},
    "sirben_baby_boy": {"template": "minecraft:paper", "max_stack_size": 1, "rarity": "rare"},
    "sirben_baby_girl": {"template": "minecraft:paper", "max_stack_size": 1, "rarity": "rare"},
    # Anillos y romance
    "wedding_ring": {"template": "minecraft:gold_ingot", "max_stack_size": 1, "rarity": "uncommon"},
    "wedding_ring_rg": {"template": "minecraft:gold_ingot", "max_stack_size": 1, "rarity": "uncommon"},
    "engagement_ring": {"template": "minecraft:gold_ingot", "max_stack_size": 1, "rarity": "uncommon"},
    "engagement_ring_rg": {"template": "minecraft:gold_ingot", "max_stack_size": 1, "rarity": "uncommon"},
    "matchmakers_ring": {"template": "minecraft:gold_ingot", "max_stack_size": 2, "rarity": "uncommon"},
    "bouquet": {"template": "minecraft:poppy", "max_stack_size": 1},
    # Herramientas, cosméticos y utilidades MCA
    "villager_editor": {"template": "minecraft:stick", "max_stack_size": 1, "rarity": "epic"},
    "staff_of_life": {"template": "minecraft:blaze_rod", "max_stack_size": 1, "rarity": "epic"},
    "whistle": {"template": "minecraft:iron_ingot", "max_stack_size": 1},
    "blueprint": {"template": "minecraft:paper", "max_stack_size": 1, "rarity": "uncommon"},
    "family_tree": {"template": "minecraft:book", "max_stack_size": 1, "rarity": "uncommon"},
    "villager_tracker": {"template": "minecraft:compass", "max_stack_size": 1},
    "scythe": {
        "template": "minecraft:diamond_sword",
        "max_stack_size": 1,
        "rarity": "epic",
        "components": {
            "minecraft:max_damage": 1561,
            "minecraft:attribute_modifiers": [
                {
                    "type": "minecraft:attack_damage",
                    "id": "minecraft:base_attack_damage",
                    "amount": 9.0,
                    "operation": "add_value",
                    "slot": "mainhand",
                }
            ],
        },
    },
    "potion_of_femininity": {"template": "minecraft:glass_bottle", "max_stack_size": 1, "rarity": "uncommon"},
    "potion_of_masculinity": {"template": "minecraft:glass_bottle", "max_stack_size": 1, "rarity": "uncommon"},
    "needle_and_thread": {"template": "minecraft:string", "max_stack_size": 1},
    "comb": {"template": "minecraft:stick", "max_stack_size": 1},
    # Libros y papeles
    "book_death": {"template": "minecraft:book", "max_stack_size": 1},
    "book_romance": {"template": "minecraft:book", "max_stack_size": 1},
    "book_family": {"template": "minecraft:book", "max_stack_size": 1},
    "book_rose_gold": {"template": "minecraft:book", "max_stack_size": 1},
    "book_infection": {"template": "minecraft:book", "max_stack_size": 1},
    "book_blueprint": {"template": "minecraft:book", "max_stack_size": 1},
    "book_supporters": {"template": "minecraft:book", "max_stack_size": 1},
    "book_cult_0": {"template": "minecraft:book", "max_stack_size": 1},
    "book_cult_1": {"template": "minecraft:book", "max_stack_size": 1},
    "book_cult_2": {"template": "minecraft:book", "max_stack_size": 1},
    "book_cult_ancient": {"template": "minecraft:book", "max_stack_size": 1, "rarity": "rare"},
    "civil_registry": {"template": "minecraft:book", "max_stack_size": 1, "rarity": "uncommon"},
    "letter": {"template": "minecraft:paper", "max_stack_size": 16},
    "divorce_papers": {"template": "minecraft:paper", "max_stack_size": 16},
    # Materiales
    "rose_gold_dust": {"template": "minecraft:glowstone_dust", "max_stack_size": 64},
    "rose_gold_ingot": {"template": "minecraft:gold_ingot", "max_stack_size": 64},
}

ENTITY_TYPES: dict[str, dict[str, Any]] = {
    "male_villager": {
        "template": "minecraft:wandering_trader",
        "attributes": {
            "minecraft:max_health": 20.0,
            "minecraft:movement_speed": 0.5,
            "minecraft:follow_range": 48.0,
        },
    },
    "female_villager": {
        "template": "minecraft:wandering_trader",
        "attributes": {
            "minecraft:max_health": 20.0,
            "minecraft:movement_speed": 0.5,
            "minecraft:follow_range": 48.0,
        },
    },
    "male_zombie_villager": {
        "template": "minecraft:zombie",
        "attributes": {
            "minecraft:max_health": 20.0,
            "minecraft:movement_speed": 0.25,
        },
    },
    "female_zombie_villager": {
        "template": "minecraft:zombie",
        "attributes": {
            "minecraft:max_health": 20.0,
            "minecraft:movement_speed": 0.25,
        },
    },
    "grim_reaper": {
        "template": "minecraft:zombie",
        "attributes": {
            "minecraft:max_health": 300.0,
            "minecraft:attack_damage": 8.0,
            "minecraft:movement_speed": 0.3,
        },
    },
}

MENUS: dict[str, dict[str, Any]] = {
    "villager_inventory": {"slots": 27, "data_slots": 0},
}


def write_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def convert_ingredient_1_21_to_26_3(ing: Any) -> Any:
    """Convierte ingredientes 1.21.1 (`{"item": "..."}` / `{"tag": "..."}`) a strings 26.3."""
    if isinstance(ing, str):
        return ing
    if isinstance(ing, dict):
        if "item" in ing:
            return ing["item"]
        if "tag" in ing:
            tag = ing["tag"]
            return tag if tag.startswith("#") else f"#{tag}"
        return ing
    if isinstance(ing, list):
        converted = [convert_ingredient_1_21_to_26_3(x) for x in ing]
        if len(converted) == 1:
            return converted[0]
        # En 26.3, un ingrediente puede ser una lista de ítems (no mezclar con tags).
        if all(isinstance(x, str) and not x.startswith("#") for x in converted):
            return converted
        return converted[0]
    return ing


def convert_recipe(recipe: dict[str, Any]) -> dict[str, Any]:
    out = dict(recipe)
    rtype = out.get("type", "")
    if rtype == "minecraft:crafting_shaped" and isinstance(out.get("key"), dict):
        out["key"] = {k: convert_ingredient_1_21_to_26_3(v) for k, v in out["key"].items()}
    elif rtype == "minecraft:crafting_shapeless" and isinstance(out.get("ingredients"), list):
        out["ingredients"] = [convert_ingredient_1_21_to_26_3(x) for x in out["ingredients"]]
    elif rtype in ("minecraft:smelting", "minecraft:blasting", "minecraft:smoking", "minecraft:campfire_cooking"):
        if "ingredient" in out:
            out["ingredient"] = convert_ingredient_1_21_to_26_3(out["ingredient"])
    return out


def _decode_png_rgba(path: Path) -> tuple[int, int, list[list[tuple[int, int, int, int]]]]:
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"Not a PNG: {path}"
    pos = 8
    idat = bytearray()
    w = h = color_type = 0
    palette: list[tuple[int, int, int]] | None = None
    trns: bytes | None = None
    while pos < len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, _bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
        elif ctype == b"PLTE":
            palette = [tuple(chunk[i : i + 3]) for i in range(0, len(chunk), 3)]
        elif ctype == b"tRNS":
            trns = chunk
        elif ctype == b"IDAT":
            idat.extend(chunk)
    raw = zlib.decompress(bytes(idat))
    bpp = {6: 4, 2: 3, 3: 1, 4: 2, 0: 1}[color_type]
    stride = w * bpp
    out = bytearray(w * h * bpp)

    def paeth(a: int, b: int, c: int) -> int:
        p = a + b - c
        pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
        return a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)

    i = 0
    for y in range(h):
        ft = raw[i]
        i += 1
        for x in range(stride):
            v = raw[i]
            i += 1
            a = out[y * stride + x - bpp] if x >= bpp else 0
            b = out[(y - 1) * stride + x] if y > 0 else 0
            c = out[(y - 1) * stride + x - bpp] if (x >= bpp and y > 0) else 0
            if ft == 1:
                v = (v + a) & 0xFF
            elif ft == 2:
                v = (v + b) & 0xFF
            elif ft == 3:
                v = (v + ((a + b) >> 1)) & 0xFF
            elif ft == 4:
                v = (v + paeth(a, b, c)) & 0xFF
            out[y * stride + x] = v

    pixels: list[list[tuple[int, int, int, int]]] = []
    for y in range(h):
        row: list[tuple[int, int, int, int]] = []
        for x in range(w):
            off = y * stride + x * bpp
            if color_type == 6:
                row.append((out[off], out[off + 1], out[off + 2], out[off + 3]))
            elif color_type == 2:
                row.append((out[off], out[off + 1], out[off + 2], 255))
            elif color_type == 3 and palette is not None:
                idx = out[off]
                r, g, b = palette[idx]
                a = trns[idx] if (trns is not None and idx < len(trns)) else 255
                row.append((r, g, b, a))
            else:
                v = out[off]
                a = out[off + 1] if bpp == 2 else 255
                row.append((v, v, v, a))
        pixels.append(row)
    return w, h, pixels


def _encode_png_rgba(path: Path, w: int, h: int, pixels: list[list[tuple[int, int, int, int]]]) -> None:
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for r, g, b, a in pixels[y]:
            rows.extend((r, g, b, a))

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(rows), 9)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b""))


def split_face_chroma_key(face_dir: Path) -> int:
    """Separa el verde chroma-key (0, G, 0) del iris en `<id>_sclera.png` + `<id>_iris.png`."""
    generated = 0
    for png in sorted(face_dir.glob("*.png")):
        if png.stem == "blink" or png.stem.endswith("_sclera") or png.stem.endswith("_iris"):
            continue
        w, h, px = _decode_png_rgba(png)
        sclera: list[list[tuple[int, int, int, int]]] = []
        iris: list[list[tuple[int, int, int, int]]] = []
        for row in px:
            s_row: list[tuple[int, int, int, int]] = []
            i_row: list[tuple[int, int, int, int]] = []
            for r, g, b, a in row:
                # MCA pinta el iris en verde puro (r <= 15, g >= 80, b <= 15).
                if a > 0 and r <= 15 and b <= 15 and g >= 80:
                    s_row.append((0, 0, 0, 0))
                    i_row.append((g, g, g, a))
                else:
                    s_row.append((r, g, b, a))
                    i_row.append((0, 0, 0, 0))
            sclera.append(s_row)
            iris.append(i_row)
        _encode_png_rgba(face_dir / f"{png.stem}_sclera.png", w, h, sclera)
        _encode_png_rgba(face_dir / f"{png.stem}_iris.png", w, h, iris)
        png.unlink()
        generated += 2
    return generated


def copy_tree(src: Path, dst: Path) -> int:
    if not src.exists():
        return 0
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst)
    return sum(1 for p in dst.rglob("*") if p.is_file())


def import_content(upstream_root: Path, out_content: Path) -> None:
    res = upstream_root / "common" / "src" / "main" / "resources"
    src_assets = res / "assets" / "mca"
    src_data = res / "data" / "mca"
    if not src_assets.exists() or not src_data.exists():
        raise FileNotFoundError(f"No se encontró assets/mca o data/mca en {res}")

    dst_assets = out_content / "assets" / "mca"
    dst_data = out_content / "data" / "mca"

    # Limpiar directorios generados manteniendo horizon-mod.toml intacto.
    for sub in (dst_assets, dst_data):
        if sub.exists():
            shutil.rmtree(sub)
    dst_assets.mkdir(parents=True, exist_ok=True)
    dst_data.mkdir(parents=True, exist_ok=True)

    counts: dict[str, int] = {}

    # 1. Copiar assets compatibles (excluimos shaders post-procesado Java y movemos skins útiles
    #    a `assets/mca/textures/entity/mca/` para que el atlas de Horizon los cargue como sprites
    #    `"mca:entity/mca/..."` en `draw_model_part`).
    for folder in ["api", "blockstates", "lang", "models", "particles", "sounds", "textures"]:
        counts[f"assets/{folder}"] = copy_tree(src_assets / folder, dst_assets / folder)
    # Exponer `textures/gui.png` dentro de `textures/gui/` para que Horizon lo empaque
    # automáticamente en el atlas GUI como `"mca:gui/mca_icons"` (usado en `InteractScreen`).
    gui_png = src_assets / "textures" / "gui.png"
    if gui_png.exists():
        (dst_assets / "textures" / "gui").mkdir(parents=True, exist_ok=True)
        shutil.copy2(gui_png, dst_assets / "textures" / "gui" / "mca_icons.png")
        counts["assets/gui_mca_icons"] = 1
    entity_mca_dst = dst_assets / "textures" / "entity" / "mca"
    mirrored_skins = 0
    for sub in ["skin", "face/normal", "hair", "layered_hair", "clothing/normal"]:
        mirrored_skins += copy_tree(src_assets / "skins" / sub, entity_mca_dst / sub)
    counts["assets/entity_mca_skins"] = mirrored_skins
    counts["assets/face_split_pngs"] = split_face_chroma_key(entity_mca_dst / "face" / "normal")
    if (src_assets / "sounds.json").exists():
        shutil.copy2(src_assets / "sounds.json", dst_assets / "sounds.json")
        counts["assets/sounds.json"] = 1

    # Añadir clave de creative tab en en_us y es_es (y fallback si ya existen).
    for lang_file, tab_title in [
        ("en_us.json", "Minecraft Comes Alive"),
        ("es_es.json", "Minecraft Comes Alive"),
    ]:
        lf = dst_assets / "lang" / lang_file
        if lf.exists():
            lang_data = json.loads(lf.read_text(encoding="utf-8"))
            lang_data.setdefault("itemGroup.mca.main", tab_title)
            write_json(lf, lang_data)

    # 2. Definiciones de ítem 26.3 (`assets/mca/items/<id>.json`) para los 56 ítems.
    # Reutilizamos el JSON nativo 26.3 de MCA cuando no depende de componentes custom aún no registrados.
    all_item_ids: list[str] = list(ITEMS.keys()) + [
        bid for bid, bspec in BLOCKS.items() if bspec.get("item") is True
    ]
    native_items_dir = src_assets / "items"
    for item_id in all_item_ids:
        native_file = native_items_dir / f"{item_id}.json"
        used_native = False
        if native_file.exists():
            raw_text = native_file.read_text(encoding="utf-8")
            # Evitar componentes custom (`mca:...`) todavía no registrados en Fase 2.
            if '"mca:' not in raw_text or '"model": "mca:' in raw_text and '"component": "mca:' not in raw_text:
                parsed = json.loads(raw_text)
                write_json(dst_assets / "items" / f"{item_id}.json", parsed)
                used_native = True
        if not used_native:
            model_ref = f"mca:item/{item_id}"
            if not (dst_assets / "models" / "item" / f"{item_id}.json").exists():
                if (dst_assets / "models" / "block" / f"{item_id}.json").exists():
                    model_ref = f"mca:block/{item_id}"
            write_json(
                dst_assets / "items" / f"{item_id}.json",
                {"model": {"type": "minecraft:model", "model": model_ref}},
            )
    counts["assets/items(26.3)"] = len(all_item_ids)

    # 3. Declaraciones Horizon (`data/mca/horizon/{block,item,entity_type,menu,creative_tab}`).
    for bid, bspec in BLOCKS.items():
        write_json(dst_data / "horizon" / "block" / f"{bid}.json", bspec)
    for iid, ispec in ITEMS.items():
        write_json(dst_data / "horizon" / "item" / f"{iid}.json", ispec)
    for eid, espec in ENTITY_TYPES.items():
        write_json(dst_data / "horizon" / "entity_type" / f"{eid}.json", espec)
    for mid, mspec in MENUS.items():
        write_json(dst_data / "horizon" / "menu" / f"{mid}.json", mspec)

    write_json(
        dst_data / "horizon" / "creative_tab" / "mca.json",
        {
            "title": "itemGroup.mca.main",
            "icon": "mca:wedding_ring",
            "items": [f"mca:{iid}" for iid in all_item_ids],
        },
    )
    counts["horizon/declarations"] = len(BLOCKS) + len(ITEMS) + len(ENTITY_TYPES) + len(MENUS) + 1

    # 4. Copiar datos de dominio MCA (diálogos, regalos, nombres, pieles, edificios, tags, loot).
    # Omitimos `advancement` en Fase 1 hasta registrar los 10 `native_criteria` de MCA en Fase 5/6.
    for folder in ["building_types", "dialogues", "gifts", "hair_layers", "loot_table", "mca_names", "skins", "tags", "tasks"]:
        counts[f"data/{folder}"] = copy_tree(src_data / folder, dst_data / folder)

    # 4b. Consolidar traducciones oficiales de MCA (`assets/mca/lang`, `assets/mca_dialogue/lang`
    #     y los 18 packs `assets/mca_dialogue_<personalidad>/lang`) en `data/mca/mca_lang/`
    #     para que el servidor y la UI nativa usen los diálogos y textos 100% reales de MCA Reborn.
    lang_namespaces = ["mca", "mca_dialogue"] + sorted(
        p.name for p in (res / "assets").iterdir() if p.is_dir() and p.name.startswith("mca_dialogue_")
    )
    en_merged: dict[str, str] = {}
    es_merged: dict[str, str] = {}
    for ns in lang_namespaces:
        en_file = res / "assets" / ns / "lang" / "en_us.json"
        if en_file.exists():
            en_merged.update(json.loads(en_file.read_text(encoding="utf-8")))
        es_file = res / "assets" / ns / "lang" / "es_es.json"
        if es_file.exists():
            es_merged.update(json.loads(es_file.read_text(encoding="utf-8")))
    # Guardamos `es_es.json` solo con claves realmente traducidas al español para que el motor
    # prefiera el diálogo general en español antes que un override de personalidad en inglés,
    # usando `en_us.json` como respaldo final cuando una clave no exista en español.
    write_json(dst_data / "mca_lang" / "es_es.json", es_merged)
    write_json(dst_data / "mca_lang" / "en_us.json", en_merged)
    counts["data/mca_lang(es_es)"] = len(es_merged)
    counts["data/mca_lang(en_us)"] = len(en_merged)

    # 5. Convertir las 50 recetas 1.21.1 -> 26.3.
    rec_count = 0
    for rp in sorted((src_data / "recipe").glob("*.json")):
        raw = json.loads(rp.read_text(encoding="utf-8"))
        conv = convert_recipe(raw)
        write_json(dst_data / "recipe" / rp.name, conv)
        rec_count += 1
    counts["data/recipe(26.3)"] = rec_count

    print("Importación completada:")
    for k, v in counts.items():
        print(f"  {k:24s}: {v}")
    total_files = sum(1 for p in out_content.rglob("*") if p.is_file())
    total_mb = sum(p.stat().st_size for p in out_content.rglob("*") if p.is_file()) / (1024 * 1024)
    print(f"Total en {out_content}: {total_files} archivos ({total_mb:.2f} MiB)")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--upstream", type=Path, required=True, help="Ruta al clon de Luke100000/minecraft-comes-alive")
    parser.add_argument("--out", type=Path, default=Path("mca-content"), help="Carpeta destino del Content Mod")
    args = parser.parse_args()
    import_content(args.upstream.resolve(), args.out.resolve())


if __name__ == "__main__":
    main()
