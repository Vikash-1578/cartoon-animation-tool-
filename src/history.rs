use std::collections::BTreeMap;

use crate::anim::{AnimationClip, Keyframe};
use crate::mesh2d::SpriteMesh;
use crate::model::{
    Camera2D, Character, IkChain, PlaceKind, Prop, Scene, SpriteLayer, Stroke2D, Vec2f,
};

pub const DEFAULT_MAX_HISTORY: usize = 100;

/// Minimal, reversible studio edit command for lightweight Undo/Redo.
#[derive(Debug, Clone)]
pub enum EditAction {
    BonePose {
        char_id: u32,
        bone_id: u32,
        before_rot: f32,
        after_rot: f32,
        before_pos: Vec2f,
        after_pos: Vec2f,
    },
    IkPose {
        char_id: u32,
        upper_id: u32,
        upper_before: f32,
        upper_after: f32,
        lower_id: u32,
        lower_before: f32,
        lower_after: f32,
    },
    CharacterRoot {
        char_id: u32,
        before_pos: Vec2f,
        after_pos: Vec2f,
        before_rest: Vec2f,
        after_rest: Vec2f,
    },
    AddSprite {
        sprite: SpriteLayer,
    },
    DeleteSprite {
        index: usize,
        sprite: SpriteLayer,
    },
    MoveSprite {
        sprite_id: u32,
        before_offset: Vec2f,
        after_offset: Vec2f,
    },
    SetSpriteMesh {
        sprite_id: u32,
        before: Option<SpriteMesh>,
        after: Option<SpriteMesh>,
    },
    MoveNode {
        id: u32,
        changes: Vec<(usize, Vec2f, Vec2f)>,
    },
    AddStroke {
        stroke: Stroke2D,
    },
    EraseStrokes {
        /// `(original_index, stroke)` stored in ascending index order for exact re-insertion.
        removed: Vec<(usize, Stroke2D)>,
    },
    Sequence {
        char_id: u32,
        before: Box<Option<AnimationClip>>,
        initial: Box<Keyframe>,
        after: Box<AnimationClip>,
        old_duration: f32,
    },
    UpsertKeyframe {
        char_id: u32,
        prev: Option<Keyframe>,
        next: Keyframe,
    },
    DeleteKeyframe {
        char_id: u32,
        index: usize,
        keyframe: Keyframe,
    },
    #[allow(dead_code)]
    SceneCamera {
        before: Camera2D,
        after: Camera2D,
    },
    ScenePlace {
        before_place: PlaceKind,
        after_place: PlaceKind,
        before_bg: Option<String>,
        after_bg: Option<String>,
    },
    AddProp {
        prop: Prop,
    },
    DeleteProp {
        index: usize,
        prop: Prop,
    },
    AddCharacter {
        character: Character,
    },
    DeleteCharacter {
        index: usize,
        character: Character,
        removed_clip: Option<AnimationClip>,
    },
    DeleteBone {
        char_id: u32,
        bone: crate::model::Bone,
        reparented_children: Vec<u32>,
        removed_ik_chains: Vec<IkChain>,
        before_meshes: Vec<(u32, Option<SpriteMesh>)>,
    },
}

impl EditAction {
    fn label(&self) -> &'static str {
        match self {
            EditAction::BonePose { .. } => "bone pose",
            EditAction::IkPose { .. } => "IK pose",
            EditAction::CharacterRoot { .. } => "character move",
            EditAction::AddSprite { .. } => "add sprite",
            EditAction::DeleteSprite { .. } => "delete sprite",
            EditAction::MoveSprite { .. } => "move sprite",
            EditAction::SetSpriteMesh { .. } => "set sprite mesh",
            EditAction::MoveNode { .. } => "move curve node",
            EditAction::AddStroke { .. } => "draw stroke",
            EditAction::EraseStrokes { .. } => "erase strokes",
            EditAction::Sequence { .. } => "sequence actions",
            EditAction::UpsertKeyframe { .. } => "edit keyframe",
            EditAction::DeleteKeyframe { .. } => "delete keyframe",
            EditAction::SceneCamera { .. } => "camera edit",
            EditAction::ScenePlace { .. } => "background change",
            EditAction::AddProp { .. } => "add prop",
            EditAction::DeleteProp { .. } => "delete prop",
            EditAction::AddCharacter { .. } => "add character",
            EditAction::DeleteCharacter { .. } => "delete character",
            EditAction::DeleteBone { .. } => "delete bone",
        }
    }

    fn apply_undo(
        &self,
        scene: &mut Scene,
        clips: &mut BTreeMap<u32, AnimationClip>,
        default_duration: f32,
    ) {
        match self {
            EditAction::BonePose {
                char_id,
                bone_id,
                before_rot,
                before_pos,
                ..
            } => {
                if let Some(b) = scene
                    .character_mut(*char_id)
                    .and_then(|c| c.bone_mut(*bone_id))
                {
                    b.local.position = *before_pos;
                    b.set_rotation_clamped(*before_rot);
                    b.enforce_constraints();
                }
            }
            EditAction::IkPose {
                char_id,
                upper_id,
                upper_before,
                lower_id,
                lower_before,
                ..
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    if let Some(u) = ch.bone_mut(*upper_id) {
                        u.set_rotation_clamped(*upper_before);
                        u.enforce_constraints();
                    }
                    if let Some(l) = ch.bone_mut(*lower_id) {
                        l.set_rotation_clamped(*lower_before);
                        l.enforce_constraints();
                    }
                }
            }
            EditAction::CharacterRoot {
                char_id,
                before_pos,
                before_rest,
                ..
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    ch.root_position = *before_pos;
                    ch.rest_root_position = *before_rest;
                }
            }
            EditAction::AddSprite { sprite } => {
                scene.sprites.retain(|s| s.id != sprite.id);
            }
            EditAction::DeleteSprite { index, sprite } => {
                let idx = (*index).min(scene.sprites.len());
                scene.sprites.insert(idx, sprite.clone());
            }
            EditAction::MoveSprite {
                sprite_id,
                before_offset,
                ..
            } => {
                if let Some(sp) = scene.sprites.iter_mut().find(|s| s.id == *sprite_id) {
                    sp.offset = *before_offset;
                }
            }
            EditAction::SetSpriteMesh {
                sprite_id, before, ..
            } => {
                if let Some(sp) = scene.sprites.iter_mut().find(|s| s.id == *sprite_id) {
                    sp.mesh = before.clone();
                }
            }
            EditAction::MoveNode { id, changes } => {
                if let Some(s) = scene.strokes.iter_mut().find(|s| s.id == *id) {
                    for change in changes {
                        if let Some(p) = s.points.get_mut(change.0) {
                            *p = change.1;
                        }
                    }
                }
            }
            EditAction::AddStroke { stroke } => {
                scene.strokes.retain(|s| s.id != stroke.id);
            }
            EditAction::EraseStrokes { removed } => {
                let mut sorted = removed.clone();
                sorted.sort_by_key(|(idx, _)| *idx);
                for (idx, stroke) in sorted {
                    let pos = idx.min(scene.strokes.len());
                    scene.strokes.insert(pos, stroke);
                }
            }
            EditAction::Sequence {
                char_id,
                before,
                initial,
                ..
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    crate::anim::apply_keyframe(initial, ch);
                }
                if let Some(c) = before.as_ref() {
                    clips.insert(*char_id, c.clone());
                } else {
                    clips.remove(char_id);
                }
            }
            EditAction::UpsertKeyframe {
                char_id,
                prev,
                next,
            } => {
                let clip = clips
                    .entry(*char_id)
                    .or_insert_with(|| AnimationClip::new("Track", default_duration));
                if let Some(old) = prev {
                    clip.upsert_keyframe(old.clone());
                } else {
                    clip.remove_near(next.time, 0.025);
                }
            }
            EditAction::DeleteKeyframe {
                char_id,
                index,
                keyframe,
            } => {
                let clip = clips
                    .entry(*char_id)
                    .or_insert_with(|| AnimationClip::new("Track", default_duration));
                let pos = (*index).min(clip.keyframes.len());
                clip.keyframes.insert(pos, keyframe.clone());
                clip.keyframes.sort_by(|a, b| {
                    a.time
                        .partial_cmp(&b.time)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            EditAction::SceneCamera { before, .. } => {
                scene.camera = before.clone();
            }
            EditAction::ScenePlace {
                before_place,
                before_bg,
                ..
            } => {
                scene.apply_place(*before_place);
                scene.bg_image_path = before_bg.clone();
            }
            EditAction::AddProp { prop } => {
                scene.props.retain(|p| p.id != prop.id);
            }
            EditAction::DeleteProp { index, prop } => {
                let pos = (*index).min(scene.props.len());
                scene.props.insert(pos, prop.clone());
            }
            EditAction::AddCharacter { character } => {
                scene.characters.retain(|c| c.id != character.id);
            }
            EditAction::DeleteCharacter {
                index,
                character,
                removed_clip,
            } => {
                let pos = (*index).min(scene.characters.len());
                scene.characters.insert(pos, character.clone());
                if let Some(c) = removed_clip {
                    clips.insert(character.id, c.clone());
                }
            }
            EditAction::DeleteBone {
                char_id,
                bone,
                reparented_children,
                removed_ik_chains,
                before_meshes,
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    if !ch.bones.iter().any(|b| b.id == bone.id) {
                        ch.bones.push(bone.clone());
                    }
                    for &child_id in reparented_children {
                        if let Some(child) = ch.bone_mut(child_id) {
                            child.parent = Some(bone.id);
                        }
                    }
                    for ik in removed_ik_chains {
                        if !ch
                            .ik_chains
                            .iter()
                            .any(|c| c.upper_id == ik.upper_id && c.lower_id == ik.lower_id)
                        {
                            ch.ik_chains.push(ik.clone());
                        }
                    }
                }
                for (sprite_id, mesh_opt) in before_meshes {
                    if let Some(sp) = scene.sprites.iter_mut().find(|s| s.id == *sprite_id) {
                        sp.mesh = mesh_opt.clone();
                    }
                }
            }
        }
    }

    fn apply_redo(
        &self,
        scene: &mut Scene,
        clips: &mut BTreeMap<u32, AnimationClip>,
        default_duration: f32,
    ) {
        match self {
            EditAction::BonePose {
                char_id,
                bone_id,
                after_rot,
                after_pos,
                ..
            } => {
                if let Some(b) = scene
                    .character_mut(*char_id)
                    .and_then(|c| c.bone_mut(*bone_id))
                {
                    b.local.position = *after_pos;
                    b.set_rotation_clamped(*after_rot);
                    b.enforce_constraints();
                }
            }
            EditAction::IkPose {
                char_id,
                upper_id,
                upper_after,
                lower_id,
                lower_after,
                ..
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    if let Some(u) = ch.bone_mut(*upper_id) {
                        u.set_rotation_clamped(*upper_after);
                        u.enforce_constraints();
                    }
                    if let Some(l) = ch.bone_mut(*lower_id) {
                        l.set_rotation_clamped(*lower_after);
                        l.enforce_constraints();
                    }
                }
            }
            EditAction::CharacterRoot {
                char_id,
                after_pos,
                after_rest,
                ..
            } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    ch.root_position = *after_pos;
                    ch.rest_root_position = *after_rest;
                }
            }
            EditAction::AddSprite { sprite } => {
                scene.sprites.push(sprite.clone());
            }
            EditAction::DeleteSprite { sprite, .. } => {
                scene.sprites.retain(|s| s.id != sprite.id);
            }
            EditAction::MoveSprite {
                sprite_id,
                after_offset,
                ..
            } => {
                if let Some(sp) = scene.sprites.iter_mut().find(|s| s.id == *sprite_id) {
                    sp.offset = *after_offset;
                }
            }
            EditAction::SetSpriteMesh {
                sprite_id, after, ..
            } => {
                if let Some(sp) = scene.sprites.iter_mut().find(|s| s.id == *sprite_id) {
                    sp.mesh = after.clone();
                }
            }
            EditAction::MoveNode { id, changes } => {
                if let Some(s) = scene.strokes.iter_mut().find(|s| s.id == *id) {
                    for change in changes {
                        if let Some(p) = s.points.get_mut(change.0) {
                            *p = change.2;
                        }
                    }
                }
            }
            EditAction::AddStroke { stroke } => {
                scene.strokes.push(stroke.clone());
            }
            EditAction::EraseStrokes { removed } => {
                scene
                    .strokes
                    .retain(|s| !removed.iter().any(|(_, r)| r.id == s.id));
            }
            EditAction::Sequence { char_id, after, .. } => {
                clips.insert(*char_id, (**after).clone());
            }
            EditAction::UpsertKeyframe { char_id, next, .. } => {
                let clip = clips
                    .entry(*char_id)
                    .or_insert_with(|| AnimationClip::new("Track", default_duration));
                clip.upsert_keyframe(next.clone());
            }
            EditAction::DeleteKeyframe {
                char_id, keyframe, ..
            } => {
                if let Some(clip) = clips.get_mut(char_id) {
                    clip.remove_near(keyframe.time, 0.025);
                }
            }
            EditAction::SceneCamera { after, .. } => {
                scene.camera = after.clone();
            }
            EditAction::ScenePlace {
                after_place,
                after_bg,
                ..
            } => {
                scene.apply_place(*after_place);
                scene.bg_image_path = after_bg.clone();
            }
            EditAction::AddProp { prop } => {
                scene.props.push(prop.clone());
            }
            EditAction::DeleteProp { prop, .. } => {
                scene.props.retain(|p| p.id != prop.id);
            }
            EditAction::AddCharacter { character } => {
                scene.characters.push(character.clone());
            }
            EditAction::DeleteCharacter { character, .. } => {
                scene.characters.retain(|c| c.id != character.id);
                clips.remove(&character.id);
            }
            EditAction::DeleteBone { char_id, bone, .. } => {
                if let Some(ch) = scene.character_mut(*char_id) {
                    ch.delete_bone(bone.id);
                }
                scene.sanitize_meshes_after_bone_delete(*char_id, bone.id);
            }
        }
    }
}

#[derive(Debug)]
struct HistoryEntry {
    before_state: u64,
    after_state: u64,
    action: EditAction,
}

/// Bounded command-based Undo/Redo stack with **unique monotonic state IDs**.
///
/// Unlike fragile `undo_stack.len()` comparisons, every committed edit receives a strictly unique
/// `state_id: u64`. Therefore:
/// - `Save -> Undo -> Different Edit` produces a new state ID != `saved_state_id` (stays dirty!).
/// - Reaching history capacity never breaks dirty detection.
/// - Undoing back to the exact saved state ID cleanly restores `dirty = false`.
/// - Clearing/loading allocates a fresh state ID so old saved IDs can never collide.
#[derive(Debug)]
pub struct History {
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    max_steps: usize,
    current_state: u64,
    next_state_id: u64,
}

impl Default for History {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_MAX_HISTORY)
    }
}

impl History {
    pub fn with_capacity(max_steps: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_steps: max_steps.max(1),
            current_state: 1,
            next_state_id: 2,
        }
    }

    pub fn current_state_id(&self) -> u64 {
        self.current_state
    }

    pub fn rebase_paths(&mut self, from: &std::path::Path, to: &std::path::Path) {
        let fix = |p: &mut String| crate::portable::rebase(p, from, to);
        for e in self.undo_stack.iter_mut().chain(&mut self.redo_stack) {
            match &mut e.action {
                EditAction::AddSprite { sprite } | EditAction::DeleteSprite { sprite, .. } => {
                    fix(&mut sprite.path)
                }
                EditAction::ScenePlace {
                    before_bg,
                    after_bg,
                    ..
                } => {
                    for path in before_bg.iter_mut().chain(after_bg) {
                        fix(path)
                    }
                }
                EditAction::DeleteCharacter {
                    removed_clip: Some(c),
                    ..
                } => {
                    if let Some(a) = &mut c.audio_path {
                        fix(a)
                    }
                }
                _ => {}
            }
        }
    }

    pub fn push(&mut self, action: EditAction) {
        self.redo_stack.clear();
        let before_state = self.current_state;
        let after_state = self.next_state_id;
        self.next_state_id = self.next_state_id.wrapping_add(1).max(1);
        self.current_state = after_state;
        self.undo_stack.push(HistoryEntry {
            before_state,
            after_state,
            action,
        });
        if self.undo_stack.len() > self.max_steps {
            let overflow = self.undo_stack.len() - self.max_steps;
            self.undo_stack.drain(0..overflow);
        }
    }

    pub fn undo(
        &mut self,
        scene: &mut Scene,
        clips: &mut BTreeMap<u32, AnimationClip>,
        default_duration: f32,
    ) -> Option<&'static str> {
        let entry = self.undo_stack.pop()?;
        let lbl = entry.action.label();
        entry.action.apply_undo(scene, clips, default_duration);
        self.current_state = entry.before_state;
        self.redo_stack.push(entry);
        Some(lbl)
    }

    pub fn redo(
        &mut self,
        scene: &mut Scene,
        clips: &mut BTreeMap<u32, AnimationClip>,
        default_duration: f32,
    ) -> Option<&'static str> {
        let entry = self.redo_stack.pop()?;
        let lbl = entry.action.label();
        entry.action.apply_redo(scene, clips, default_duration);
        self.current_state = entry.after_state;
        self.undo_stack.push(entry);
        Some(lbl)
    }

    pub fn sequence_duration(&self, redo: bool) -> Option<f32> {
        let e = if redo {
            self.redo_stack.last()
        } else {
            self.undo_stack.last()
        }?;
        if let EditAction::Sequence {
            after,
            old_duration,
            ..
        } = &e.action
        {
            Some(if redo { after.duration } else { *old_duration })
        } else {
            None
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        let fresh = self.next_state_id;
        self.next_state_id = self.next_state_id.wrapping_add(1).max(1);
        self.current_state = fresh;
    }

    #[cfg(test)]
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{Easing, Keyframe};
    use crate::model::{demo_scene, ColorRgba};

    #[test]
    fn undo_redo_covers_pose_ik_root_sprite_stroke_and_keyframe() {
        let mut scene = demo_scene();
        let mut clips = BTreeMap::new();
        let mut hist = History::default();

        // 1. BonePose
        let b_before = scene.characters[0].bone(7).unwrap().local.rotation;
        let b_pos = scene.characters[0].bone(7).unwrap().local.position;
        scene.characters[0]
            .bone_mut(7)
            .unwrap()
            .set_rotation_clamped(-1.1);
        hist.push(EditAction::BonePose {
            char_id: 1,
            bone_id: 7,
            before_rot: b_before,
            after_rot: -1.1,
            before_pos: b_pos,
            after_pos: b_pos,
        });
        assert_eq!(hist.undo(&mut scene, &mut clips, 3.0), Some("bone pose"));
        assert!((scene.characters[0].bone(7).unwrap().local.rotation - b_before).abs() < 1e-4);
        assert_eq!(hist.redo(&mut scene, &mut clips, 3.0), Some("bone pose"));
        assert!((scene.characters[0].bone(7).unwrap().local.rotation - (-1.1)).abs() < 1e-4);

        // 2. IkPose
        let u_b = scene.characters[0].bone(6).unwrap().local.rotation;
        let l_b = scene.characters[0].bone(7).unwrap().local.rotation;
        scene.characters[0]
            .bone_mut(6)
            .unwrap()
            .set_rotation_clamped(1.4);
        scene.characters[0]
            .bone_mut(7)
            .unwrap()
            .set_rotation_clamped(-0.8);
        hist.push(EditAction::IkPose {
            char_id: 1,
            upper_id: 6,
            upper_before: u_b,
            upper_after: 1.4,
            lower_id: 7,
            lower_before: l_b,
            lower_after: -0.8,
        });
        assert_eq!(hist.undo(&mut scene, &mut clips, 3.0), Some("IK pose"));
        assert!((scene.characters[0].bone(6).unwrap().local.rotation - u_b).abs() < 1e-4);
        assert_eq!(hist.redo(&mut scene, &mut clips, 3.0), Some("IK pose"));
        assert!((scene.characters[0].bone(6).unwrap().local.rotation - 1.4).abs() < 1e-4);

        // 3. CharacterRoot
        let r0 = scene.characters[0].root_position;
        let r1 = Vec2f::new(90.0, 20.0);
        scene.characters[0].root_position = r1;
        scene.characters[0].rest_root_position = r1;
        hist.push(EditAction::CharacterRoot {
            char_id: 1,
            before_pos: r0,
            after_pos: r1,
            before_rest: r0,
            after_rest: r1,
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.characters[0].root_position, r0);
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.characters[0].root_position, r1);

        // 4. Add/Move/Delete Sprite
        let sp = SpriteLayer {
            id: 1,
            name: "Hat".into(),
            path: "hat.png".into(),
            bone_id: Some(3),
            character_id: Some(1),
            offset: Vec2f::ZERO,
            rotation: 0.0,
            scale: 1.0,
            flip_x: false,
            opacity: 1.0,
            visible: true,
            z_order: 1,
            mesh: None,
        };
        scene.sprites.push(sp.clone());
        hist.push(EditAction::AddSprite { sprite: sp.clone() });
        scene.sprites[0].offset = Vec2f::new(15.0, -8.0);
        hist.push(EditAction::MoveSprite {
            sprite_id: 1,
            before_offset: Vec2f::ZERO,
            after_offset: Vec2f::new(15.0, -8.0),
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.sprites[0].offset, Vec2f::ZERO);
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.sprites[0].offset, Vec2f::new(15.0, -8.0));

        let deleted = scene.sprites.remove(0);
        hist.push(EditAction::DeleteSprite {
            index: 0,
            sprite: deleted,
        });
        assert!(scene.sprites.is_empty());
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.sprites.len(), 1);
        hist.redo(&mut scene, &mut clips, 3.0);
        assert!(scene.sprites.is_empty());

        // 5. Add / Erase Stroke
        let st = Stroke2D {
            ink: None,
            id: 1,
            bone_id: None,
            character_id: None,
            color: ColorRgba::rgb(255, 0, 0),
            thickness: 4.0,
            points: vec![Vec2f::ZERO, Vec2f::new(10.0, 10.0)],
            z_order: 1,
        };
        scene.strokes.push(st.clone());
        hist.push(EditAction::AddStroke { stroke: st.clone() });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert!(scene.strokes.is_empty());
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.strokes.len(), 1);

        let changes = vec![
            (0, Vec2f::ZERO, Vec2f::ONE),
            (1, st.points[1], Vec2f::new(11., 11.)),
        ];
        scene.strokes[0].points = changes.iter().map(|c| c.2).collect();
        hist.push(EditAction::MoveNode { id: 1, changes });
        hist.undo(&mut scene, &mut clips, 3.);
        assert_eq!(scene.strokes[0].points, st.points);
        hist.redo(&mut scene, &mut clips, 3.);
        assert_eq!(scene.strokes[0].points, [Vec2f::ONE, Vec2f::new(11., 11.)]);
        let erased = vec![(0, scene.strokes.remove(0))];
        hist.push(EditAction::EraseStrokes { removed: erased });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.strokes.len(), 1);

        // 6. Upsert / Delete Keyframe
        let kf1 = Keyframe::capture(&scene.characters[0], 0.5, Easing::Smooth);
        clips
            .entry(1)
            .or_insert_with(|| AnimationClip::new("T", 3.0))
            .upsert_keyframe(kf1.clone());
        hist.push(EditAction::UpsertKeyframe {
            char_id: 1,
            prev: None,
            next: kf1.clone(),
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert!(clips[&1].keyframes.is_empty());
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_eq!(clips[&1].keyframes.len(), 1);

        let del_kf = clips.get_mut(&1).unwrap().keyframes.remove(0);
        hist.push(EditAction::DeleteKeyframe {
            char_id: 1,
            index: 0,
            keyframe: del_kf,
        });
        assert!(clips[&1].keyframes.is_empty());
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(clips[&1].keyframes.len(), 1);
    }

    #[test]
    fn history_caps_stack_and_clears_redo_on_new_push() {
        let mut hist = History::with_capacity(100);
        for i in 0..130 {
            hist.push(EditAction::MoveSprite {
                sprite_id: i,
                before_offset: Vec2f::ZERO,
                after_offset: Vec2f::new(1.0, 0.0),
            });
        }
        assert_eq!(hist.undo_len(), 100);

        let mut scene = demo_scene();
        let mut clips = BTreeMap::new();
        assert!(hist.undo(&mut scene, &mut clips, 3.0).is_some());
        assert!(hist.can_redo());
        hist.push(EditAction::MoveSprite {
            sprite_id: 999,
            before_offset: Vec2f::ZERO,
            after_offset: Vec2f::new(2.0, 0.0),
        });
        assert!(!hist.can_redo());
    }

    #[test]
    fn set_sprite_mesh_undo_redo_round_trip() {
        use crate::mesh2d::{auto_bind_weights, SpriteMesh};

        let mut scene = demo_scene();
        let mut clips = BTreeMap::new();
        let mut hist = History::default();

        let sp = SpriteLayer {
            id: 42,
            name: "Cape".into(),
            path: "cape.png".into(),
            bone_id: Some(2),
            character_id: Some(1),
            offset: Vec2f::ZERO,
            rotation: 0.0,
            scale: 1.0,
            flip_x: false,
            opacity: 1.0,
            visible: true,
            z_order: 2,
            mesh: None,
        };
        let mut mesh = SpriteMesh::generate_grid(4, 4);
        auto_bind_weights(
            &mut mesh,
            &sp,
            (100.0, 120.0),
            &scene.characters[0],
            &[2, 3],
            40.0,
        );
        scene.sprites.push(sp);

        // Auto-Bind: None -> Some(mesh)
        scene.sprites[0].mesh = Some(mesh.clone());
        hist.push(EditAction::SetSpriteMesh {
            sprite_id: 42,
            before: None,
            after: Some(mesh.clone()),
        });
        assert!(scene.sprites[0].mesh.is_some());

        // Undo reverts to rigid quad (None)
        assert_eq!(
            hist.undo(&mut scene, &mut clips, 3.0),
            Some("set sprite mesh")
        );
        assert!(scene.sprites[0].mesh.is_none());

        // Redo restores exact mesh
        assert_eq!(
            hist.redo(&mut scene, &mut clips, 3.0),
            Some("set sprite mesh")
        );
        let restored = scene.sprites[0].mesh.as_ref().expect("mesh restored");
        assert_eq!(restored.cols, 4);
        assert_eq!(restored.rows, 4);
        assert_eq!(restored.vertices.len(), mesh.vertices.len());
        assert_eq!(restored.indices.len(), mesh.indices.len());

        // Remove Mesh: Some(mesh) -> None
        let prev = scene.sprites[0].mesh.take();
        hist.push(EditAction::SetSpriteMesh {
            sprite_id: 42,
            before: prev,
            after: None,
        });
        assert!(scene.sprites[0].mesh.is_none());
        hist.undo(&mut scene, &mut clips, 3.0);
        assert!(scene.sprites[0].mesh.is_some());
        hist.redo(&mut scene, &mut clips, 3.0);
        assert!(scene.sprites[0].mesh.is_none());
    }

    #[test]
    fn extended_history_restores_camera_place_prop_character_and_bone_dependents() {
        let mut scene = demo_scene();
        let mut clips = BTreeMap::new();
        let mut hist = History::default();

        // Camera undo/redo
        let cam_before = scene.camera.clone();
        let cam_after = Camera2D {
            position: Vec2f::new(40.0, -20.0),
            zoom: 1.5,
        };
        scene.camera = cam_after.clone();
        hist.push(EditAction::SceneCamera {
            before: cam_before.clone(),
            after: cam_after.clone(),
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.camera.zoom, cam_before.zoom);
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.camera.zoom, 1.5);

        // Background/Place undo/redo
        let prev_place = scene.place;
        let prev_bg = scene.bg_image_path.clone();
        scene.apply_place(PlaceKind::NightForest);
        scene.bg_image_path = Some("bg.png".into());
        hist.push(EditAction::ScenePlace {
            before_place: prev_place,
            after_place: PlaceKind::NightForest,
            before_bg: prev_bg,
            after_bg: Some("bg.png".into()),
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(scene.place, prev_place);
        assert!(scene.bg_image_path.is_none());

        // Delete bone restores IK chain dependent reference!
        let ch = &mut scene.characters[0];
        let bone_7 = ch.bone(7).unwrap().clone();
        let reparented: Vec<u32> = ch
            .bones
            .iter()
            .filter(|b| b.parent == Some(7))
            .map(|b| b.id)
            .collect();
        let iks: Vec<IkChain> = ch
            .ik_chains
            .iter()
            .filter(|c| c.upper_id == 7 || c.lower_id == 7)
            .cloned()
            .collect();
        assert_eq!(iks.len(), 1);
        assert!(ch.delete_bone(7));
        assert_eq!(ch.ik_chains.len(), 3);
        hist.push(EditAction::DeleteBone {
            char_id: 1,
            bone: bone_7,
            reparented_children: reparented,
            removed_ik_chains: iks,
            before_meshes: vec![],
        });
        hist.undo(&mut scene, &mut clips, 3.0);
        assert!(scene.characters[0].bone(7).is_some());
        assert_eq!(scene.characters[0].ik_chains.len(), 4);
    }

    #[test]
    fn unique_state_id_fixes_save_undo_different_edit_and_capacity_truncation() {
        let mut scene = demo_scene();
        let mut clips = BTreeMap::new();
        let mut hist = History::with_capacity(100);

        // Build 10 edits and "save"
        for i in 0..10u32 {
            hist.push(EditAction::MoveSprite {
                sprite_id: i,
                before_offset: Vec2f::ZERO,
                after_offset: Vec2f::new(i as f32, 0.0),
            });
        }
        let saved_id = hist.current_state_id();
        assert_eq!(hist.undo_len(), 10);

        // Scenario 1: Save -> Edit -> Undo restores exact clean state
        hist.push(EditAction::MoveSprite {
            sprite_id: 99,
            before_offset: Vec2f::ZERO,
            after_offset: Vec2f::new(5.0, 0.0),
        });
        assert_ne!(hist.current_state_id(), saved_id);
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(hist.current_state_id(), saved_id);

        // Scenario 2: Redo moves away again
        hist.redo(&mut scene, &mut clips, 3.0);
        assert_ne!(hist.current_state_id(), saved_id);
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_eq!(hist.current_state_id(), saved_id);

        // Scenario 3 (INDEPENDENT AUDIT REGRESSION):
        // Save -> Undo 1 -> Different edit => SAME undo_len (10), DIFFERENT state_id (MUST STAY DIRTY!)
        hist.undo(&mut scene, &mut clips, 3.0);
        assert_ne!(hist.current_state_id(), saved_id);
        hist.push(EditAction::MoveSprite {
            sprite_id: 777,
            before_offset: Vec2f::ZERO,
            after_offset: Vec2f::new(42.0, 0.0),
        });
        assert_eq!(hist.undo_len(), 10, "Same history length as saved");
        assert_ne!(
            hist.current_state_id(),
            saved_id,
            "Different edit after undo MUST NOT match saved state identity!"
        );

        // Scenario 4 & 5: Save -> 500 sequential edits past history capacity => bounded + stays dirty
        let cap_saved = hist.current_state_id();
        for i in 0..500u32 {
            hist.push(EditAction::MoveSprite {
                sprite_id: i,
                before_offset: Vec2f::ZERO,
                after_offset: Vec2f::new(1.0, 2.0),
            });
        }
        assert_eq!(hist.undo_len(), 100, "History must remain bounded at 100");
        assert_ne!(hist.current_state_id(), cap_saved);
        // Undo all 100 kept steps -> still cannot accidentally match truncated cap_saved!
        for _ in 0..100 {
            assert!(hist.undo(&mut scene, &mut clips, 3.0).is_some());
        }
        assert_ne!(hist.current_state_id(), cap_saved);

        // Scenario 6: Clear allocates fresh state ID so old saved ID never collides
        let old_id = hist.current_state_id();
        hist.clear();
        assert_ne!(hist.current_state_id(), old_id);
        assert_ne!(hist.current_state_id(), saved_id);
    }
}
