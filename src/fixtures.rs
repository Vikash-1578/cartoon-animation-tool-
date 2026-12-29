use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use image::{Rgba, RgbaImage};

use crate::anim::{AnimationClip, Easing, Keyframe};
use crate::mesh2d::{auto_bind_weights, SpriteMesh};
use crate::model::{
    Bone, Camera2D, Character, ColorRgba, Expression, FramingMode, HairStyle, IkChain, MouthShape,
    OutfitKind, PlaceKind, Prop, PropKind, Scene, SpriteLayer, Transform2D, Vec2f,
};
use crate::project::{save_project, ProjectFile};

pub fn generate_actions(dir: &Path) -> Result<std::path::PathBuf, String> {
    use crate::sequence::Action;
    let mut scene = crate::model::demo_scene();
    scene.characters[0] = crate::model::preset_chintu(1, Vec2f::new(-145., 45.));
    let mut clip = AnimationClip::new("Walk, stop, talk", 0.5);
    for (action, seconds) in [(Action::Walk, 3.), (Action::Stop, 1.), (Action::Talk, 3.2)] {
        clip.sequence(&scene.characters[0], action, seconds, 205., None)?;
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join("actions.cartoon.json");
    if path.exists() {
        return Err("Choose an empty fixture folder".into());
    }
    save_project(&path, &ProjectFile::new(scene, clip))?;
    Ok(path)
}

/// Procedurally generates the lightweight, reproducible **Robu** custom mesh test character fixture
/// into `out_dir` using ONLY pure Rust + the existing `image` crate (zero embedded binary assets!).
///
/// Output layout:
/// ```text
/// <out_dir>/
///   robu.cartoon.json        (relative paths -> assets/robu_*.png)
///   assets/
///     robu_head.png
///     robu_torso.png
///     robu_arm.png
/// ```
pub fn generate_robu_fixture(out_dir: &Path) -> Result<std::path::PathBuf, String> {
    let assets_dir = out_dir.join("assets");
    fs::create_dir_all(&assets_dir)
        .map_err(|e| format!("Could not create fixture dir {}: {e}", assets_dir.display()))?;

    // 1. Original striped teal/gold deformable arm sprite (160x44 RGBA)
    let mut arm_img = RgbaImage::new(160, 44);
    for y in 0..44u32 {
        for x in 0..160u32 {
            let border = !(3..157).contains(&x) || !(3..41).contains(&y);
            let px = if border {
                Rgba([24, 34, 46, 255])
            } else if (x / 10) % 2 == 0 {
                Rgba([28, 168, 184, 255])
            } else {
                Rgba([248, 192, 68, 255])
            };
            arm_img.put_pixel(x, y, px);
        }
    }
    arm_img
        .save(assets_dir.join("robu_arm.png"))
        .map_err(|e| format!("Failed saving robu_arm.png: {e}"))?;

    // 2. Original smiling robot head sprite (120x120 RGBA)
    let mut head_img = RgbaImage::from_pixel(120, 120, Rgba([0, 0, 0, 0]));
    for y in 0..120u32 {
        for x in 0..120u32 {
            let dx = x as f32 - 60.0;
            let dy = y as f32 - 60.0;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 55.0 {
                continue;
            }
            let mut col = if d > 50.5 {
                Rgba([24, 34, 46, 255])
            } else {
                Rgba([42, 118, 148, 255])
            };
            // Eyes + pupils
            for ex in [40.0_f32, 80.0] {
                let ed = ((x as f32 - ex).powi(2) + (y as f32 - 48.0).powi(2)).sqrt();
                if ed <= 11.0 {
                    col = Rgba([240, 255, 255, 255]);
                }
                let pd = ((x as f32 - (ex + 2.0)).powi(2) + (y as f32 - 49.0).powi(2)).sqrt();
                if pd <= 5.0 {
                    col = Rgba([18, 34, 48, 255]);
                }
            }
            // Smile arc
            let sd = ((x as f32 - 60.0).powi(2) + (y as f32 - 66.0).powi(2)).sqrt();
            if y >= 72 && (17.0..=22.0).contains(&sd) && (38..=82).contains(&x) {
                col = Rgba([255, 214, 96, 255]);
            }
            head_img.put_pixel(x, y, col);
        }
    }
    head_img
        .save(assets_dir.join("robu_head.png"))
        .map_err(|e| format!("Failed saving robu_head.png: {e}"))?;

    // 3. Original robot torso sprite (110x140 RGBA)
    let mut torso_img = RgbaImage::new(110, 140);
    for y in 0..140u32 {
        for x in 0..110u32 {
            let border = !(5..105).contains(&x) || !(5..135).contains(&y);
            let cd = ((x as f32 - 55.0).powi(2) + (y as f32 - 58.0).powi(2)).sqrt();
            let px = if border {
                Rgba([24, 34, 46, 255])
            } else if cd <= 20.0 {
                Rgba([248, 192, 68, 255])
            } else {
                Rgba([36, 86, 122, 255])
            };
            torso_img.put_pixel(x, y, px);
        }
    }
    torso_img
        .save(assets_dir.join("robu_torso.png"))
        .map_err(|e| format!("Failed saving robu_torso.png: {e}"))?;

    // 4. Custom 4-bone rig + IK chain + relative sprites + 8x2 auto-bound deformable arm mesh
    let mut ch = Character {
        id: 1,
        name: "Robu".into(),
        root_position: Vec2f::new(-60.0, 95.0),
        rest_root_position: Vec2f::new(-60.0, 95.0),
        scale: 1.0,
        flip_x: false,
        mouth_shape: MouthShape::Smile,
        blinking: false,
        hair_style: HairStyle::ShortCap,
        hair_color: ColorRgba::rgb(40, 40, 40),
        speech_text: String::new(),
        show_bubble: false,
        expression: Expression::Normal,
        outfit: OutfitKind::Casual,
        has_mustache: false,
        has_beard: false,
        has_bindi: false,
        ik_chains: vec![IkChain::new("Arm IK", 3, 4, -1.0)],
        bones: vec![
            Bone {
                id: 1,
                name: "BodyRoot".into(),
                parent: None,
                local: Transform2D {
                    position: Vec2f::ZERO,
                    rotation: -std::f32::consts::FRAC_PI_2,
                    scale: Vec2f::ONE,
                },
                length: 110.0,
                rest_position: Vec2f::ZERO,
                rest_rotation: -std::f32::consts::FRAC_PI_2,
                min_rotation: -2.2,
                max_rotation: -0.9,
                pin_position: false,
                attachments: vec![],
            },
            Bone {
                id: 2,
                name: "Head".into(),
                parent: Some(1),
                local: Transform2D {
                    position: Vec2f::new(120.0, 0.0),
                    rotation: 0.0,
                    scale: Vec2f::ONE,
                },
                length: 70.0,
                rest_position: Vec2f::new(120.0, 0.0),
                rest_rotation: 0.0,
                min_rotation: -0.7,
                max_rotation: 0.7,
                pin_position: true,
                attachments: vec![],
            },
            Bone {
                id: 3,
                name: "UpperArm".into(),
                parent: Some(1),
                local: Transform2D {
                    position: Vec2f::new(90.0, 42.0),
                    rotation: 2.1,
                    scale: Vec2f::ONE,
                },
                length: 100.0,
                rest_position: Vec2f::new(90.0, 42.0),
                rest_rotation: 2.1,
                min_rotation: 0.2,
                max_rotation: 3.1,
                pin_position: true,
                attachments: vec![],
            },
            Bone {
                id: 4,
                name: "Forearm".into(),
                parent: Some(3),
                local: Transform2D {
                    position: Vec2f::new(100.0, 0.0),
                    rotation: 0.0,
                    scale: Vec2f::ONE,
                },
                length: 100.0,
                rest_position: Vec2f::new(100.0, 0.0),
                rest_rotation: 0.0,
                min_rotation: -2.4,
                max_rotation: 0.5,
                pin_position: true,
                attachments: vec![],
            },
        ],
    };

    let mut arm_sprite = SpriteLayer {
        id: 3,
        name: "RobuArm".into(),
        path: "assets/robu_arm.png".into(),
        bone_id: Some(3),
        character_id: Some(1),
        offset: Vec2f::new(100.0, 0.0),
        rotation: 0.0,
        scale: 1.25,
        flip_x: false,
        opacity: 1.0,
        visible: true,
        z_order: 4,
        mesh: None,
    };
    let mut mesh = SpriteMesh::generate_grid(8, 2);
    auto_bind_weights(&mut mesh, &arm_sprite, (160.0, 44.0), &ch, &[3, 4], 42.0);
    arm_sprite.mesh = Some(mesh);

    let scene = Scene {
        name: "Robu Custom Mesh Sequence".into(),
        place: PlaceKind::Studio,
        sky_top: ColorRgba::rgb(216, 232, 248),
        sky_bottom: ColorRgba::rgb(240, 246, 252),
        hill_color: ColorRgba::rgb(178, 196, 218),
        ground_color: ColorRgba::rgb(132, 148, 172),
        characters: vec![ch.clone()],
        props: vec![Prop {
            id: 1,
            name: "Golden Orb".into(),
            kind: PropKind::Balloon,
            position: Vec2f::new(185.0, 95.0),
            scale: 0.9,
            color: ColorRgba::rgb(255, 196, 56),
            behind: false,
        }],
        camera: Camera2D {
            position: Vec2f::new(0.0, -20.0),
            zoom: 1.0,
        },
        bg_image_path: None,
        sprites: vec![
            SpriteLayer {
                id: 1,
                name: "RobuTorso".into(),
                path: "assets/robu_torso.png".into(),
                bone_id: Some(1),
                character_id: Some(1),
                offset: Vec2f::new(55.0, 0.0),
                rotation: std::f32::consts::FRAC_PI_2,
                scale: 1.0,
                flip_x: false,
                opacity: 1.0,
                visible: true,
                z_order: 1,
                mesh: None,
            },
            SpriteLayer {
                id: 2,
                name: "RobuHead".into(),
                path: "assets/robu_head.png".into(),
                bone_id: Some(2),
                character_id: Some(1),
                offset: Vec2f::new(42.0, 0.0),
                rotation: std::f32::consts::FRAC_PI_2,
                scale: 0.92,
                flip_x: false,
                opacity: 1.0,
                visible: true,
                z_order: 3,
                mesh: None,
            },
            arm_sprite,
        ],
        strokes: Vec::new(),
        show_builtin_shapes: false,
        framing_mode: FramingMode::Fit,
        audio_tracks: Vec::new(),
        audio_duration_policy: crate::audio::AudioDurationPolicy::PadToTimeline,
    };

    // 12-second 8-beat animation: neutral -> notice -> head tilt -> lift -> 85° bend -> reach -> wave -> neutral
    let mut clip = AnimationClip::new("RobuReach12s", 12.0);
    clip.fps = 24.0;
    let poses: [(f32, f32, f32, f32, f32, f32, f32); 6] = [
        (0.0, -std::f32::consts::FRAC_PI_2, 0.0, 2.1, 0.0, 0.0, 0.0),
        (2.0, -1.50, 0.35, 1.8, -0.3, 10.0, 0.0),
        (4.5, -1.42, 0.45, 1.25, -1.45, 25.0, -5.0),
        (7.0, -1.35, 0.30, 1.55, -0.45, 55.0, -2.0),
        (9.5, -1.48, 0.15, 1.65, -1.10, 25.0, 0.0),
        (12.0, -std::f32::consts::FRAC_PI_2, 0.0, 2.1, 0.0, 0.0, 0.0),
    ];
    for (t, r1, r2, r3, r4, ox, oy) in poses {
        if let Some(b) = ch.bone_mut(1) {
            b.set_rotation_clamped(r1);
        }
        if let Some(b) = ch.bone_mut(2) {
            b.set_rotation_clamped(r2);
        }
        if let Some(b) = ch.bone_mut(3) {
            b.set_rotation_clamped(r3);
        }
        if let Some(b) = ch.bone_mut(4) {
            b.set_rotation_clamped(r4);
        }
        ch.root_position = Vec2f::new(ch.rest_root_position.x + ox, ch.rest_root_position.y + oy);
        clip.upsert_keyframe(Keyframe::capture(&ch, t, Easing::Smooth));
    }

    let mut clips = BTreeMap::new();
    clips.insert(1, clip);
    let project = ProjectFile::new_multi(scene, clips, 1, 12.0);
    let proj_path = out_dir.join("robu.cartoon.json");
    save_project(&proj_path, &project)?;
    Ok(proj_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::validate_scene_assets;

    #[test]
    fn generate_robu_fixture_creates_valid_portable_mesh_project() {
        let dir = std::env::temp_dir().join("cm_robu_fixture_unit_test");
        let _ = fs::remove_dir_all(&dir);
        let proj_path = generate_robu_fixture(&dir).expect("generate robu fixture");
        assert!(proj_path.is_file());
        assert!(dir.join("assets/robu_head.png").is_file());
        assert!(dir.join("assets/robu_torso.png").is_file());
        assert!(dir.join("assets/robu_arm.png").is_file());

        let loaded = crate::project::load_project(&proj_path).expect("load generated robu");
        let report = validate_scene_assets(&loaded.scene, &loaded.resolve_clips(), Some(&dir));
        assert!(!report.has_blocking_errors(), "{}", report.summary());
        assert!(loaded.scene.characters[0].validate_rig().is_empty());
        assert!(loaded.scene.sprites[2].mesh.is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
