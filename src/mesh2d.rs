use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::model::{Character, SpriteLayer, Transform2D, Vec2f};
use crate::rig::WorldTransform;

/// Single bone influence weight on a deformable 2D mesh vertex.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct BoneWeight {
    pub bone_id: u32,
    pub weight: f32,
}

/// Vertex in a deformable 2D sprite mesh.
/// `rest_local` is in normalized sprite space `[-0.5..0.5]`, `uv` is in `[0.0..1.0]`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MeshVertex {
    pub rest_local: Vec2f,
    pub uv: Vec2f,
    #[serde(default)]
    pub weights: Vec<BoneWeight>,
}

/// Moho/Spine-style 2D triangle mesh with Linear Blend Skinning (LBS) weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpriteMesh {
    pub cols: u32,
    pub rows: u32,
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<[u32; 3]>,
    pub bind_character_id: u32,
    #[serde(default)]
    pub bind_bone_transforms: BTreeMap<u32, Transform2D>,
}

impl SpriteMesh {
    /// Generates a regular `cols x rows` quad grid (clamped to `2..=24` per axis)
    /// with 2 triangles per cell, `rest_local` in `[-0.5..0.5]`, and `uv` in `[0.0..1.0]`.
    pub fn generate_grid(cols: u32, rows: u32) -> Self {
        let cols = cols.clamp(2, 24);
        let rows = rows.clamp(2, 24);

        let vw = cols + 1;
        let vh = rows + 1;
        let mut vertices = Vec::with_capacity((vw * vh) as usize);

        for r in 0..vh {
            let v = r as f32 / rows as f32;
            let ry = v - 0.5;
            for c in 0..vw {
                let u = c as f32 / cols as f32;
                let rx = u - 0.5;
                vertices.push(MeshVertex {
                    rest_local: Vec2f::new(rx, ry),
                    uv: Vec2f::new(u, v),
                    weights: Vec::new(),
                });
            }
        }

        let mut indices = Vec::with_capacity((cols * rows * 2) as usize);
        for r in 0..rows {
            for c in 0..cols {
                let i0 = r * vw + c;
                let i1 = i0 + 1;
                let i2 = i0 + vw + 1;
                let i3 = i0 + vw;
                indices.push([i0, i1, i2]);
                indices.push([i0, i2, i3]);
            }
        }

        Self {
            cols,
            rows,
            vertices,
            indices,
            bind_character_id: 0,
            bind_bone_transforms: BTreeMap::new(),
        }
    }

    /// Removes weights referencing a deleted bone and renormalizes remaining influences.
    pub fn prune_deleted_bone(&mut self, bone_id: u32) {
        self.bind_bone_transforms.remove(&bone_id);
        for v in &mut self.vertices {
            let prev_len = v.weights.len();
            v.weights
                .retain(|w| w.bone_id != bone_id && w.weight.is_finite() && w.weight > 0.0);
            if v.weights.len() != prev_len {
                normalize_weights(&mut v.weights);
            }
        }
    }
}

/// Solves Forward Kinematics at the character's rest pose in unscaled, unflipped local space.
/// Zero `Character` cloning — deterministic bind-pose transforms for skinning.
pub fn solve_rest_fk_local(character: &Character) -> HashMap<u32, WorldTransform> {
    let by_id: HashMap<u32, &_> = character.bones.iter().map(|b| (b.id, b)).collect();
    let mut solved: HashMap<u32, WorldTransform> = HashMap::with_capacity(character.bones.len());
    let mut visiting = std::collections::HashSet::new();

    let root = WorldTransform {
        position: Vec2f::ZERO,
        rotation: 0.0,
        scale: Vec2f::ONE,
        flip_x: false,
        origin_x: 0.0,
    };

    fn solve_one(
        id: u32,
        root: WorldTransform,
        by_id: &HashMap<u32, &crate::model::Bone>,
        solved: &mut HashMap<u32, WorldTransform>,
        visiting: &mut std::collections::HashSet<u32>,
    ) -> WorldTransform {
        if let Some(wt) = solved.get(&id) {
            return *wt;
        }
        if !visiting.insert(id) {
            return root;
        }
        let Some(bone) = by_id.get(&id) else {
            visiting.remove(&id);
            return root;
        };
        let parent_wt = match bone.parent {
            Some(pid) => solve_one(pid, root, by_id, solved, visiting),
            None => root,
        };
        let rot = bone
            .rest_rotation
            .clamp(bone.min_rotation, bone.max_rotation);
        let wt = parent_wt.combine(bone.rest_position, rot, Vec2f::ONE);
        visiting.remove(&id);
        solved.insert(id, wt);
        wt
    }

    for bone in &character.bones {
        solve_one(bone.id, root, &by_id, &mut solved, &mut visiting);
    }

    solved
}

/// Converts a normalized mesh vertex (`rest_local` in `[-0.5..0.5]`) into sprite-attachment space
/// (pixel-scaled by `sprite_size * sprite.scale`, flipped and rotated by `sprite`).
fn vertex_to_sprite_parent_local(
    rest_local: Vec2f,
    sprite: &SpriteLayer,
    sprite_size: (f32, f32),
) -> Vec2f {
    let lx = rest_local.x * sprite_size.0 * sprite.scale;
    let ly = rest_local.y * sprite_size.1 * sprite.scale;
    let px = if sprite.flip_x { -lx } else { lx };
    let (s, c) = sprite.rotation.sin_cos();
    Vec2f::new(
        sprite.offset.x + px * c - ly * s,
        sprite.offset.y + px * s + ly * c,
    )
}

/// Converts a normalized mesh vertex into unflipped, unscaled character FK rest space.
fn vertex_to_char_fk_rest(
    rest_local: Vec2f,
    sprite: &SpriteLayer,
    sprite_size: (f32, f32),
    character: &Character,
    rest_local_fk: &HashMap<u32, WorldTransform>,
) -> Vec2f {
    let parent_local = vertex_to_sprite_parent_local(rest_local, sprite, sprite_size);
    if let Some(bid) = sprite.bone_id {
        if let Some(wt) = rest_local_fk.get(&bid) {
            return wt.transform_point(parent_local);
        }
    }
    let s = character.scale.max(0.1);
    let x_unflipped = if character.flip_x {
        2.0 * character.rest_root_position.x - parent_local.x
    } else {
        parent_local.x
    };
    Vec2f::new(
        (x_unflipped - character.rest_root_position.x) / s,
        (parent_local.y - character.rest_root_position.y) / s,
    )
}

/// Inverse transform for an unflipped `WorldTransform` (from `solve_rest_fk_local`).
fn inverse_transform_local(wt: &WorldTransform, p: Vec2f) -> Vec2f {
    let dx = p.x - wt.position.x;
    let dy = p.y - wt.position.y;
    let (sin, cos) = wt.rotation.sin_cos();
    let rx = dx * cos + dy * sin;
    let ry = -dx * sin + dy * cos;
    let sx = if wt.scale.x.abs() > 1e-5 {
        wt.scale.x
    } else {
        1.0
    };
    let sy = if wt.scale.y.abs() > 1e-5 {
        wt.scale.y
    } else {
        1.0
    };
    Vec2f::new(rx / sx, ry / sy)
}

fn dist_point_to_segment(p: Vec2f, a: Vec2f, b: Vec2f) -> f32 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len_sq = abx * abx + aby * aby;
    if len_sq < 1e-6 {
        return ((p.x - a.x).powi(2) + (p.y - a.y).powi(2)).sqrt();
    }
    let t = (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = a.x + abx * t;
    let cy = a.y + aby * t;
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}

fn normalize_weights(weights: &mut [BoneWeight]) {
    let sum: f32 = weights.iter().map(|w| w.weight).sum();
    if sum > 1e-6 && sum.is_finite() {
        let inv = 1.0 / sum;
        for w in weights.iter_mut() {
            w.weight *= inv;
        }
    }
}

/// Automatically computes smooth bone skinning weights (up to 4 nearest bones per vertex,
/// normalized to sum to `1.0`) using unscaled, unflipped rest-pose FK coordinates.
pub fn auto_bind_weights(
    mesh: &mut SpriteMesh,
    sprite: &SpriteLayer,
    sprite_size: (f32, f32),
    character: &Character,
    bone_ids: &[u32],
    falloff: f32,
) {
    let rest_fk = solve_rest_fk_local(character);
    mesh.bind_character_id = character.id;
    mesh.bind_bone_transforms.clear();

    // Select candidate bones (use all character bones when `bone_ids` is empty)
    let candidates: Vec<(u32, Vec2f, Vec2f)> = character
        .bones
        .iter()
        .filter(|b| bone_ids.is_empty() || bone_ids.contains(&b.id))
        .filter_map(|b| {
            let wt = rest_fk.get(&b.id)?;
            mesh.bind_bone_transforms.insert(
                b.id,
                Transform2D {
                    position: b.rest_position,
                    rotation: b.rest_rotation,
                    scale: Vec2f::ONE,
                },
            );
            Some((
                b.id,
                wt.transform_point(Vec2f::ZERO),
                wt.tip(b.length.max(0.001)),
            ))
        })
        .collect();

    if candidates.is_empty() {
        for v in &mut mesh.vertices {
            v.weights.clear();
        }
        return;
    }

    let radius = falloff.max(1.0);
    let inv_r2 = 1.0 / (radius * radius);
    let eps = 0.01_f32;

    for v in &mut mesh.vertices {
        let v_pos = vertex_to_char_fk_rest(v.rest_local, sprite, sprite_size, character, &rest_fk);
        let mut influences: Vec<BoneWeight> = candidates
            .iter()
            .map(|&(bone_id, a, b)| {
                let d = dist_point_to_segment(v_pos, a, b);
                let w = 1.0 / (d * d * inv_r2 + eps);
                BoneWeight { bone_id, weight: w }
            })
            .collect();

        influences.sort_by(|a, b| {
            b.weight
                .partial_cmp(&a.weight)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        influences.truncate(4);
        normalize_weights(&mut influences);
        v.weights = influences;
    }
}

/// Deforms all mesh vertices into world space using Linear Blend Skinning (LBS).
/// Properly respects `character.scale` and `character.flip_x`, and degrades gracefully
/// (renormalizing remaining weights or falling back to rest pose) if any bound bone was deleted.
pub fn deform_mesh_world(
    mesh: &SpriteMesh,
    sprite: &SpriteLayer,
    sprite_size: (f32, f32),
    character: &Character,
    current_world: &HashMap<u32, WorldTransform>,
    rest_local_fk: &HashMap<u32, WorldTransform>,
) -> Vec<Vec2f> {
    let char_scale = character.scale.max(0.1);
    let mut out = Vec::with_capacity(mesh.vertices.len());

    for v in &mesh.vertices {
        let rest_char_pos =
            vertex_to_char_fk_rest(v.rest_local, sprite, sprite_size, character, rest_local_fk);

        let mut acc_x = 0.0_f32;
        let mut acc_y = 0.0_f32;
        let mut weight_sum = 0.0_f32;

        for bw in &v.weights {
            if !bw.weight.is_finite() || bw.weight <= 0.0 {
                continue;
            }
            let (Some(rest_wt), Some(curr_wt)) = (
                rest_local_fk.get(&bw.bone_id),
                current_world.get(&bw.bone_id),
            ) else {
                continue;
            };
            let local_in_bone = inverse_transform_local(rest_wt, rest_char_pos);
            let deformed = curr_wt.transform_point(local_in_bone);
            acc_x += deformed.x * bw.weight;
            acc_y += deformed.y * bw.weight;
            weight_sum += bw.weight;
        }

        if weight_sum > 1e-6 {
            let inv = 1.0 / weight_sum;
            out.push(Vec2f::new(acc_x * inv, acc_y * inv));
        } else {
            // Safe fallback if all bound bones were deleted or weights are empty
            let fallback = if let Some(bid) = sprite.bone_id {
                if let Some(wt) = current_world.get(&bid) {
                    wt.transform_point(vertex_to_sprite_parent_local(
                        v.rest_local,
                        sprite,
                        sprite_size,
                    ))
                } else {
                    rest_char_to_world(character, char_scale, rest_char_pos)
                }
            } else {
                rest_char_to_world(character, char_scale, rest_char_pos)
            };
            out.push(fallback);
        }
    }

    out
}

fn rest_char_to_world(character: &Character, scale: f32, rest_char_pos: Vec2f) -> Vec2f {
    let wx = character.root_position.x + rest_char_pos.x * scale;
    let wy = character.root_position.y + rest_char_pos.y * scale;
    if character.flip_x {
        Vec2f::new(2.0 * character.root_position.x - wx, wy)
    } else {
        Vec2f::new(wx, wy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{blank_scene, Bone};
    use crate::rig::solve_fk;

    fn make_two_bone_arm_character() -> Character {
        let mut ch = blank_scene().characters.remove(0);
        ch.root_position = Vec2f::ZERO;
        ch.rest_root_position = Vec2f::ZERO;
        ch.scale = 1.0;
        ch.flip_x = false;
        ch.bones = vec![
            Bone {
                id: 1,
                name: "UpperArm".into(),
                parent: None,
                local: Transform2D {
                    position: Vec2f::ZERO,
                    rotation: 0.0,
                    scale: Vec2f::ONE,
                },
                length: 100.0,
                rest_position: Vec2f::ZERO,
                rest_rotation: 0.0,
                min_rotation: -std::f32::consts::PI,
                max_rotation: std::f32::consts::PI,
                pin_position: false,
                attachments: vec![],
            },
            Bone {
                id: 2,
                name: "Forearm".into(),
                parent: Some(1),
                local: Transform2D {
                    position: Vec2f::new(100.0, 0.0),
                    rotation: 0.0,
                    scale: Vec2f::ONE,
                },
                length: 100.0,
                rest_position: Vec2f::new(100.0, 0.0),
                rest_rotation: 0.0,
                min_rotation: -std::f32::consts::PI,
                max_rotation: std::f32::consts::PI,
                pin_position: true,
                attachments: vec![],
            },
        ];
        ch
    }

    fn make_arm_sprite() -> SpriteLayer {
        SpriteLayer {
            id: 1,
            name: "ArmSprite".into(),
            path: "arm.png".into(),
            bone_id: Some(1),
            character_id: Some(1),
            offset: Vec2f::new(100.0, 0.0), // spans X in [0..200] across both bones
            rotation: 0.0,
            scale: 1.0,
            flip_x: false,
            opacity: 1.0,
            visible: true,
            z_order: 0,
            mesh: None,
        }
    }

    #[test]
    fn grid_generation_counts_and_uv_bounds() {
        let mesh = SpriteMesh::generate_grid(4, 3);
        assert_eq!(mesh.cols, 4);
        assert_eq!(mesh.rows, 3);
        assert_eq!(mesh.vertices.len(), 5 * 4);
        assert_eq!(mesh.indices.len(), 4 * 3 * 2);

        for v in &mesh.vertices {
            assert!((0.0..=1.0).contains(&v.uv.x));
            assert!((0.0..=1.0).contains(&v.uv.y));
            assert!((-0.5..=0.5).contains(&v.rest_local.x));
            assert!((-0.5..=0.5).contains(&v.rest_local.y));
        }

        // Clamping bounds check
        let tiny = SpriteMesh::generate_grid(0, 1);
        assert_eq!(tiny.cols, 2);
        assert_eq!(tiny.rows, 2);
        let huge = SpriteMesh::generate_grid(100, 99);
        assert_eq!(huge.cols, 24);
        assert_eq!(huge.rows, 24);
    }

    #[test]
    fn auto_bind_weights_normalized_and_favor_nearer_bone() {
        let ch = make_two_bone_arm_character();
        let sprite = make_arm_sprite();
        let size = (200.0, 40.0);

        let mut mesh = SpriteMesh::generate_grid(4, 2);
        auto_bind_weights(&mut mesh, &sprite, size, &ch, &[1, 2], 30.0);

        assert_eq!(mesh.bind_character_id, ch.id);
        assert_eq!(mesh.bind_bone_transforms.len(), 2);

        for v in &mesh.vertices {
            assert!(!v.weights.is_empty() && v.weights.len() <= 4);
            let sum: f32 = v.weights.iter().map(|w| w.weight).sum();
            assert!(
                (sum - 1.0).abs() < 1e-4,
                "Weights must sum to 1.0, got {sum}"
            );
        }

        // Left-most vertex (x=0) must be dominated by UpperArm (bone 1)
        let left_v = mesh
            .vertices
            .iter()
            .find(|v| (v.uv.x - 0.0).abs() < 1e-5)
            .unwrap();
        let w1_left = left_v
            .weights
            .iter()
            .find(|w| w.bone_id == 1)
            .map(|w| w.weight)
            .unwrap_or(0.0);
        let w2_left = left_v
            .weights
            .iter()
            .find(|w| w.bone_id == 2)
            .map(|w| w.weight)
            .unwrap_or(0.0);
        assert!(
            w1_left > w2_left,
            "Left vertex should favor bone 1 ({w1_left} vs {w2_left})"
        );

        // Right-most vertex (x=200) must be dominated by Forearm (bone 2)
        let right_v = mesh
            .vertices
            .iter()
            .find(|v| (v.uv.x - 1.0).abs() < 1e-5)
            .unwrap();
        let w1_right = right_v
            .weights
            .iter()
            .find(|w| w.bone_id == 1)
            .map(|w| w.weight)
            .unwrap_or(0.0);
        let w2_right = right_v
            .weights
            .iter()
            .find(|w| w.bone_id == 2)
            .map(|w| w.weight)
            .unwrap_or(0.0);
        assert!(
            w2_right > w1_right,
            "Right vertex should favor bone 2 ({w2_right} vs {w1_right})"
        );
    }

    #[test]
    fn deform_mesh_matches_rest_pose_and_bends_smoothly() {
        let mut ch = make_two_bone_arm_character();
        let sprite = make_arm_sprite();
        let size = (200.0, 40.0);

        let mut mesh = SpriteMesh::generate_grid(4, 2);
        auto_bind_weights(&mut mesh, &sprite, size, &ch, &[1, 2], 30.0);

        let rest_fk = solve_rest_fk_local(&ch);
        let curr_rest = solve_fk(&ch);
        let rest_out = deform_mesh_world(&mesh, &sprite, size, &ch, &curr_rest, &rest_fk);

        for (v, p) in mesh.vertices.iter().zip(rest_out.iter()) {
            let expected = Vec2f::new(100.0 + v.rest_local.x * 200.0, v.rest_local.y * 40.0);
            assert!(
                (p.x - expected.x).abs() < 1e-3 && (p.y - expected.y).abs() < 1e-3,
                "Expected rest {expected:?}, got {p:?}"
            );
        }

        // Bend elbow (bone 2) by 90 degrees downward
        ch.bone_mut(2).unwrap().local.rotation = std::f32::consts::FRAC_PI_2;
        let curr_bent = solve_fk(&ch);
        let bent_out = deform_mesh_world(&mesh, &sprite, size, &ch, &curr_bent, &rest_fk);

        // Midpoint vertex at elbow (uv = (0.5, 0.5)) should stay close to elbow pivot (100, 0)
        // and bend smoothly downward compared to rest pose.
        let mid_idx = mesh
            .vertices
            .iter()
            .position(|v| (v.uv.x - 0.5).abs() < 1e-4 && (v.uv.y - 0.5).abs() < 1e-4)
            .unwrap();
        let right_idx = mesh
            .vertices
            .iter()
            .position(|v| (v.uv.x - 1.0).abs() < 1e-4 && (v.uv.y - 0.5).abs() < 1e-4)
            .unwrap();
        let left_idx = mesh
            .vertices
            .iter()
            .position(|v| (v.uv.x - 0.0).abs() < 1e-4 && (v.uv.y - 0.5).abs() < 1e-4)
            .unwrap();

        let p_mid = bent_out[mid_idx];
        let p_right = bent_out[right_idx];
        let p_left = bent_out[left_idx];

        assert!(
            (p_mid.x - 100.0).abs() < 5.0 && p_mid.y.abs() < 5.0,
            "Midpoint drifted: {p_mid:?}"
        );
        assert!(
            p_right.y > 70.0,
            "Tip of forearm should swing down +Y when bent 90 deg, got {p_right:?}"
        );
        assert!(
            p_left.x.abs() < 5.0 && p_left.y.abs() < 5.0,
            "Shoulder end should stay anchored: {p_left:?}"
        );

        // Deleting a bound bone must never panic and falls back cleanly
        ch.delete_bone(2);
        mesh.prune_deleted_bone(2);
        let curr_after_del = solve_fk(&ch);
        let del_out = deform_mesh_world(&mesh, &sprite, size, &ch, &curr_after_del, &rest_fk);
        assert_eq!(del_out.len(), mesh.vertices.len());
        assert!(del_out.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    }
}
