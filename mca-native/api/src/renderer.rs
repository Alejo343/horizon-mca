//! Renderizador humanoide 64x64 para aldeanos MCA en el cliente Horizon (`mob_submit`).
//!
//! Dibuja 4 pases con `ModelPart` sobre el frame de `BlockEntityDraw`:
//! 1. Piel base con tinte genético (`skin_rgb`).
//! 2. Expresión facial / ojos con parpadeo periódico (`face/normal/<id>` o `blink`).
//! 3. Ropa según profesión y género (`clothing/normal/...`), ligeramente inflada para evitar z-fighting.
//! 4. Capas de cabello (`layered_hair/...` o `hair/...`) con tinte genético (`hair_rgb`).

use std::sync::OnceLock;

use horizon_client::mod_api::{
    BlockEntityDraw, CubeDeformation, CubeListBuilder, Host, LayerDefinition, MeshDefinition,
    ModelPart, NativeMobRender, PartPose,
};
use mca_core::villager::{AgeStage, VillagerData};

struct HumanoidTemplates {
    wide_skin: ModelPart,
    slim_skin: ModelPart,
    face_head: ModelPart,
    wide_clothing: ModelPart,
    slim_clothing: ModelPart,
    wide_hair: ModelPart,
    slim_hair: ModelPart,
}

static TEMPLATES: OnceLock<HumanoidTemplates> = OnceLock::new();

fn templates() -> &'static HumanoidTemplates {
    TEMPLATES.get_or_init(|| HumanoidTemplates {
        wide_skin: build_humanoid_layer(false, 0.0, false).bake_root(),
        slim_skin: build_humanoid_layer(true, 0.0, false).bake_root(),
        face_head: build_head_only_layer(0.06, false).bake_root(),
        wide_clothing: build_humanoid_layer(false, 0.14, true).bake_root(),
        slim_clothing: build_humanoid_layer(true, 0.14, true).bake_root(),
        // Pelo sobre modelo humanoide completo 64x64 para cubrir cabeza, hat, espalda (body/jacket) y pelo largo.
        wide_hair: build_humanoid_layer(false, 0.26, true).bake_root(),
        slim_hair: build_humanoid_layer(true, 0.26, true).bake_root(),
    })
}

/// Construye un modelo humanoide estándar 64x64 (UV idéntico a PlayerModel de Minecraft).
fn build_humanoid_layer(slim: bool, base_grow: f32, include_outer: bool) -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let inner = CubeDeformation::new(base_grow);
    let outer = CubeDeformation::new(base_grow + 0.25);
    let hat_grow = CubeDeformation::new(base_grow + 0.50);

    // Cabeza (pivot 0, 0, 0)
    let head_cubes = CubeListBuilder::create()
        .tex_offs(0, 0)
        .add_box_with([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], inner);
    let head = mesh.add_or_replace_child(root, "head", head_cubes, PartPose::ZERO);
    if include_outer {
        let hat = CubeListBuilder::create()
            .tex_offs(32, 0)
            .add_box_with([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], hat_grow);
        mesh.add_or_replace_child(head, "hat", hat, PartPose::ZERO);
    }

    // Torso (pivot 0, 0, 0)
    let body_cubes = CubeListBuilder::create()
        .tex_offs(16, 16)
        .add_box_with([-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], inner);
    let body = mesh.add_or_replace_child(root, "body", body_cubes, PartPose::ZERO);
    if include_outer {
        let jacket = CubeListBuilder::create()
            .tex_offs(16, 32)
            .add_box_with([-4.0, 0.0, -2.0], [8.0, 12.0, 4.0], outer);
        mesh.add_or_replace_child(body, "jacket", jacket, PartPose::ZERO);
    }

    // Brazos (slim = 3 px, wide = 4 px)
    let (arm_w, r_ox, arm_y) = if slim {
        (3.0, -2.0, 2.5)
    } else {
        (4.0, -3.0, 2.0)
    };
    let right_arm_cubes = CubeListBuilder::create()
        .tex_offs(40, 16)
        .add_box_with([r_ox, -2.0, -2.0], [arm_w, 12.0, 4.0], inner);
    let right_arm = mesh.add_or_replace_child(
        root,
        "right_arm",
        right_arm_cubes,
        PartPose::offset(-5.0, arm_y, 0.0),
    );
    if include_outer {
        let sleeve = CubeListBuilder::create()
            .tex_offs(40, 32)
            .add_box_with([r_ox, -2.0, -2.0], [arm_w, 12.0, 4.0], outer);
        mesh.add_or_replace_child(right_arm, "right_sleeve", sleeve, PartPose::ZERO);
    }

    let left_arm_cubes = CubeListBuilder::create()
        .tex_offs(32, 48)
        .add_box_with([-1.0, -2.0, -2.0], [arm_w, 12.0, 4.0], inner);
    let left_arm = mesh.add_or_replace_child(
        root,
        "left_arm",
        left_arm_cubes,
        PartPose::offset(5.0, arm_y, 0.0),
    );
    if include_outer {
        let sleeve = CubeListBuilder::create()
            .tex_offs(48, 48)
            .add_box_with([-1.0, -2.0, -2.0], [arm_w, 12.0, 4.0], outer);
        mesh.add_or_replace_child(left_arm, "left_sleeve", sleeve, PartPose::ZERO);
    }

    // Piernas
    let right_leg_cubes = CubeListBuilder::create()
        .tex_offs(0, 16)
        .add_box_with([-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], inner);
    let right_leg = mesh.add_or_replace_child(
        root,
        "right_leg",
        right_leg_cubes,
        PartPose::offset(-1.9, 12.0, 0.0),
    );
    if include_outer {
        let pants = CubeListBuilder::create()
            .tex_offs(0, 32)
            .add_box_with([-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], outer);
        mesh.add_or_replace_child(right_leg, "right_pants", pants, PartPose::ZERO);
    }

    let left_leg_cubes = CubeListBuilder::create()
        .tex_offs(16, 48)
        .add_box_with([-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], inner);
    let left_leg = mesh.add_or_replace_child(
        root,
        "left_leg",
        left_leg_cubes,
        PartPose::offset(1.9, 12.0, 0.0),
    );
    if include_outer {
        let pants = CubeListBuilder::create()
            .tex_offs(0, 48)
            .add_box_with([-2.0, 0.0, -2.0], [4.0, 12.0, 4.0], outer);
        mesh.add_or_replace_child(left_leg, "left_pants", pants, PartPose::ZERO);
    }

    LayerDefinition::create(mesh, 64, 64)
}

/// Modelo solo de cabeza (+ capa hat opcional) para cara/ojos y capas de cabello.
fn build_head_only_layer(base_grow: f32, include_hat: bool) -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let inner = CubeDeformation::new(base_grow);
    let head_cubes = CubeListBuilder::create()
        .tex_offs(0, 0)
        .add_box_with([-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], inner);
    let head = mesh.add_or_replace_child(root, "head", head_cubes, PartPose::ZERO);
    if include_hat {
        let hat = CubeListBuilder::create()
            .tex_offs(32, 0)
            .add_box_with(
                [-4.0, -8.0, -4.0],
                [8.0, 8.0, 8.0],
                CubeDeformation::new(base_grow + 0.36),
            );
        mesh.add_or_replace_child(head, "hat", hat, PartPose::ZERO);
    }
    LayerDefinition::create(mesh, 64, 64)
}

fn pose_humanoid(part: &mut ModelPart, mob: &NativeMobRender<'_>) {
    part.reset_all_poses();
    let head_y = mob.head_yaw.to_radians();
    let head_x = mob.pitch.to_radians();
    if let Some(head) = part.get_child_mut("head") {
        head.y_rot = head_y;
        head.x_rot = head_x;
    }

    let swing = (mob.walk_position * 0.6662).cos() * 1.4 * mob.walk_speed;
    let idle_z = (mob.age * 0.09).cos() * 0.04 + 0.04;
    let idle_x = (mob.age * 0.067).sin() * 0.04;

    if let Some(r_leg) = part.get_child_mut("right_leg") {
        r_leg.x_rot = swing;
    }
    if let Some(l_leg) = part.get_child_mut("left_leg") {
        l_leg.x_rot = -swing;
    }
    if let Some(r_arm) = part.get_child_mut("right_arm") {
        r_arm.x_rot = -swing * 0.5 + idle_x;
        r_arm.z_rot = idle_z;
    }
    if let Some(l_arm) = part.get_child_mut("left_arm") {
        l_arm.x_rot = swing * 0.5 - idle_x;
        l_arm.z_rot = -idle_z;
    }
}

fn pose_head_only(part: &mut ModelPart, mob: &NativeMobRender<'_>) {
    part.reset_all_poses();
    if let Some(head) = part.get_child_mut("head") {
        head.y_rot = mob.head_yaw.to_radians();
        head.x_rot = mob.pitch.to_radians();
    }
}

fn apply_hurt_tint(rgb: u32, hurt_time: i32) -> u32 {
    if hurt_time <= 0 {
        return rgb & 0xFF_FFFF;
    }
    let r = (((rgb >> 16) & 0xFF) as f32 * 0.6 + 255.0 * 0.4).min(255.0) as u32;
    let g = (((rgb >> 8) & 0xFF) as f32 * 0.55) as u32;
    let b = ((rgb & 0xFF) as f32 * 0.55) as u32;
    (r << 16) | (g << 8) | b
}

/// Dibuja un aldeano MCA humanoide completo. Devuelve `true` si pudo renderizar la piel base.
pub fn render_villager(
    host: &dyn Host,
    mob: &NativeMobRender<'_>,
    draw: &mut BlockEntityDraw,
    data: &VillagerData,
) -> bool {
    let tpl = templates();
    let slim = data.is_slim();

    let stage = if mob.baby {
        AgeStage::Child
    } else {
        data.age_stage
    };
    let sy = data.genetics.scale_y(stage, &data.traits);
    let sx = data.genetics.scale_xz(stage);

    let skin_sprite = data.skin_sprite();
    let skin_tint = apply_hurt_tint(data.genetics.skin_rgb(), mob.hurt_time);
    let white_tint = apply_hurt_tint(0xFF_FFFF, mob.hurt_time);
    let hair_tint = apply_hurt_tint(data.genetics.hair_rgb(), mob.hurt_time);

    let mut skin_part = if slim {
        tpl.slim_skin.clone()
    } else {
        tpl.wide_skin.clone()
    };
    pose_humanoid(&mut skin_part, mob);

    draw.push();
    // Caída lateral al morir (LivingEntityRenderer).
    if mob.death_time > 0 {
        let f = ((mob.death_time as f32 - 1.0 + mob.partial) / 20.0 * 1.6)
            .clamp(0.0, 1.0)
            .sqrt();
        draw.rotate_about([0.0, 0.0, 1.0], f * 90.0, [0.0, 0.0, 0.0]);
    }
    // Escala genética anclada a los pies (y = 0) y conversión al sistema de coordenadas de ModelPart.
    draw.scale([sx, sy, sx]);
    draw.scale([1.0, -1.0, -1.0]);
    draw.translate([0.0, -1.501, 0.0]);

    // 1. Piel base (si el sprite no existe en el atlas, devolvemos false para fallback seguro).
    if !host.draw_model_part(draw, &skin_part, &skin_sprite, skin_tint) {
        draw.pop();
        return false;
    }

    // 2. Cara y ojos: esclerótica/cejas en blanco + iris teñido con color genético de ojos.
    let blinking = ((mob.age as i32).wrapping_add((mob.id as i32).wrapping_mul(17))).rem_euclid(90) < 3;
    let face_sclera = data.face_sclera_sprite(blinking);
    let mut face_part = tpl.face_head.clone();
    pose_head_only(&mut face_part, mob);
    let _ = host.draw_model_part(draw, &face_part, &face_sclera, white_tint);
    if let Some(face_iris) = data.face_iris_sprite(blinking) {
        let eye_tint = apply_hurt_tint(data.genetics.eye_rgb(), mob.hurt_time);
        let _ = host.draw_model_part(draw, &face_part, &face_iris, eye_tint);
    }

    // 3. Ropa según profesión y género.
    let clothing_sprite = data.clothing_sprite();
    let mut clothing_part = if slim {
        tpl.slim_clothing.clone()
    } else {
        tpl.wide_clothing.clone()
    };
    pose_humanoid(&mut clothing_part, mob);
    let _ = host.draw_model_part(draw, &clothing_part, &clothing_sprite, white_tint);

    // 4. Capas de cabello sobre el modelo humanoide completo (cabeza, hat, nuca y pelo largo en espalda).
    let hair_sprites = data.hair_sprites();
    if !hair_sprites.is_empty() {
        let mut hair_part = if slim {
            tpl.slim_hair.clone()
        } else {
            tpl.wide_hair.clone()
        };
        pose_humanoid(&mut hair_part, mob);
        for sprite in &hair_sprites {
            let _ = host.draw_model_part(draw, &hair_part, sprite, hair_tint);
        }
    }

    draw.pop();
    true
}
