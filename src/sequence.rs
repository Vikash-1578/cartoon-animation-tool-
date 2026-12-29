use crate::anim::{
    demo_jump_clip, demo_talk_clip, demo_wave_clip, walk_keys, AnimationClip, Easing, Keyframe,
};
use crate::model::{Character, Vec2f};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Walk,
    Stop,
    Talk,
    Wave,
    Jump,
}
impl Action {
    pub const ALL: [Self; 5] = [Self::Walk, Self::Stop, Self::Talk, Self::Wave, Self::Jump];
    pub fn label(self) -> &'static str {
        match self {
            Self::Walk => "Walk",
            Self::Stop => "Stop Pose",
            Self::Talk => "Talk",
            Self::Wave => "Wave",
            Self::Jump => "Jump",
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Block {
    pub action: Action,
    pub start: f32,
    pub end: f32,
}

impl AnimationClip {
    pub fn action_end(&self) -> f32 {
        self.keyframes
            .last()
            .map_or(0., |k| k.time)
            .max(self.blocks.last().map_or(0., |b| b.end))
    }
    pub fn block_at(&self, t: f32) -> Option<usize> {
        self.blocks
            .iter()
            .position(|b| t >= b.start && t < b.end)
            .or_else(|| {
                self.blocks
                    .len()
                    .checked_sub(1)
                    .filter(|&i| t == self.blocks[i].end)
            })
    }
    // Split only at a source key. This leaves both easing curves and every sampled pose intact.
    pub fn split_action(&mut self, t: f32) -> Result<f32, &'static str> {
        let i = self.block_at(t).ok_or("Select an action first")?;
        let b = self.blocks[i];
        let cut = self
            .keyframes
            .iter()
            .map(|k| k.time)
            .filter(|x| *x > b.start + 0.09 && *x < b.end - 0.09)
            .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
            .ok_or("No interior key to split at")?;
        self.blocks[i].end = cut;
        self.blocks.insert(i + 1, Block { start: cut, ..b });
        Ok(cut)
    }
    // Bake into normal editable keys. Existing audio, visemes and neighboring blocks stay on their original clock.
    pub fn sequence(
        &mut self,
        ch: &Character,
        action: Action,
        seconds: f32,
        distance: f32,
        replace: Option<usize>,
    ) -> Result<f32, &'static str> {
        if !seconds.is_finite() || !distance.is_finite() {
            return Err("Invalid action settings");
        }
        if action != Action::Stop && !(1..=11).all(|id| ch.bone(id).is_some()) {
            return Err("Motion presets require a compatible humanoid rig");
        }
        let previous = match replace {
            Some(i) => Some(*self.blocks.get(i).ok_or("Select an action first")?),
            None => None,
        };
        let start = previous.map_or_else(|| self.action_end(), |b| b.start);
        let end = previous.map_or(start + seconds.clamp(0.3, 30.), |b| b.end);
        if end - start < 0.09 || end > self.duration.max(60.) {
            return Err("Action exceeds timeline capacity or is too short");
        }
        let mut actor = ch.clone();
        let mut first = self
            .keyframes
            .iter()
            .find(|k| k.time == start)
            .cloned()
            .unwrap_or_else(|| {
                if !self.keyframes.is_empty() {
                    self.sample_into(start, &mut actor);
                }
                Keyframe::capture(&actor, start, Easing::Smooth)
            });
        let offset = first.root_offset.unwrap_or(Vec2f::ZERO);
        let anchor = self
            .keyframes
            .iter()
            .find(|k| k.time == end)
            .cloned()
            .filter(|_| previous.is_some() && self.keyframes.iter().any(|k| k.time > end));
        if previous.is_some()
            && (!self.keyframes.iter().any(|k| k.time == start)
                || !self.keyframes.iter().any(|k| k.time == end))
        {
            return Err("Restore deleted boundary keys before replacement");
        }
        let mut keys = vec![];
        first.easing = Easing::Smooth;
        keys.push(first.clone());
        let len = end - start;
        if action == Action::Stop {
            let mut hold = first.clone();
            hold.time = end;
            keys.push(hold);
        } else {
            let travel = if action == Action::Walk {
                anchor
                    .as_ref()
                    .and_then(|k| k.root_offset)
                    .map_or(distance.clamp(-800., 800.), |p| {
                        (p.x - offset.x).clamp(-800., 800.)
                    })
            } else {
                0.
            };
            let mut neutral = ch.clone();
            neutral.reset_pose();
            if action == Action::Walk {
                let mut walk = walk_keys(ch, len, travel);
                for k in &mut walk {
                    k.time += start;
                    if let Some(d) = &mut k.root_offset {
                        d.x += offset.x;
                        d.y += offset.y;
                    }
                }
                keys.extend(walk);
            } else {
                let source = match action {
                    Action::Talk => demo_talk_clip(ch),
                    Action::Wave => demo_wave_clip(ch),
                    Action::Jump => demo_jump_clip(ch),
                    _ => unreachable!(),
                };
                for mut k in source.keyframes {
                    k.time = start + len * (0.055 + 0.89 * k.time / source.duration);
                    if let Some(d) = &mut k.root_offset {
                        d.x += offset.x;
                        d.y += offset.y;
                    }
                    if action == Action::Talk && k.blinking {
                        keys.push(k.clone());
                        k.blinking = false;
                        k.time += 0.085_f32.min(len * 0.06);
                    }
                    keys.push(k);
                }
            }
            let mut last = Keyframe::capture(&neutral, end, Easing::Smooth);
            last.root_offset = Some(Vec2f::new(offset.x + travel, offset.y));
            keys.push(last);
        }
        if let Some(next) = anchor {
            // Keep the following block's first key intact. Ease into it only at the tail.
            if action == Action::Stop {
                let mut hold = first;
                hold.time = end - 0.12_f32.min(len * 0.25);
                keys.insert(1, hold);
            }
            *keys.last_mut().unwrap() = next;
        }
        let b = Block { action, start, end };
        if let Some(i) = replace {
            self.blocks[i] = b
        } else {
            self.blocks.push(b)
        }
        self.keyframes.retain(|k| k.time < start || k.time > end);
        self.keyframes.extend(keys);
        self.keyframes.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.duration = self.duration.max(end);
        Ok(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::MouthEvent;
    use crate::model::{preset_chintu, MouthShape};
    pub(super) fn setup() -> (Character, AnimationClip) {
        let ch = preset_chintu(1, Vec2f::new(-145., 45.));
        let mut c = AnimationClip::new("demo", 3.);
        for (a, t) in [(Action::Walk, 3.), (Action::Stop, 1.), (Action::Talk, 3.2)] {
            c.sequence(&ch, a, t, 205., None).unwrap();
        }
        (ch, c)
    }
    #[test]
    fn walk_support_stays_planted() {
        let (mut ch, c) = setup();
        let mut worst = 0f32;
        let feet = crate::rig::solve_fk(&ch);
        for f in 0..90 {
            let t = f as f32 / 30.;
            let step = f / 10;
            let lower = if step % 2 == 0 { 9 } else { 11 };
            let len = ch.bone(lower).unwrap().length;
            let mut target = feet[&lower].tip(len);
            target.x += step as f32 * 205. / 8.;
            c.sample_into(t, &mut ch);
            let actual = crate::rig::solve_fk(&ch)[&lower].tip(len);
            worst = worst.max((target.x - actual.x).hypot(target.y - actual.y));
        }
        println!("Worst supporting foot error over 90 frames: {worst:.4} world units");
        assert!(worst < 1.);
    }
    #[test]
    fn holds_then_talks_without_reset() {
        let (mut ch, c) = setup();
        assert_eq!(c.blocks.len(), 3);
        assert_eq!(c.block_at(3.), Some(1));
        assert_eq!(c.block_at(4.), Some(2));
        for f in 90..216 {
            c.sample_into(f as f32 / 30., &mut ch);
            assert_eq!(ch.root_position, Vec2f::new(60., 45.));
            if f < 120 {
                assert_eq!(ch.mouth_shape, MouthShape::Smile);
                assert_eq!(
                    ch.bone(6).unwrap().local.rotation,
                    ch.bone(6).unwrap().rest_rotation
                );
            }
        }
        c.sample_into(5., &mut ch);
        assert_eq!(ch.mouth_shape, MouthShape::Open);
    }
    #[test]
    fn split_then_replace_preserves_neighbors_and_voice() {
        let (ch, mut c) = setup();
        c.audio_path = Some("line.wav".into());
        c.mouth_events.push(MouthEvent {
            time: 4.,
            shape: MouthShape::Round,
        });
        let keys = serde_json::to_vec(&c.keyframes).unwrap();
        let t = c.split_action(1.5).unwrap();
        assert_eq!(keys, serde_json::to_vec(&c.keyframes).unwrap());
        let before = c.clone();
        c.sequence(&ch, Action::Talk, 1., 0., Some(1)).unwrap();
        assert_eq!(c.audio_path, before.audio_path);
        assert_eq!(c.mouth_events.len(), 1);
        for i in 0..216 {
            let u = i as f32 / 30.;
            if u < t || u >= 3. {
                let mut a = ch.clone();
                let mut b = ch.clone();
                before.sample_into(u, &mut a);
                c.sample_into(u, &mut b);
                assert_eq!(a.root_position, b.root_position);
                assert_eq!(a.mouth_shape, b.mouth_shape);
                for (x, y) in a.bones.iter().zip(&b.bones) {
                    assert_eq!(x.local.rotation, y.local.rotation)
                }
            }
        }
    }
    #[test]
    fn legacy_and_limits() {
        let (ch, mut c) = setup();
        let json = serde_json::to_value(AnimationClip::new("old", 3.)).unwrap();
        assert!(json.get("blocks").is_none());
        let legacy: AnimationClip = serde_json::from_value(json).unwrap();
        assert!(legacy.blocks.is_empty());
        let original = serde_json::to_vec(&c).unwrap();
        assert!(c.sequence(&ch, Action::Walk, f32::NAN, 1., None).is_err());
        assert!(c.split_action(3.5).is_err());
        assert_eq!(serde_json::to_vec(&c).unwrap(), original);
    }
    #[test]
    fn project_reopen_matches_rendered_motion() {
        use crate::project::ProjectFile;
        let (ch, clip) = setup();
        let mut scene = crate::model::demo_scene();
        scene.characters[0] = ch;
        let original = ProjectFile::new(scene, clip);
        let loaded = ProjectFile::from_json(&original.to_json_pretty().unwrap()).unwrap();
        let track = &loaded.character_clips[&1];
        assert_eq!(track.blocks, original.clip.blocks);
        for t in [0., 0.6, 2.97, 3., 3.98, 4., 5.3, 7.16] {
            let mut a = original.scene.clone();
            let mut b = loaded.scene.clone();
            original.clip.sample_into(t, &mut a.characters[0]);
            track.sample_into(t, &mut b.characters[0]);
            let frame = |s| crate::export::render_frame_rgba(s, 320, 180);
            assert!(frame(&a) == frame(&b), "Frame mismatch at {t}");
        }
    }
}
