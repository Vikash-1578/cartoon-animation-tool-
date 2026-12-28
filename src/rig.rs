use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;

use crate::model::{Character, Vec2f};

#[derive(Debug, Clone, Copy)]
pub struct WorldTransform {
    pub position: Vec2f,
    pub rotation: f32,
    pub scale: Vec2f,
    /// When true, local points mirror horizontally across world X=origin (for flipped characters).
    pub flip_x: bool,
    pub origin_x: f32,
}

impl WorldTransform {
    /// Transforms a local-space point into world coordinates.
    pub fn transform_point(&self, p: Vec2f) -> Vec2f {
        let sx = p.x * self.scale.x;
        let sy = p.y * self.scale.y;
        let (sin, cos) = self.rotation.sin_cos();
        let wx = self.position.x + sx * cos - sy * sin;
        let wy = self.position.y + sx * sin + sy * cos;
        if self.flip_x {
            Vec2f::new(2.0 * self.origin_x - wx, wy)
        } else {
            Vec2f::new(wx, wy)
        }
    }

    /// Returns the tip position of a bone running along local +X.
    pub fn tip(&self, length: f32) -> Vec2f {
        self.transform_point(Vec2f::new(length, 0.0))
    }

    pub fn combine(&self, local_pos: Vec2f, local_rot: f32, local_scale: Vec2f) -> Self {
        let sx = local_pos.x * self.scale.x;
        let sy = local_pos.y * self.scale.y;
        let (sin, cos) = self.rotation.sin_cos();
        Self {
            position: Vec2f::new(
                self.position.x + sx * cos - sy * sin,
                self.position.y + sx * sin + sy * cos,
            ),
            rotation: self.rotation + local_rot,
            scale: Vec2f::new(self.scale.x * local_scale.x, self.scale.y * local_scale.y),
            flip_x: self.flip_x,
            origin_x: self.origin_x,
        }
    }

    /// Returns the actual rendered world position of the bone's origin (accounting for `flip_x`).
    #[allow(dead_code)]
    pub fn world_origin(&self) -> Vec2f {
        self.transform_point(Vec2f::ZERO)
    }
}

/// Converts a world-space point into the character's unflipped, unscaled FK space.
pub fn world_to_char_fk(character: &Character, p: Vec2f) -> Vec2f {
    let s = character.scale.max(0.1);
    let x_unflipped = if character.flip_x {
        2.0 * character.root_position.x - p.x
    } else {
        p.x
    };
    Vec2f::new(
        (x_unflipped - character.root_position.x) / s,
        (p.y - character.root_position.y) / s,
    )
}

/// Defines a two-bone IK chain (e.g. Upper Arm -> Forearm, or Thigh -> Shin).
#[derive(Debug, Clone, Copy)]
pub struct IkChain {
    #[allow(dead_code)]
    pub name: &'static str,
    pub upper_id: u32,
    pub lower_id: u32,
    /// +1.0 bends counter-clockwise (left elbow/knee), -1.0 bends clockwise (right elbow/knee).
    pub bend_sign: f32,
}

/// Built-in two-bone IK chains for character arms and legs.
pub const DEFAULT_IK_CHAINS: &[IkChain] = &[
    IkChain {
        name: "Hand L IK",
        upper_id: 4, // Upper Arm L
        lower_id: 5, // Forearm L
        bend_sign: 1.0,
    },
    IkChain {
        name: "Hand R IK",
        upper_id: 6, // Upper Arm R
        lower_id: 7, // Forearm R
        bend_sign: -1.0,
    },
    IkChain {
        name: "Foot L IK",
        upper_id: 8, // Thigh L
        lower_id: 9, // Shin L
        bend_sign: 1.0,
    },
    IkChain {
        name: "Foot R IK",
        upper_id: 10, // Thigh R
        lower_id: 11, // Shin R
        bend_sign: -1.0,
    },
];

/// Wraps `angle` by multiples of 2*PI so it lies as close as possible to `reference`.
fn unwrap_near(angle: f32, reference: f32) -> f32 {
    let mut a = angle;
    while a - reference > std::f32::consts::PI {
        a -= TAU;
    }
    while a - reference < -std::f32::consts::PI {
        a += TAU;
    }
    a
}

/// Forward Kinematics (FK) solver: converts every bone's local transform into world space.
pub fn solve_fk(character: &Character) -> HashMap<u32, WorldTransform> {
    let by_id: HashMap<u32, &_> = character.bones.iter().map(|b| (b.id, b)).collect();
    let mut solved: HashMap<u32, WorldTransform> = HashMap::with_capacity(character.bones.len());
    let mut visiting: HashSet<u32> = HashSet::new();

    let s = character.scale.max(0.1);
    let root = WorldTransform {
        position: character.root_position,
        rotation: 0.0,
        scale: Vec2f::new(s, s),
        flip_x: character.flip_x,
        origin_x: character.root_position.x,
    };

    fn solve_one(
        id: u32,
        root: WorldTransform,
        by_id: &HashMap<u32, &crate::model::Bone>,
        solved: &mut HashMap<u32, WorldTransform>,
        visiting: &mut HashSet<u32>,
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

        let wt = parent_wt.combine(bone.local.position, bone.local.rotation, bone.local.scale);
        visiting.remove(&id);
        solved.insert(id, wt);
        wt
    }

    for bone in &character.bones {
        solve_one(bone.id, root, &by_id, &mut solved, &mut visiting);
    }

    solved
}

/// Solves FK in unscaled, unflipped character space (used internally by IK solver).
fn solve_fk_local(character: &Character) -> HashMap<u32, WorldTransform> {
    let mut temp = character.clone();
    temp.root_position = Vec2f::ZERO;
    temp.scale = 1.0;
    temp.flip_x = false;
    solve_fk(&temp)
}

/// Returns the world-space position of an IK chain's end effector (tip of the lower bone).
pub fn ik_effector_world(chain: &IkChain, world: &HashMap<u32, WorldTransform>, character: &Character) -> Option<Vec2f> {
    let lower = character.bone(chain.lower_id)?;
    let wt = world.get(&chain.lower_id)?;
    Some(wt.tip(lower.length))
}

/// Analytical two-bone IK solver using the Law of Cosines.
/// Keeps both bones strictly within their joint rotation limits and works cleanly with `scale` and `flip_x`.
pub fn solve_two_bone_ik(character: &mut Character, chain: &IkChain, target_world: Vec2f) -> bool {
    let target = world_to_char_fk(character, target_world);
    let world = solve_fk_local(character);

    let (upper_parent_id, upper_local_pos, l1, upper_rest, upper_min, upper_max) = {
        let Some(u) = character.bone(chain.upper_id) else {
            return false;
        };
        (
            u.parent,
            u.local.position,
            u.length.max(0.001),
            u.rest_rotation,
            u.min_rotation,
            u.max_rotation,
        )
    };

    let (l2, lower_rest, lower_min, lower_max) = {
        let Some(l) = character.bone(chain.lower_id) else {
            return false;
        };
        (l.length.max(0.001), l.rest_rotation, l.min_rotation, l.max_rotation)
    };

    let parent_wt = match upper_parent_id {
        Some(pid) => match world.get(&pid) {
            Some(wt) => *wt,
            None => return false,
        },
        None => WorldTransform {
            position: Vec2f::ZERO,
            rotation: 0.0,
            scale: Vec2f::ONE,
            flip_x: false,
            origin_x: 0.0,
        },
    };

    let root = parent_wt.transform_point(upper_local_pos);
    let dx = target.x - root.x;
    let dy = target.y - root.y;
    let raw_dist = (dx * dx + dy * dy).sqrt();

    let min_reach = (l1 - l2).abs() + 0.001;
    let max_reach = (l1 + l2) - 0.001;
    let dist = raw_dist.clamp(min_reach, max_reach);

    let cos_lower = ((dist * dist - l1 * l1 - l2 * l2) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
    let raw_lower_mag = cos_lower.acos();
    let lower_unclamped = chain.bend_sign * raw_lower_mag;

    let target_angle = dy.atan2(dx);
    let alpha = (l2 * lower_unclamped.sin()).atan2(l1 + l2 * lower_unclamped.cos());
    let upper_world = target_angle - alpha;

    let upper_unwrapped = unwrap_near(upper_world - parent_wt.rotation, upper_rest);
    let upper_clamped = upper_unwrapped.clamp(upper_min, upper_max);

    let lower_clamped = if (upper_clamped - upper_unwrapped).abs() > 1e-4 {
        let new_upper_world_rot = parent_wt.rotation + upper_clamped;
        let (sin, cos) = new_upper_world_rot.sin_cos();
        let joint = Vec2f::new(root.x + l1 * cos, root.y + l1 * sin);
        let jdx = target.x - joint.x;
        let jdy = target.y - joint.y;
        let aim = jdy.atan2(jdx) - new_upper_world_rot;
        unwrap_near(aim, lower_rest).clamp(lower_min, lower_max)
    } else {
        unwrap_near(lower_unclamped, lower_rest).clamp(lower_min, lower_max)
    };

    if let Some(u) = character.bone_mut(chain.upper_id) {
        u.local.rotation = upper_clamped;
        u.enforce_constraints();
    }
    if let Some(l) = character.bone_mut(chain.lower_id) {
        l.local.rotation = lower_clamped;
        l.enforce_constraints();
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::demo_scene;

    #[test]
    fn reset_pose_stands_straight_and_symmetric() {
        let mut ch = demo_scene().characters.remove(0);

        if let Some(head) = ch.bone_mut(3) {
            head.local.position = Vec2f::new(999.0, -500.0);
            head.set_rotation_clamped(5.0);
        }
        if let Some(elbow_l) = ch.bone_mut(5) {
            elbow_l.set_rotation_clamped(-2.0);
        }
        if let Some(knee_r) = ch.bone_mut(11) {
            knee_r.set_rotation_clamped(2.0);
        }

        ch.enforce_all_constraints();
        let head = ch.bone(3).unwrap();
        assert_eq!(head.local.position, head.rest_position);
        assert!(head.local.rotation <= head.max_rotation);
        assert!(ch.bone(5).unwrap().local.rotation >= 0.0, "Forearm L must not hyperextend");
        assert!(ch.bone(11).unwrap().local.rotation <= 0.0, "Shin R must not hyperextend");

        ch.reset_pose();
        let world = solve_fk(&ch);

        let torso_wt = world[&2];
        assert!((torso_wt.rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
        let head_wt = world[&3];
        assert!((head_wt.rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);

        let foot_l = world[&9].tip(ch.bone(9).unwrap().length);
        let foot_r = world[&11].tip(ch.bone(11).unwrap().length);
        assert!((foot_l.y - foot_r.y).abs() < 0.5);
        assert!((foot_l.x + foot_r.x).abs() < 0.5);

        let hand_l = world[&5].tip(ch.bone(5).unwrap().length);
        let hand_r = world[&7].tip(ch.bone(7).unwrap().length);
        assert!((hand_l.y - hand_r.y).abs() < 0.5);
        assert!((hand_l.x + hand_r.x).abs() < 0.5);
    }

    #[test]
    fn two_bone_ik_reaches_target_and_respects_limits() {
        let mut ch = demo_scene().characters.remove(0);
        let arm_r = DEFAULT_IK_CHAINS[1];

        let target = Vec2f::new(112.0, -58.0);
        assert!(solve_two_bone_ik(&mut ch, &arm_r, target));

        let world = solve_fk(&ch);
        let hand_pos = ik_effector_world(&arm_r, &world, &ch).unwrap();
        let err = ((hand_pos.x - target.x).powi(2) + (hand_pos.y - target.y).powi(2)).sqrt();
        assert!(err < 1.5, "IK should reach target closely, got error {err}");

        let elbow_r = ch.bone(arm_r.lower_id).unwrap();
        assert!(elbow_r.local.rotation >= elbow_r.min_rotation && elbow_r.local.rotation <= elbow_r.max_rotation);

        ch.reset_pose();
        let world_after = solve_fk(&ch);
        let head_after = world_after[&3];
        assert!((head_after.rotation - (-std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
    }

    #[test]
    fn flipped_scaled_ik_reaches_target_cleanly() {
        let mut ch = demo_scene().characters.remove(0);
        ch.root_position = Vec2f::new(140.0, 50.0);
        ch.scale = 0.85;
        ch.flip_x = true;

        let arm_r = DEFAULT_IK_CHAINS[1];
        let target = Vec2f::new(60.0, -25.0);
        assert!(solve_two_bone_ik(&mut ch, &arm_r, target));

        let world = solve_fk(&ch);
        let hand_pos = ik_effector_world(&arm_r, &world, &ch).unwrap();
        let err = ((hand_pos.x - target.x).powi(2) + (hand_pos.y - target.y).powi(2)).sqrt();
        assert!(err < 2.0, "Flipped scaled IK error too high: {err}");
    }

    #[test]
    fn leg_ik_bends_knee_forward_correctly_within_limits() {
        let mut ch = demo_scene().characters.remove(0);
        let leg_l = DEFAULT_IK_CHAINS[2];

        let target = Vec2f::new(-55.0, 128.0);
        assert!(solve_two_bone_ik(&mut ch, &leg_l, target));

        let world = solve_fk(&ch);
        let foot_pos = ik_effector_world(&leg_l, &world, &ch).unwrap();
        let err = ((foot_pos.x - target.x).powi(2) + (foot_pos.y - target.y).powi(2)).sqrt();
        assert!(err < 1.5);

        let shin_l = ch.bone(leg_l.lower_id).unwrap();
        assert!(shin_l.local.rotation >= 0.0 && shin_l.local.rotation <= shin_l.max_rotation);
    }
}
