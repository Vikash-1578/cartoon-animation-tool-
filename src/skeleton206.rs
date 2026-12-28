use std::f32::consts::PI;

use crate::model::{Bone, Transform2D, Vec2f};

/// Returns true for anatomical detail sub-bones (IDs `24..=206`).
/// Primary animated bones are IDs `1..=23`; user-added custom bones start at `207+`.
pub fn is_detail_bone(bone_id: u32) -> bool {
    (24..=206).contains(&bone_id)
}

/// Builds the 183 additional anatomical human bones (IDs `24..=206`) attached to the
/// 23 primary rig bones (IDs `1..=23`), giving an exact textbook **206-bone adult human skeleton**.
///
/// Coordinate convention matches `build_character`:
/// - On Hip (id=1), Torso (id=2), Head (id=3): local `+X` is UP, `-X` is DOWN, `-Y` is LEFT, `+Y` is RIGHT.
/// - All additional bones have empty `attachments` so built-in cartoon art renders identically
///   while providing a full 206-bone armature for custom rigs and 2D mesh skinning.
pub fn build_anatomical_detail_bones() -> Vec<Bone> {
    let mut bones = Vec::with_capacity(183);
    let mut next_id = 24u32;

    let mut push_bone =
        |name: String, parent: u32, pos: Vec2f, rot: f32, length: f32, limit: f32| -> u32 {
            let id = next_id;
            next_id += 1;
            bones.push(Bone {
                id,
                name,
                parent: Some(parent),
                local: Transform2D {
                    position: pos,
                    rotation: rot,
                    scale: Vec2f::ONE,
                },
                length,
                rest_position: pos,
                rest_rotation: rot,
                min_rotation: rot - limit,
                max_rotation: rot + limit,
                pin_position: true,
                attachments: Vec::new(),
            });
            id
        };

    // --- 1. Pelvis & Coccyx (3 bones) — Hip id=1 represents Sacrum ---
    push_bone("Coccyx".into(), 1, Vec2f::new(-10.0, 0.0), PI, 8.0, 0.45);
    push_bone(
        "Pelvis (Os Coxae) L".into(),
        1,
        Vec2f::new(4.0, -18.0),
        -1.2,
        16.0,
        0.35,
    );
    push_bone(
        "Pelvis (Os Coxae) R".into(),
        1,
        Vec2f::new(4.0, 18.0),
        1.2,
        16.0,
        0.35,
    );

    // --- 2. Vertebral Column (23 bones) — Torso id=2 represents T12 ---
    // Lumbar L5..L1 (5 bones)
    let mut prev_spine = 2u32;
    for (i, label) in ["L5", "L4", "L3", "L2", "L1"].into_iter().enumerate() {
        let pos = if i == 0 {
            Vec2f::new(6.0, 0.0)
        } else {
            Vec2f::new(5.0, 0.0)
        };
        prev_spine = push_bone(format!("Vertebra {label}"), prev_spine, pos, 0.0, 5.0, 0.25);
    }

    // Thoracic T11..T1 (11 bones)
    let mut thoracic_ids = vec![(12u32, 2u32)]; // T12 mapped to Torso (id=2)
    for t in (1..=11u32).rev() {
        let vid = push_bone(
            format!("Vertebra T{t}"),
            prev_spine,
            Vec2f::new(5.0, 0.0),
            0.0,
            5.0,
            0.2,
        );
        thoracic_ids.push((t, vid));
        prev_spine = vid;
    }

    // Cervical C7..C1 (7 bones)
    let mut c3_id = prev_spine;
    for c in (1..=7u32).rev() {
        let name = match c {
            2 => "Vertebra C2 (Axis)".to_string(),
            1 => "Vertebra C1 (Atlas)".to_string(),
            _ => format!("Vertebra C{c}"),
        };
        let vid = push_bone(name, prev_spine, Vec2f::new(3.6, 0.0), 0.0, 3.6, 0.3);
        if c == 3 {
            c3_id = vid;
        }
        prev_spine = vid;
    }

    // --- 3. Thoracic Cage: Sternum + 24 Ribs (25 bones) ---
    let sternum_id = push_bone("Sternum".into(), 2, Vec2f::new(58.0, 0.0), 0.0, 28.0, 0.15);
    for (t_num, vid) in thoracic_ids {
        let span = 22.0 + (1.0 - ((t_num as f32 - 6.5).abs() / 6.5)).max(0.0) * 10.0;
        let angle = if t_num <= 10 { -1.38 } else { -1.65 };
        push_bone(
            format!("Rib {t_num} L"),
            vid,
            Vec2f::new(2.0, -4.0),
            angle,
            span,
            0.15,
        );
        push_bone(
            format!("Rib {t_num} R"),
            vid,
            Vec2f::new(2.0, 4.0),
            -angle,
            span,
            0.15,
        );
    }

    // --- 4. Skull, Face, Hyoid & Ear Ossicles (28 bones) — Head id=3 represents Frontal ---
    // Cranium (7 more)
    push_bone(
        "Parietal L".into(),
        3,
        Vec2f::new(66.0, -18.0),
        -0.8,
        22.0,
        0.1,
    );
    push_bone(
        "Parietal R".into(),
        3,
        Vec2f::new(66.0, 18.0),
        0.8,
        22.0,
        0.1,
    );
    let temp_l = push_bone(
        "Temporal L".into(),
        3,
        Vec2f::new(44.0, -28.0),
        -1.5,
        16.0,
        0.1,
    );
    let temp_r = push_bone(
        "Temporal R".into(),
        3,
        Vec2f::new(44.0, 28.0),
        1.5,
        16.0,
        0.1,
    );
    push_bone("Occipital".into(), 3, Vec2f::new(30.0, 0.0), PI, 18.0, 0.1);
    push_bone("Sphenoid".into(), 3, Vec2f::new(46.0, 0.0), 0.0, 10.0, 0.1);
    push_bone("Ethmoid".into(), 3, Vec2f::new(50.0, 0.0), 0.0, 8.0, 0.1);

    // Facial bones (14)
    push_bone("Nasal L".into(), 3, Vec2f::new(46.0, -4.0), -0.2, 7.0, 0.1);
    push_bone("Nasal R".into(), 3, Vec2f::new(46.0, 4.0), 0.2, 7.0, 0.1);
    push_bone(
        "Maxilla L".into(),
        3,
        Vec2f::new(34.0, -10.0),
        -0.5,
        12.0,
        0.1,
    );
    push_bone(
        "Maxilla R".into(),
        3,
        Vec2f::new(34.0, 10.0),
        0.5,
        12.0,
        0.1,
    );
    push_bone(
        "Zygomatic L".into(),
        3,
        Vec2f::new(40.0, -20.0),
        -1.0,
        10.0,
        0.1,
    );
    push_bone(
        "Zygomatic R".into(),
        3,
        Vec2f::new(40.0, 20.0),
        1.0,
        10.0,
        0.1,
    );
    push_bone(
        "Lacrimal L".into(),
        3,
        Vec2f::new(48.0, -9.0),
        -0.4,
        5.0,
        0.1,
    );
    push_bone("Lacrimal R".into(), 3, Vec2f::new(48.0, 9.0), 0.4, 5.0, 0.1);
    push_bone(
        "Palatine L".into(),
        3,
        Vec2f::new(31.0, -6.0),
        -0.5,
        6.0,
        0.1,
    );
    push_bone("Palatine R".into(), 3, Vec2f::new(31.0, 6.0), 0.5, 6.0, 0.1);
    push_bone(
        "Inferior Nasal Concha L".into(),
        3,
        Vec2f::new(38.0, -4.0),
        -0.3,
        5.0,
        0.1,
    );
    push_bone(
        "Inferior Nasal Concha R".into(),
        3,
        Vec2f::new(38.0, 4.0),
        0.3,
        5.0,
        0.1,
    );
    push_bone("Vomer".into(), 3, Vec2f::new(38.0, 0.0), 0.0, 7.0, 0.1);
    push_bone("Mandible".into(), 3, Vec2f::new(22.0, 0.0), PI, 16.0, 0.65);

    // Hyoid (1)
    push_bone("Hyoid".into(), c3_id, Vec2f::new(2.0, 0.0), 0.0, 8.0, 0.25);

    // Auditory ossicles (6)
    let malleus_l = push_bone(
        "Malleus L".into(),
        temp_l,
        Vec2f::new(4.0, 0.0),
        0.0,
        3.0,
        0.15,
    );
    let incus_l = push_bone(
        "Incus L".into(),
        malleus_l,
        Vec2f::new(3.0, 0.0),
        0.2,
        3.0,
        0.15,
    );
    push_bone(
        "Stapes L".into(),
        incus_l,
        Vec2f::new(3.0, 0.0),
        -0.2,
        2.5,
        0.15,
    );

    let malleus_r = push_bone(
        "Malleus R".into(),
        temp_r,
        Vec2f::new(4.0, 0.0),
        0.0,
        3.0,
        0.15,
    );
    let incus_r = push_bone(
        "Incus R".into(),
        malleus_r,
        Vec2f::new(3.0, 0.0),
        -0.2,
        3.0,
        0.15,
    );
    push_bone(
        "Stapes R".into(),
        incus_r,
        Vec2f::new(3.0, 0.0),
        0.2,
        2.5,
        0.15,
    );

    // --- 5. Shoulder Girdle (4 bones) ---
    let clav_l = push_bone(
        "Clavicle L".into(),
        sternum_id,
        Vec2f::new(22.0, -4.0),
        -1.45,
        28.0,
        0.35,
    );
    push_bone(
        "Scapula L".into(),
        clav_l,
        Vec2f::new(26.0, 0.0),
        -1.2,
        20.0,
        0.35,
    );
    let clav_r = push_bone(
        "Clavicle R".into(),
        sternum_id,
        Vec2f::new(22.0, 4.0),
        1.45,
        28.0,
        0.35,
    );
    push_bone(
        "Scapula R".into(),
        clav_r,
        Vec2f::new(26.0, 0.0),
        1.2,
        20.0,
        0.35,
    );

    // --- 6. Forearm Ulnae (2 bones) — Radius is Forearm L (5) / R (7) ---
    push_bone("Ulna L".into(), 4, Vec2f::new(58.0, -3.5), 0.15, 50.0, 2.4);
    push_bone("Ulna R".into(), 6, Vec2f::new(58.0, 3.5), -0.15, 50.0, 2.4);

    // --- 7. Hands Extra Bones: 21 per hand × 2 = 42 bones ---
    // Capitate is Hand L (12) / Hand R (18); distal phalanges are 13..=17 L and 19..=23 R.
    for (side, hand_id, thumb_sign) in [("L", 12u32, 1.0_f32), ("R", 18u32, -1.0_f32)] {
        // 7 additional carpals
        for (idx, cname) in [
            "Scaphoid",
            "Lunate",
            "Triquetrum",
            "Pisiform",
            "Trapezium",
            "Trapezoid",
            "Hamate",
        ]
        .into_iter()
        .enumerate()
        {
            let y = thumb_sign * ((idx as f32 - 3.0) * 2.4);
            let x = if idx < 4 { 2.0 } else { 6.0 };
            push_bone(
                format!("{cname} {side}"),
                hand_id,
                Vec2f::new(x, y),
                0.0,
                4.5,
                0.4,
            );
        }

        // 5 metacarpals
        let finger_specs: [(&str, f32, f32, f32, bool); 5] = [
            ("Thumb", 9.0, 9.5, 0.88, true),
            ("Index", 17.5, 7.5, 0.24, false),
            ("Middle", 18.5, 2.5, 0.05, false),
            ("Ring", 18.0, -2.6, -0.10, false),
            ("Pinky", 16.0, -7.4, -0.28, false),
        ];
        for (idx, (fname, ax, ay, rot, is_thumb)) in finger_specs.into_iter().enumerate() {
            let meta_id = push_bone(
                format!("Metacarpal {} ({fname}) {side}", idx + 1),
                hand_id,
                Vec2f::new(6.0, thumb_sign * ay * 0.65),
                thumb_sign * rot * 0.3,
                (ax - 6.0).max(4.0),
                0.35,
            );
            // 9 additional phalanges per hand (Thumb: +1, others: +2)
            let prox_id = push_bone(
                format!("{fname} Proximal Phalanx {side}"),
                meta_id,
                Vec2f::new((ax - 6.0).max(4.0), 0.0),
                thumb_sign * rot * 0.35,
                5.0,
                1.2,
            );
            if !is_thumb {
                push_bone(
                    format!("{fname} Middle Phalanx {side}"),
                    prox_id,
                    Vec2f::new(5.0, 0.0),
                    0.0,
                    4.5,
                    1.2,
                );
            }
        }
    }

    // --- 8. Patellae & Fibulae (4 bones) ---
    push_bone("Patella L".into(), 8, Vec2f::new(64.0, -6.0), 0.0, 7.0, 0.3);
    push_bone(
        "Fibula L".into(),
        8,
        Vec2f::new(66.0, -4.5),
        0.0,
        60.0,
        2.25,
    );
    push_bone("Patella R".into(), 10, Vec2f::new(64.0, 6.0), 0.0, 7.0, 0.3);
    push_bone(
        "Fibula R".into(),
        10,
        Vec2f::new(66.0, 4.5),
        0.0,
        60.0,
        2.25,
    );

    // --- 9. Feet: 26 per foot × 2 = 52 bones ---
    for (side, shin_id, y_sign) in [("L", 9u32, -1.0_f32), ("R", 11u32, 1.0_f32)] {
        // 7 tarsals
        let talus_id = push_bone(
            format!("Talus {side}"),
            shin_id,
            Vec2f::new(60.0, 0.0),
            y_sign * 1.4,
            8.0,
            0.7,
        );
        push_bone(
            format!("Calcaneus {side}"),
            talus_id,
            Vec2f::new(-6.0, -y_sign * 4.0),
            PI,
            10.0,
            0.3,
        );
        let nav_id = push_bone(
            format!("Navicular {side}"),
            talus_id,
            Vec2f::new(6.0, 0.0),
            0.0,
            6.0,
            0.3,
        );
        let med_c = push_bone(
            format!("Medial Cuneiform {side}"),
            nav_id,
            Vec2f::new(5.0, -y_sign * 3.0),
            0.0,
            5.0,
            0.25,
        );
        let mid_c = push_bone(
            format!("Intermediate Cuneiform {side}"),
            nav_id,
            Vec2f::new(5.0, -y_sign * 1.0),
            0.0,
            5.0,
            0.25,
        );
        let lat_c = push_bone(
            format!("Lateral Cuneiform {side}"),
            nav_id,
            Vec2f::new(5.0, y_sign * 1.5),
            0.0,
            5.0,
            0.25,
        );
        let cuboid = push_bone(
            format!("Cuboid {side}"),
            talus_id,
            Vec2f::new(6.0, y_sign * 4.0),
            0.0,
            6.0,
            0.25,
        );

        // 5 metatarsals + 14 phalanges
        let toe_parents = [
            (1, "Big Toe", med_c, true),
            (2, "Toe 2", mid_c, false),
            (3, "Toe 3", lat_c, false),
            (4, "Toe 4", cuboid, false),
            (5, "Toe 5", cuboid, false),
        ];
        for (idx, tlabel, parent_id, is_big) in toe_parents {
            let meta_id = push_bone(
                format!("Metatarsal {idx} ({tlabel}) {side}"),
                parent_id,
                Vec2f::new(5.0, if idx == 5 { y_sign * 2.0 } else { 0.0 }),
                0.0,
                9.0,
                0.35,
            );
            let prox = push_bone(
                format!("{tlabel} Proximal Phalanx {side}"),
                meta_id,
                Vec2f::new(9.0, 0.0),
                0.0,
                4.0,
                0.9,
            );
            if is_big {
                push_bone(
                    format!("{tlabel} Distal Phalanx {side}"),
                    prox,
                    Vec2f::new(4.0, 0.0),
                    0.0,
                    3.5,
                    0.9,
                );
            } else {
                let mid = push_bone(
                    format!("{tlabel} Middle Phalanx {side}"),
                    prox,
                    Vec2f::new(4.0, 0.0),
                    0.0,
                    3.2,
                    0.9,
                );
                push_bone(
                    format!("{tlabel} Distal Phalanx {side}"),
                    mid,
                    Vec2f::new(3.2, 0.0),
                    0.0,
                    2.8,
                    0.9,
                );
            }
        }
    }

    debug_assert_eq!(
        bones.len(),
        183,
        "Expected exactly 183 anatomical detail bones (23 + 183 = 206)"
    );
    bones
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;
    use crate::model::demo_scene;
    use crate::rig::solve_fk;

    #[test]
    fn preset_character_has_exactly_206_unique_valid_bones() {
        let ch = demo_scene().characters.remove(0);
        assert_eq!(ch.bones.len(), 206, "Expected full 206-bone human skeleton");

        let mut ids = HashSet::new();
        for b in &ch.bones {
            assert!(ids.insert(b.id), "Duplicate bone id {} ({})", b.id, b.name);
            assert!(b.local.position.x.is_finite() && b.local.position.y.is_finite());
            assert!(b.local.rotation.is_finite());
            assert!(b.rest_position.x.is_finite() && b.rest_position.y.is_finite());
            assert!(b.rest_rotation.is_finite());
        }

        // Verify IDs 1..=206 contiguous and exact parent integrity (no cycles, no dangling parents)
        let parent_map: HashMap<u32, Option<u32>> =
            ch.bones.iter().map(|b| (b.id, b.parent)).collect();
        for id in 1..=206u32 {
            assert!(parent_map.contains_key(&id), "Missing bone id {id}");
        }
        for b in &ch.bones {
            let mut visited = HashSet::new();
            let mut cur = Some(b.id);
            while let Some(cid) = cur {
                assert!(visited.insert(cid), "Cycle detected at bone {cid}");
                cur = *parent_map.get(&cid).expect("Dangling parent bone id");
            }
        }

        // Check primary bones 1..=23 preserved and detail bones classified cleanly
        for id in 1..=23u32 {
            assert!(!is_detail_bone(id));
        }
        for id in 24..=206u32 {
            assert!(is_detail_bone(id));
        }
        assert!(!is_detail_bone(207));
    }

    #[test]
    fn skeleton_206_solves_fk_cleanly_and_resets_symmetrically() {
        let mut ch = demo_scene().characters.remove(0);
        ch.reset_pose();
        let world = solve_fk(&ch);
        assert_eq!(world.len(), 206);
        for (&id, wt) in &world {
            assert!(
                wt.position.x.is_finite() && wt.position.y.is_finite() && wt.rotation.is_finite(),
                "Non-finite FK transform on bone {id}"
            );
        }

        // Head and torso remain upright and feet symmetric
        assert!((world[&2].rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
        assert!((world[&3].rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
        let foot_l = world[&9].tip(ch.bone(9).unwrap().length);
        let foot_r = world[&11].tip(ch.bone(11).unwrap().length);
        assert!((foot_l.y - foot_r.y).abs() < 0.5);
        assert!((foot_l.x + foot_r.x).abs() < 0.5);
        assert!(
            ch.validate_rig().is_empty(),
            "206-bone rig failed validation: {:?}",
            ch.validate_rig()
        );
    }

    #[test]
    fn validate_rig_detects_duplicates_cycles_missing_parents_and_nans() {
        let mut ch = demo_scene().characters.remove(0);
        // Duplicate bone ID
        let dup = ch.bones[1].clone();
        ch.bones.push(dup);
        assert!(ch.validate_rig().iter().any(|m| m.contains("Duplicate")));

        // Missing parent + non-finite coord + invalid length
        let mut ch2 = demo_scene().characters.remove(0);
        ch2.bones[2].parent = Some(9999);
        ch2.bones[2].length = -5.0;
        ch2.bones[2].local.rotation = f32::NAN;
        let errs = ch2.validate_rig();
        assert!(errs.iter().any(|m| m.contains("missing parent")));
        assert!(errs.iter().any(|m| m.contains("invalid length")));
        assert!(errs.iter().any(|m| m.contains("non-finite")));

        // Circular parenting
        let mut ch3 = demo_scene().characters.remove(0);
        ch3.bones[0].parent = Some(2);
        assert!(ch3.validate_rig().iter().any(|m| m.contains("Circular")));
    }
}
