use std::collections::BTreeMap;

use crate::anim::{demo_talk_clip, AnimationClip, Easing, Keyframe};
use crate::lipsync::generate_text_lipsync;
use crate::model::{
    preset_dada, preset_ramesh, preset_sita, Camera2D, ColorRgba, Expression, MouthShape,
    PlaceKind, Prop, PropKind, Scene, Vec2f,
};
use crate::story::{StoryFile, StoryShot};

/// Built-in 2-shot "Jungle Dhaba" Hindi Kahani showcase story (kept separate from core engine modules).
pub fn demo_jungle_dhaba_story() -> StoryFile {
    let mut base_scene = Scene {
        name: "Jungle Dhaba".into(),
        place: PlaceKind::JungleVillage,
        sky_top: ColorRgba::rgb(78, 172, 232),
        sky_bottom: ColorRgba::rgb(218, 244, 210),
        hill_color: ColorRgba::rgb(92, 158, 86),
        ground_color: ColorRgba::rgb(168, 128, 82),
        characters: Vec::new(),
        props: vec![
            Prop {
                id: 1,
                name: "Bamboo Hut".into(),
                kind: PropKind::Hut,
                position: Vec2f::new(275.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(214, 174, 102),
                behind: true,
            },
            Prop {
                id: 2,
                name: "Dhaba Signboard".into(),
                kind: PropKind::Signboard,
                position: Vec2f::new(-245.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(186, 134, 78),
                behind: true,
            },
            Prop {
                id: 3,
                name: "Chulha Fire".into(),
                kind: PropKind::Chulha,
                position: Vec2f::new(-265.0, 183.0),
                scale: 1.05,
                color: ColorRgba::rgb(142, 92, 58),
                behind: true,
            },
            Prop {
                id: 4,
                name: "Handi Pot".into(),
                kind: PropKind::ClayPot,
                position: Vec2f::new(-165.0, 183.0),
                scale: 0.95,
                color: ColorRgba::rgb(172, 86, 46),
                behind: false,
            },
            Prop {
                id: 5,
                name: "Jungle Tree L".into(),
                kind: PropKind::Tree,
                position: Vec2f::new(-375.0, 183.0),
                scale: 1.25,
                color: ColorRgba::rgb(58, 148, 62),
                behind: true,
            },
            Prop {
                id: 6,
                name: "Jungle Bush".into(),
                kind: PropKind::Bush,
                position: Vec2f::new(195.0, 183.0),
                scale: 0.95,
                color: ColorRgba::rgb(72, 162, 70),
                behind: true,
            },
        ],
        camera: Camera2D::default(),
        bg_image_path: None,
        sprites: Vec::new(),
        strokes: Vec::new(),
        show_builtin_shapes: true,
        framing_mode: crate::model::FramingMode::Fit,
        audio_tracks: Vec::new(),
        audio_duration_policy: crate::audio::AudioDurationPolicy::PadToTimeline,
    };

    let mut ramesh = preset_ramesh(1, Vec2f::new(-55.0, 46.0));
    ramesh.scale = 1.02;
    ramesh.bone_mut(4).unwrap().set_rotation_clamped(-2.72);
    ramesh.bone_mut(5).unwrap().set_rotation_clamped(0.55);
    ramesh.bone_mut(6).unwrap().set_rotation_clamped(1.88);
    ramesh.bone_mut(7).unwrap().set_rotation_clamped(-1.15);

    let mut sita = preset_sita(2, Vec2f::new(150.0, 52.0));
    sita.flip_x = true;
    sita.scale = 0.94;
    sita.expression = Expression::Surprised;
    sita.bone_mut(4).unwrap().set_rotation_clamped(-2.75);
    sita.bone_mut(5).unwrap().set_rotation_clamped(0.65);
    sita.bone_mut(6).unwrap().set_rotation_clamped(1.75);
    sita.bone_mut(7).unwrap().set_rotation_clamped(-1.68);

    let mut dada = preset_dada(3, Vec2f::new(315.0, 56.0));
    dada.flip_x = true;
    dada.scale = 0.90;
    dada.expression = Expression::Happy;
    dada.bone_mut(4).unwrap().set_rotation_clamped(-2.78);
    dada.bone_mut(5).unwrap().set_rotation_clamped(0.45);
    dada.bone_mut(6).unwrap().set_rotation_clamped(2.68);
    dada.bone_mut(7).unwrap().set_rotation_clamped(-0.62);

    base_scene.characters = vec![ramesh.clone(), sita.clone(), dada.clone()];

    let mut ramesh_clip1 = demo_talk_clip(&ramesh);
    ramesh_clip1.duration = 2.8;
    for kf in &mut ramesh_clip1.keyframes {
        kf.bone_rotations.insert(4, -2.72);
        kf.bone_rotations.insert(5, 0.55);
    }
    ramesh_clip1.mouth_events =
        generate_text_lipsync("Aaiye aaiye! Jungle Dhaba ka garam khana!", 0.1, 2.5);

    let mut sita_clip1 = AnimationClip::new("Sita React", 2.8);
    let mut sita_p1 = sita.clone();
    sita_p1.mouth_shape = MouthShape::Round;
    let mut sita_p2 = sita_p1.clone();
    sita_p2.bone_mut(3).unwrap().set_rotation_clamped(0.06);
    sita_p2.root_position.y = sita.rest_root_position.y - 3.0;
    sita_p2.blinking = true;
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p1, 0.0, Easing::Smooth));
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p2, 1.35, Easing::Smooth));
    sita_clip1.upsert_keyframe(Keyframe::capture(&sita_p1, 2.8, Easing::Smooth));

    let mut dada_clip1 = AnimationClip::new("Dada Idle", 2.8);
    let mut dada_p2 = dada.clone();
    dada_p2.root_position.y = dada.rest_root_position.y - 2.5;
    dada_p2.bone_mut(3).unwrap().set_rotation_clamped(0.07);
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada, 0.0, Easing::Smooth));
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada_p2, 1.4, Easing::Smooth));
    dada_clip1.upsert_keyframe(Keyframe::capture(&dada, 2.8, Easing::Smooth));

    let mut shot1_clips = BTreeMap::new();
    shot1_clips.insert(1, ramesh_clip1);
    shot1_clips.insert(2, sita_clip1);
    shot1_clips.insert(3, dada_clip1);

    let shot1 = StoryShot {
        name: "Establishing Jungle Dhaba".into(),
        duration: 2.8,
        scene: base_scene.clone(),
        character_clips: shot1_clips,
        camera_start: Camera2D {
            position: Vec2f::new(0.0, -4.0),
            zoom: 0.96,
        },
        camera_end: Camera2D {
            position: Vec2f::new(-35.0, -10.0),
            zoom: 1.12,
        },
        fade_in: 0.35,
        fade_out: 0.25,
        subtitle: Some("आइए आइए! जंगल ढाबा का गरम खाना!".into()),
        audio_tracks: Vec::new(),
    };

    let mut scene2 = base_scene;
    scene2.characters[1].expression = Expression::Happy;
    scene2.characters[1]
        .bone_mut(6)
        .unwrap()
        .set_rotation_clamped(2.45);
    scene2.characters[1]
        .bone_mut(7)
        .unwrap()
        .set_rotation_clamped(-0.55);
    let mut ramesh_clip2 = demo_talk_clip(&ramesh);
    ramesh_clip2.duration = 2.2;
    for kf in &mut ramesh_clip2.keyframes {
        kf.bone_rotations.insert(4, -2.72);
        kf.bone_rotations.insert(5, 0.55);
    }
    ramesh_clip2.mouth_events = generate_text_lipsync("Swad aisa ki yaad rahe!", 0.1, 1.9);
    let mut shot2_clips = BTreeMap::new();
    shot2_clips.insert(1, ramesh_clip2);

    let shot2 = StoryShot {
        name: "Close-up Reaction".into(),
        duration: 2.2,
        scene: scene2,
        character_clips: shot2_clips,
        camera_start: Camera2D {
            position: Vec2f::new(55.0, -28.0),
            zoom: 1.24,
        },
        camera_end: Camera2D {
            position: Vec2f::new(75.0, -32.0),
            zoom: 1.32,
        },
        fade_in: 0.25,
        fade_out: 0.35,
        subtitle: Some("स्वाद ऐसा कि याद रहे!".into()),
        audio_tracks: Vec::new(),
    };

    StoryFile {
        version: 1,
        title: "Jungle Dhaba".into(),
        subtitle_font_path: None,
        audio_tracks: Vec::new(),
        audio_duration_policy: crate::audio::AudioDurationPolicy::PadToTimeline,
        shots: vec![shot1, shot2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jungle_dhaba_story_serializes_and_has_multiple_shots() {
        let story = demo_jungle_dhaba_story();
        assert_eq!(story.shots.len(), 2);
        assert!(story.total_duration() >= 4.0);
        assert!(story.shots[0].subtitle.is_some());
        assert!(story.shots[1].subtitle.is_some());
        let json = serde_json::to_string(&story).expect("serialize story");
        let back: StoryFile = serde_json::from_str(&json).expect("deserialize story");
        assert_eq!(back.title, "Jungle Dhaba");
        assert_eq!(back.shots[0].scene.characters.len(), 3);
        assert_eq!(back.shots[0].subtitle, story.shots[0].subtitle);
        assert_eq!(back.subtitle_font_path, None);
    }
}
