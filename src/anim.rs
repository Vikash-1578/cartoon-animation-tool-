use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Character, MouthShape, Vec2f};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Easing {
    Linear,
    #[default]
    Smooth,
    EaseIn,
    EaseOut,
}

impl Easing {
    pub const ALL: &'static [Easing] = &[
        Easing::Smooth,
        Easing::Linear,
        Easing::EaseIn,
        Easing::EaseOut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Easing::Linear => "Linear",
            Easing::Smooth => "Smooth",
            Easing::EaseIn => "Ease In",
            Easing::EaseOut => "Ease Out",
        }
    }

    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::Smooth => t * t * (3.0 - 2.0 * t),
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MouthEvent {
    pub time: f32,
    pub shape: MouthShape,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keyframe {
    pub time: f32,
    pub bone_rotations: BTreeMap<u32, f32>,
    pub mouth_shape: MouthShape,
    pub blinking: bool,
    pub easing: Easing,
    /// Optional root offset from `rest_root_position` (for walking/jumping!).
    #[serde(default)]
    pub root_offset: Option<Vec2f>,
}

impl Keyframe {
    /// Captures the character's current pose as a keyframe at `time`.
    pub fn capture(character: &Character, time: f32, easing: Easing) -> Self {
        let mut bone_rotations = BTreeMap::new();
        for bone in &character.bones {
            bone_rotations.insert(bone.id, bone.local.rotation);
        }
        Self {
            time: time.max(0.0),
            bone_rotations,
            mouth_shape: character.mouth_shape,
            blinking: character.blinking,
            easing,
            root_offset: Some(Vec2f::new(
                character.root_position.x - character.rest_root_position.x,
                character.root_position.y - character.rest_root_position.y,
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimationClip {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::sequence::Block>,
    pub name: String,
    pub duration: f32,
    pub fps: f32,
    pub keyframes: Vec<Keyframe>,
    /// Optional audio track path (.wav / .mp3) muxed on MP4 export.
    #[serde(default)]
    pub audio_path: Option<String>,
    /// Optional lip-sync viseme track overriding keyframe mouth shapes when non-empty.
    #[serde(default)]
    pub mouth_events: Vec<MouthEvent>,
}

impl AnimationClip {
    pub fn new(name: impl Into<String>, duration: f32) -> Self {
        Self {
            name: name.into(),
            duration: duration.max(0.5),
            fps: 30.0,
            keyframes: Vec::new(),
            blocks: vec![],
            audio_path: None,
            mouth_events: Vec::new(),
        }
    }

    pub fn upsert_keyframe(&mut self, mut kf: Keyframe) {
        kf.time = kf.time.clamp(0.0, self.duration);
        if let Some(existing) = self
            .keyframes
            .iter_mut()
            .find(|k| (k.time - kf.time).abs() < 0.025)
        {
            *existing = kf;
        } else {
            self.keyframes.push(kf);
            self.keyframes.sort_by(|a, b| {
                a.time
                    .partial_cmp(&b.time)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
    }

    pub fn remove_near(&mut self, time: f32, tolerance: f32) -> bool {
        let best = self.keyframes.iter().enumerate().min_by(|(_, a), (_, b)| {
            (a.time - time)
                .abs()
                .partial_cmp(&(b.time - time).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        if let Some((idx, kf)) = best {
            if (kf.time - time).abs() <= tolerance {
                self.keyframes.remove(idx);
                return true;
            }
        }
        false
    }

    /// Samples the active lip-sync viseme if `mouth_events` is populated.
    pub fn sample_mouth(&self, time: f32) -> Option<MouthShape> {
        if self.mouth_events.is_empty() {
            return None;
        }
        let mut active = self.mouth_events[0].shape;
        for ev in &self.mouth_events {
            if ev.time <= time {
                active = ev.shape;
            } else {
                break;
            }
        }
        Some(active)
    }

    /// Evaluates the clip at `time` and applies the interpolated pose onto `character`.
    pub fn sample_into(&self, time: f32, character: &mut Character) {
        let t = time.clamp(0.0, self.duration);

        if !self.keyframes.is_empty() {
            if self.keyframes.len() == 1 || t <= self.keyframes[0].time {
                apply_keyframe(&self.keyframes[0], character);
            } else {
                let last = &self.keyframes[self.keyframes.len() - 1];
                if t >= last.time {
                    apply_keyframe(last, character);
                } else {
                    let mut a = &self.keyframes[0];
                    let mut b = last;
                    for win in self.keyframes.windows(2) {
                        if t >= win[0].time && t < win[1].time {
                            a = &win[0];
                            b = &win[1];
                            break;
                        }
                    }

                    let span = (b.time - a.time).max(1e-5);
                    let raw_u = ((t - a.time) / span).clamp(0.0, 1.0);
                    let u = a.easing.apply(raw_u);

                    for bone in &mut character.bones {
                        let ra = a
                            .bone_rotations
                            .get(&bone.id)
                            .copied()
                            .unwrap_or(bone.rest_rotation);
                        let rb = b.bone_rotations.get(&bone.id).copied().unwrap_or(ra);
                        let blended = ra + (rb - ra) * u;
                        bone.set_rotation_clamped(blended);
                        bone.enforce_constraints();
                    }

                    let off_a = a.root_offset.unwrap_or(Vec2f::ZERO);
                    let off_b = b.root_offset.unwrap_or(Vec2f::ZERO);
                    character.root_position = Vec2f::new(
                        character.rest_root_position.x + off_a.x + (off_b.x - off_a.x) * u,
                        character.rest_root_position.y + off_a.y + (off_b.y - off_a.y) * u,
                    );

                    character.mouth_shape = a.mouth_shape;
                    character.blinking = a.blinking;
                }
            }
        }

        if let Some(m) = self.sample_mouth(t) {
            character.mouth_shape = m;
        }
    }
}

pub(crate) fn apply_keyframe(kf: &Keyframe, character: &mut Character) {
    for bone in &mut character.bones {
        if let Some(&rot) = kf.bone_rotations.get(&bone.id) {
            bone.set_rotation_clamped(rot);
        }
        bone.enforce_constraints();
    }
    if let Some(off) = kf.root_offset {
        character.root_position = Vec2f::new(
            character.rest_root_position.x + off.x,
            character.rest_root_position.y + off.y,
        );
    }
    character.mouth_shape = kf.mouth_shape;
    character.blinking = kf.blinking;
}

/// 1. Happy waving demo clip.
pub fn demo_wave_clip(character: &Character) -> AnimationClip {
    let mut clip = AnimationClip::new("Wave Demo", 3.0);

    let mut base = character.clone();
    base.reset_pose();
    clip.upsert_keyframe(Keyframe::capture(&base, 0.0, Easing::Smooth));

    let mut wave_a = base.clone();
    if let Some(b) = wave_a.bone_mut(6) {
        b.set_rotation_clamped(1.45);
    }
    if let Some(b) = wave_a.bone_mut(7) {
        b.set_rotation_clamped(-1.25);
    }
    if let Some(b) = wave_a.bone_mut(3) {
        b.set_rotation_clamped(0.10);
    }
    wave_a.mouth_shape = MouthShape::Open;
    clip.upsert_keyframe(Keyframe::capture(&wave_a, 0.75, Easing::Smooth));

    let mut wave_b = wave_a.clone();
    if let Some(b) = wave_b.bone_mut(7) {
        b.set_rotation_clamped(-0.55);
    }
    if let Some(b) = wave_b.bone_mut(18) {
        b.set_rotation_clamped(0.28);
    }
    if let Some(b) = wave_b.bone_mut(3) {
        b.set_rotation_clamped(-0.08);
    }
    wave_b.mouth_shape = MouthShape::Wide;
    wave_b.blinking = true;
    clip.upsert_keyframe(Keyframe::capture(&wave_b, 1.35, Easing::Smooth));

    let mut wave_c = wave_a.clone();
    if let Some(b) = wave_c.bone_mut(7) {
        b.set_rotation_clamped(-1.45);
    }
    if let Some(b) = wave_c.bone_mut(18) {
        b.set_rotation_clamped(-0.22);
    }
    wave_c.mouth_shape = MouthShape::Open;
    wave_c.blinking = false;
    clip.upsert_keyframe(Keyframe::capture(&wave_c, 1.95, Easing::Smooth));

    clip.upsert_keyframe(Keyframe::capture(&base, 3.0, Easing::Smooth));
    clip
}

/// 2. Full looping cartoon walk cycle with swinging arms, knee bends, and hip bounce.
pub fn walk_keys(character: &Character, duration: f32, travel: f32) -> Vec<Keyframe> {
    use crate::model::IkChain;
    use crate::rig::{solve_fk, solve_two_bone_ik};
    let mut actor = character.clone();
    actor.reset_pose();
    let scale = actor.scale.max(0.25);
    let feet = solve_fk(&actor);
    let legs = [
        IkChain::new("Left", 8, 9, 1.),
        IkChain::new("Right", 10, 11, -1.),
    ];
    let targets = legs
        .each_ref()
        .map(|leg| feet[&leg.lower_id].tip(actor.bone(leg.lower_id).unwrap().length));
    let steps = (duration * 2.)
        .round()
        .max((travel.abs() / (26. * scale)).ceil() + 1.)
        .max(2.) as usize;
    let stride = travel / (steps - 1) as f32;
    let mut keys = Vec::new();
    // Alternate planted feet. First and last steps cover half the normal swing.
    for j in 1..steps * 6 {
        let step = j / 6;
        let u = (j % 6) as f32 / 6.;
        let swing = u * u * (3. - 2. * u);
        let lift = (std::f32::consts::PI * u).sin().powi(2);
        let from = step.saturating_sub(1) as f32 * stride;
        let to = (step + 1).min(steps - 1) as f32 * stride;
        let moving = from + (to - from) * swing;
        let planted = step as f32 * stride;
        let x = (moving + planted) * 0.5;
        let reach = (moving - planted).abs() * 0.5;
        let bob = reach * reach / (210. * scale) + 0.6 * scale * lift;
        actor.root_position = Vec2f::new(
            actor.rest_root_position.x + x,
            actor.rest_root_position.y + bob,
        );
        let lead = if (travel >= 0.) ^ actor.flip_x { 1 } else { 0 };
        let active = (step + lead) % 2;
        for (idx, leg) in legs.iter().enumerate() {
            let mut foot = targets[idx];
            if idx == active {
                foot.x += moving;
                foot.y -= lift * 14. * scale;
            } else {
                foot.x += planted;
            }
            solve_two_bone_ik(&mut actor, leg, foot);
        }
        let phase = (moving - planted) / (26. * scale) * if active == 0 { 1. } else { -1. };
        for (id, delta) in [
            (4, 0.32 * phase),
            (6, -0.32 * phase),
            (2, 0.035 * phase),
            (3, -0.025 * phase),
        ] {
            if let Some(b) = actor.bone_mut(id) {
                b.set_rotation_clamped(b.rest_rotation + delta);
            }
        }
        keys.push(Keyframe::capture(
            &actor,
            duration * j as f32 / (steps * 6) as f32,
            Easing::Linear,
        ));
    }
    keys
}

/// 3. Expressive talking & gesturing clip.
pub fn demo_talk_clip(character: &Character) -> AnimationClip {
    let mut clip = AnimationClip::new("Talk & Nod", 3.2);
    let mut base = character.clone();
    base.reset_pose();

    let poses: [(f32, f32, f32, f32, f32, MouthShape, bool); 6] = [
        (0.0, 0.0, 2.30, -0.55, 0.0, MouthShape::Smile, false),
        (0.55, 0.14, 1.75, -1.15, -0.05, MouthShape::Open, false),
        (1.15, -0.08, 1.95, -0.80, 0.06, MouthShape::Wide, true),
        (1.75, 0.12, 1.65, -1.25, -0.04, MouthShape::Round, false),
        (2.40, -0.06, 2.15, -0.70, 0.04, MouthShape::Open, false),
        (3.2, 0.0, 2.55, -0.15, 0.0, MouthShape::Smile, false),
    ];

    for (t, head_rot, arm_r, elbow_r, torso_rot, mouth, blink) in poses {
        let mut p = base.clone();
        if let Some(b) = p.bone_mut(3) {
            b.set_rotation_clamped(head_rot);
        }
        if let Some(b) = p.bone_mut(6) {
            b.set_rotation_clamped(arm_r);
        }
        if let Some(b) = p.bone_mut(7) {
            b.set_rotation_clamped(elbow_r);
        }
        if let Some(b) = p.bone_mut(2) {
            b.set_rotation_clamped(torso_rot);
        }
        p.mouth_shape = mouth;
        p.blinking = blink;
        clip.upsert_keyframe(Keyframe::capture(&p, t, Easing::Smooth));
    }

    clip
}

/// 4. Energetic Jump & Cheer cartoon animation.
pub fn demo_jump_clip(character: &Character) -> AnimationClip {
    let mut clip = AnimationClip::new("Jump & Cheer", 2.4);
    let mut base = character.clone();
    base.reset_pose();

    // Crouch
    let mut crouch = base.clone();
    crouch.root_position.y = base.rest_root_position.y + 32.0;
    if let Some(b) = crouch.bone_mut(8) {
        b.set_rotation_clamped(std::f32::consts::PI + 0.55);
    }
    if let Some(b) = crouch.bone_mut(9) {
        b.set_rotation_clamped(0.95);
    }
    if let Some(b) = crouch.bone_mut(10) {
        b.set_rotation_clamped(std::f32::consts::PI - 0.55);
    }
    if let Some(b) = crouch.bone_mut(11) {
        b.set_rotation_clamped(-0.95);
    }
    if let Some(b) = crouch.bone_mut(4) {
        b.set_rotation_clamped(-2.95);
    }
    if let Some(b) = crouch.bone_mut(6) {
        b.set_rotation_clamped(2.95);
    }

    // Peak Jump & Cheer!
    let mut peak = base.clone();
    peak.root_position.y = base.rest_root_position.y - 78.0;
    if let Some(b) = peak.bone_mut(4) {
        b.set_rotation_clamped(-0.65);
    }
    if let Some(b) = peak.bone_mut(5) {
        b.set_rotation_clamped(0.35);
    }
    if let Some(b) = peak.bone_mut(6) {
        b.set_rotation_clamped(0.65);
    }
    if let Some(b) = peak.bone_mut(7) {
        b.set_rotation_clamped(-0.35);
    }
    if let Some(b) = peak.bone_mut(8) {
        b.set_rotation_clamped(std::f32::consts::PI + 0.35);
    }
    if let Some(b) = peak.bone_mut(9) {
        b.set_rotation_clamped(0.65);
    }
    if let Some(b) = peak.bone_mut(10) {
        b.set_rotation_clamped(std::f32::consts::PI - 0.35);
    }
    if let Some(b) = peak.bone_mut(11) {
        b.set_rotation_clamped(-0.65);
    }
    peak.mouth_shape = MouthShape::Open;

    clip.upsert_keyframe(Keyframe::capture(&base, 0.0, Easing::Smooth));
    clip.upsert_keyframe(Keyframe::capture(&crouch, 0.45, Easing::EaseOut));
    clip.upsert_keyframe(Keyframe::capture(&peak, 1.05, Easing::Smooth));
    clip.upsert_keyframe(Keyframe::capture(&crouch, 1.75, Easing::EaseIn));
    clip.upsert_keyframe(Keyframe::capture(&base, 2.4, Easing::Smooth));
    clip
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::demo_scene;

    #[test]
    fn timeline_interpolates_smoothly_between_poses() {
        let mut ch = demo_scene().characters.remove(0);
        ch.reset_pose();
        let mut clip = AnimationClip::new("Test", 2.0);

        clip.upsert_keyframe(Keyframe::capture(&ch, 0.0, Easing::Linear));
        ch.bone_mut(7).unwrap().set_rotation_clamped(-1.2);
        ch.mouth_shape = MouthShape::Open;
        clip.upsert_keyframe(Keyframe::capture(&ch, 2.0, Easing::Linear));

        let ra = clip.keyframes[0].bone_rotations[&7];
        let rb = clip.keyframes[1].bone_rotations[&7];

        clip.sample_into(1.0, &mut ch);
        let mid = ch.bone(7).unwrap().local.rotation;
        assert!(((mid - (ra + rb) * 0.5).abs()) < 1e-4);

        clip.keyframes[0].easing = Easing::Smooth;
        clip.sample_into(0.5, &mut ch);
        let q1 = ch.bone(7).unwrap().local.rotation;
        assert!(q1 > mid && q1 < ra);

        clip.sample_into(2.0, &mut ch);
        assert!((ch.bone(7).unwrap().local.rotation - rb).abs() < 1e-4);
        assert_eq!(ch.mouth_shape, MouthShape::Open);
    }

    #[test]
    fn jump_preset_moves_root_up_and_returns_to_ground() {
        let mut ch = demo_scene().characters.remove(0);
        let base_y = ch.rest_root_position.y;
        let clip = demo_jump_clip(&ch);

        clip.sample_into(1.05, &mut ch);
        assert!(ch.root_position.y < base_y - 50.0, "Character must jump up");

        clip.sample_into(2.4, &mut ch);
        assert!(
            (ch.root_position.y - base_y).abs() < 0.5,
            "Character must land on ground"
        );
    }
}
