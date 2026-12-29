use std::collections::HashMap;

use crate::mesh2d::{deform_mesh_world, solve_rest_fk_local};
use crate::model::{
    Attachment, Character, ColorRgba, Expression, FramingMode, HairStyle, MouthShape, OutfitKind,
    PlaceKind, Prop, PropKind, Scene, ShapeKind, SpriteLayer, Stroke2D, Vec2f,
};
use crate::rig::{solve_fk, WorldTransform};

/// Screen-space viewport transform shared identically by the live editor and headless MP4 exporter.
#[derive(Debug, Clone, Copy)]
pub struct DrawViewport {
    pub width: f32,
    pub height: f32,
    pub center: Vec2f,
    /// World-to-screen pan offset: `screen = center + (world + pan) * zoom`.
    pub pan: Vec2f,
    pub zoom: f32,
}

impl DrawViewport {
    pub fn to_screen(self, p: Vec2f) -> Vec2f {
        Vec2f::new(
            self.center.x + (p.x + self.pan.x) * self.zoom,
            self.center.y + (p.y + self.pan.y) * self.zoom,
        )
    }

    /// Standard camera framing viewport used by headless MP4 export.
    pub fn for_export(scene: &Scene, width: u32, height: u32) -> Self {
        let mode = if scene.framing_mode == FramingMode::Fit && height > width {
            // Automatically keep portrait/shorts exports properly framed around characters
            // unless the user explicitly selected `Manual` or `Fill`.
            FramingMode::CharacterFocus
        } else {
            scene.framing_mode
        };
        Self::for_export_with_mode(scene, width, height, mode)
    }

    /// Computes an export viewport using an explicit `FramingMode`, preserving aspect ratio.
    pub fn for_export_with_mode(scene: &Scene, width: u32, height: u32, mode: FramingMode) -> Self {
        let wf = width as f32;
        let hf = height as f32;
        let fit_zoom = (wf / 860.0).min(hf / 500.0);
        let fill_zoom = (wf / 860.0).max(hf / 500.0);

        match mode {
            FramingMode::Manual => Self {
                width: wf,
                height: hf,
                center: Vec2f::new(wf * 0.5, hf * 0.5),
                pan: Vec2f::new(-scene.camera.position.x, -scene.camera.position.y),
                zoom: scene.camera.zoom.max(0.2),
            },
            FramingMode::Fill => Self {
                width: wf,
                height: hf,
                center: Vec2f::new(wf * 0.5, hf * 0.54),
                pan: Vec2f::new(-scene.camera.position.x, -scene.camera.position.y),
                zoom: (fill_zoom * scene.camera.zoom).max(0.2),
            },
            FramingMode::CharacterFocus => {
                if let Some((min_x, min_y, max_x, max_y)) = characters_world_bounds(scene) {
                    let bw = (max_x - min_x).max(160.0);
                    let bh = (max_y - min_y).max(260.0);
                    let pad_w = bw * 1.28;
                    let pad_h = bh * 1.38;
                    let zx = wf / pad_w;
                    let zy = hf / pad_h;
                    // On tall portrait outputs, prioritize keeping characters prominent (~58-68% width/height)
                    let base = zx.min(zy);
                    let cx = (min_x + max_x) * 0.5 + scene.camera.position.x * 0.15;
                    let cy = (min_y + max_y) * 0.5 + scene.camera.position.y * 0.15;
                    Self {
                        width: wf,
                        height: hf,
                        center: Vec2f::new(wf * 0.5, hf * 0.52),
                        pan: Vec2f::new(-cx, -cy),
                        zoom: (base * scene.camera.zoom).clamp(0.4, 3.2),
                    }
                } else {
                    Self {
                        width: wf,
                        height: hf,
                        center: Vec2f::new(wf * 0.5, hf * 0.54),
                        pan: Vec2f::new(-scene.camera.position.x, -scene.camera.position.y),
                        zoom: (fit_zoom * scene.camera.zoom).max(0.2),
                    }
                }
            }
            FramingMode::Fit => Self {
                width: wf,
                height: hf,
                center: Vec2f::new(wf * 0.5, hf * 0.54),
                pan: Vec2f::new(-scene.camera.position.x, -scene.camera.position.y),
                zoom: (fit_zoom * scene.camera.zoom).max(0.2),
            },
        }
    }
}

/// Computes world-space bounding box `(min_x, min_y, max_x, max_y)` enclosing all characters'
/// actual solved poses (including outstretched hands, head, shoes, and visible speech bubbles)
/// so portrait/shorts framing never clips important body parts unexpectedly.
fn characters_world_bounds(scene: &Scene) -> Option<(f32, f32, f32, f32)> {
    if scene.characters.is_empty() {
        return None;
    }
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for ch in &scene.characters {
        let s = ch.scale.max(0.2);
        // Include conservative base torso/feet/bubble bounds
        min_x = min_x.min(ch.root_position.x - 110.0 * s);
        max_x = max_x.max(ch.root_position.x + 110.0 * s);
        min_y = min_y.min(ch.root_position.y - 245.0 * s);
        max_y = max_y.max(ch.root_position.y + 155.0 * s);

        // Expand using actual FK joint/tip positions so raised/waving hands never clip!
        let world = solve_fk(ch);
        for bone in &ch.bones {
            if let Some(wt) = world.get(&bone.id) {
                let a = wt.transform_point(Vec2f::ZERO);
                let b = wt.tip(bone.length.max(0.0));
                let pad = 18.0 * s;
                min_x = min_x.min(a.x - pad).min(b.x - pad);
                max_x = max_x.max(a.x + pad).max(b.x + pad);
                min_y = min_y.min(a.y - pad).min(b.y - pad);
                max_y = max_y.max(a.y + pad).max(b.y + pad);
            }
        }
    }
    Some((min_x, min_y, max_x, max_y))
}

/// Backend-agnostic 2D draw command emitted in screen-space pixel coordinates.
#[derive(Debug, Clone)]
pub enum DrawCmd {
    VerticalGradient {
        top: ColorRgba,
        bottom: ColorRgba,
    },
    BackgroundCover {
        path: String,
    },
    Rect {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        fill: ColorRgba,
        stroke: Option<(f32, ColorRgba)>,
        radius: f32,
    },
    OrientedRoundedRect {
        center: Vec2f,
        width: f32,
        height: f32,
        radius: f32,
        rotation: f32,
        fill: ColorRgba,
        stroke: Option<(f32, ColorRgba)>,
    },
    Circle {
        center: Vec2f,
        radius: f32,
        fill: Option<ColorRgba>,
        stroke: Option<(f32, ColorRgba)>,
    },
    Ellipse {
        center: Vec2f,
        rx: f32,
        ry: f32,
        fill: ColorRgba,
    },
    TaperedCapsule {
        a: Vec2f,
        r1: f32,
        b: Vec2f,
        r2: f32,
        color: ColorRgba,
    },
    Polygon {
        points: Vec<Vec2f>,
        fill: ColorRgba,
        stroke: Option<(f32, ColorRgba)>,
    },
    Line {
        a: Vec2f,
        b: Vec2f,
        width: f32,
        color: ColorRgba,
    },
    Ink {
        ink: crate::ink::Ink,
        points: Vec<Vec2f>,
        width: f32,
        color: ColorRgba,
    },
    Polyline {
        points: Vec<Vec2f>,
        width: f32,
        color: ColorRgba,
    },
    SpriteQuad {
        path: String,
        corners: [Vec2f; 4],
        opacity: f32,
    },
    TexturedMesh {
        path: String,
        /// `(screen_pos, uv)` pairs in screen pixel coordinates and normalized `[0..1]` UVs.
        vertices: Vec<(Vec2f, Vec2f)>,
        indices: Vec<[u32; 3]>,
        opacity: f32,
    },
    SpeechBubble {
        anchor: Vec2f,
        text: String,
        tail_dir: f32,
        font_size: f32,
    },
}

fn darken(c: ColorRgba, amt: f32) -> ColorRgba {
    let k = (1.0 - amt).clamp(0.0, 1.0);
    ColorRgba::rgba(
        (c.r as f32 * k) as u8,
        (c.g as f32 * k) as u8,
        (c.b as f32 * k) as u8,
        c.a,
    )
}

fn lighten(c: ColorRgba, amt: f32) -> ColorRgba {
    let k = amt.clamp(0.0, 1.0);
    ColorRgba::rgba(
        (c.r as f32 + (255.0 - c.r as f32) * k) as u8,
        (c.g as f32 + (255.0 - c.g as f32) * k) as u8,
        (c.b as f32 + (255.0 - c.b as f32) * k) as u8,
        c.a,
    )
}

fn soft_ink(c: ColorRgba) -> ColorRgba {
    ColorRgba::rgba(
        c.r.saturating_add(16),
        c.g.saturating_add(10),
        c.b.saturating_add(10),
        c.a,
    )
}

fn world_rot_with_flip(wt: WorldTransform) -> f32 {
    if wt.flip_x {
        std::f32::consts::PI - wt.rotation
    } else {
        wt.rotation
    }
}

fn limb_radii(bone_id: u32, width: f32) -> (f32, f32) {
    match bone_id {
        4 | 6 => (width * 0.56, width * 0.46),
        5 | 7 => (width * 0.55, width * 0.43),
        8 | 10 => (width * 0.56, width * 0.44),
        9 | 11 => (width * 0.53, width * 0.40),
        13..=17 | 19..=23 => (width * 0.52, width * 0.40),
        _ => (width * 0.5, width * 0.5),
    }
}

/// Builds the complete, canonical list of backend-agnostic draw commands for a scene frame.
/// Both the live `egui` viewport (`renderer.rs`) and headless MP4 exporter (`export.rs`)
/// consume this EXACT output — guaranteeing 100% preview/export parity.
#[allow(dead_code)]
pub fn build_scene_draw_list(scene: &Scene, time_sec: f32, vp: &DrawViewport) -> Vec<DrawCmd> {
    build_scene_draw_list_with_sizes(scene, time_sec, vp, |_| None)
}

/// Same as `build_scene_draw_list`, with a caller-supplied image dimension lookup so
/// skinned `DrawCmd::TexturedMesh` vertices are emitted in exact pixel-accurate screen space.
pub fn build_scene_draw_list_with_sizes<F>(
    scene: &Scene,
    time_sec: f32,
    vp: &DrawViewport,
    sprite_size_fn: F,
) -> Vec<DrawCmd>
where
    F: Fn(&str) -> Option<(f32, f32)>,
{
    let mut cmds = Vec::with_capacity(256);

    // 1. Place background & sky
    emit_background(&mut cmds, scene, vp, time_sec);

    // 2. Optional user-imported custom background image
    if let Some(ref bg_path) = scene.bg_image_path {
        if !bg_path.trim().is_empty() {
            cmds.push(DrawCmd::BackgroundCover {
                path: bg_path.trim().to_string(),
            });
        }
    }

    // 3. Props behind characters
    for prop in &scene.props {
        if prop.behind {
            emit_prop(&mut cmds, prop, vp, time_sec);
        }
    }

    // 4. Solve FK once per character
    let mut char_worlds: HashMap<u32, HashMap<u32, WorldTransform>> = HashMap::new();
    for ch in &scene.characters {
        char_worlds.insert(ch.id, solve_fk(ch));
    }

    // 5. Built-in character bodies, shadows, outfits, heads, expressions & speech bubbles
    if scene.show_builtin_shapes {
        for ch in &scene.characters {
            let sp = vp.to_screen(Vec2f::new(
                ch.root_position.x,
                ch.root_position.y + 139.0 * ch.scale,
            ));
            cmds.push(DrawCmd::Ellipse {
                center: sp,
                rx: 56.0 * vp.zoom * ch.scale,
                ry: 9.5 * vp.zoom * ch.scale,
                fill: ColorRgba::rgba(16, 36, 18, 72),
            });
        }

        for ch in &scene.characters {
            if let Some(world) = char_worlds.get(&ch.id) {
                emit_character(&mut cmds, ch, world, vp);
                if ch.show_bubble && !ch.speech_text.trim().is_empty() {
                    emit_speech_bubble(&mut cmds, ch, world, vp);
                }
            }
        }
    }

    // 6. Sorted visible custom PNG/JPG cutout sprites (world or bone-attached, rigid or skinned mesh)
    let mut sprites_sorted: Vec<&SpriteLayer> =
        scene.sprites.iter().filter(|s| s.visible).collect();
    sprites_sorted.sort_by_key(|s| s.z_order);
    let mut rest_fk_cache: HashMap<u32, HashMap<u32, WorldTransform>> = HashMap::new();
    for sprite in sprites_sorted {
        emit_sprite_quad(
            &mut cmds,
            scene,
            sprite,
            &char_worlds,
            &mut rest_fk_cache,
            vp,
            &sprite_size_fn,
        );
    }

    // 7. Sorted freehand Grease Pencil strokes (world or bone-attached)
    let mut strokes_sorted: Vec<&Stroke2D> = scene.strokes.iter().collect();
    strokes_sorted.sort_by_key(|s| s.z_order);
    for stroke in strokes_sorted {
        emit_stroke(&mut cmds, stroke, &char_worlds, vp);
    }

    // 8. Props in front of characters
    for prop in &scene.props {
        if !prop.behind {
            emit_prop(&mut cmds, prop, vp, time_sec);
        }
    }

    // 9. Foreground overhanging jungle canopy in top corners (for cinematic depth)
    if scene.place == PlaceKind::JungleVillage && scene.bg_image_path.is_none() {
        let leaf_dark = ColorRgba::rgb(34, 92, 42);
        let leaf_mid = ColorRgba::rgb(52, 128, 52);
        let leaf_hi = ColorRgba::rgb(96, 174, 68);
        for (fx, fy, fr) in [
            (-420.0_f32, -235.0, 88.0),
            (-340.0, -255.0, 74.0),
            (-445.0, -165.0, 62.0),
            (420.0, -235.0, 88.0),
            (340.0, -255.0, 74.0),
            (445.0, -165.0, 62.0),
        ] {
            let lp = vp.to_screen(Vec2f::new(fx, fy));
            let sgn = if fx < 0.0 { 1.0 } else { -1.0 };
            cmds.push(DrawCmd::Circle {
                center: lp,
                radius: fr * vp.zoom,
                fill: Some(leaf_dark),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(lp.x + sgn * 10.0 * vp.zoom, lp.y + 8.0 * vp.zoom),
                radius: fr * 0.68 * vp.zoom,
                fill: Some(leaf_mid),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(lp.x + sgn * 18.0 * vp.zoom, lp.y + 14.0 * vp.zoom),
                radius: fr * 0.34 * vp.zoom,
                fill: Some(leaf_hi),
                stroke: None,
            });
        }
    }

    cmds
}

fn emit_background(cmds: &mut Vec<DrawCmd>, scene: &Scene, vp: &DrawViewport, time_sec: f32) {
    cmds.push(DrawCmd::VerticalGradient {
        top: scene.sky_top,
        bottom: scene.sky_bottom,
    });
    let ground_y = vp.to_screen(Vec2f::new(0.0, 183.0)).y;

    match scene.place {
        PlaceKind::SunnyPark => {
            let sun = vp.to_screen(Vec2f::new(260.0, -185.0));
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 52.0 * vp.zoom,
                fill: Some(ColorRgba::rgba(255, 244, 150, 110)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 36.0 * vp.zoom,
                fill: Some(ColorRgba::rgb(255, 224, 92)),
                stroke: None,
            });
            emit_cloud(cmds, vp, Vec2f::new(-240.0, -165.0), 1.0);
            emit_cloud(cmds, vp, Vec2f::new(70.0, -145.0), 0.78);
            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(Vec2f::new(-190.0, 395.0)),
                radius: 290.0 * vp.zoom,
                fill: Some(scene.hill_color),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(Vec2f::new(240.0, 425.0)),
                radius: 260.0 * vp.zoom,
                fill: Some(scene.hill_color),
                stroke: None,
            });
        }
        PlaceKind::JungleVillage => {
            let sun = vp.to_screen(Vec2f::new(-180.0, -145.0));
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 95.0 * vp.zoom,
                fill: Some(ColorRgba::rgba(255, 244, 178, 42)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 48.0 * vp.zoom,
                fill: Some(ColorRgba::rgba(255, 248, 200, 125)),
                stroke: None,
            });

            let drift = (time_sec * 6.0).sin() * 14.0;
            emit_cloud(cmds, vp, Vec2f::new(-120.0 + drift, -175.0), 0.92);
            emit_cloud(cmds, vp, Vec2f::new(190.0 - drift * 0.6, -155.0), 0.78);
            emit_cloud(cmds, vp, Vec2f::new(-330.0 + drift * 0.4, -135.0), 0.62);

            // Layer 1: Far misty jungle forest silhouette
            let far_col = ColorRgba::rgba(116, 178, 144, 170);
            for (fx, fy, fr) in [
                (-410.0, 112.0, 96.0),
                (-305.0, 88.0, 108.0),
                (-195.0, 108.0, 92.0),
                (-85.0, 92.0, 106.0),
                (35.0, 108.0, 94.0),
                (145.0, 90.0, 110.0),
                (260.0, 104.0, 96.0),
                (370.0, 92.0, 108.0),
            ] {
                cmds.push(DrawCmd::Circle {
                    center: vp.to_screen(Vec2f::new(fx, fy)),
                    radius: fr * vp.zoom,
                    fill: Some(far_col),
                    stroke: None,
                });
            }

            // Layer 2: Midground lush canopy with sunlit upper crests
            let mid_dark = ColorRgba::rgb(52, 118, 62);
            let mid_lit = ColorRgba::rgb(82, 156, 74);
            for (tx, ty, tr) in [
                (-370.0, 130.0, 92.0),
                (-235.0, 148.0, 74.0),
                (-90.0, 145.0, 78.0),
                (65.0, 140.0, 86.0),
                (200.0, 145.0, 80.0),
                (345.0, 128.0, 96.0),
            ] {
                let c = vp.to_screen(Vec2f::new(tx, ty));
                cmds.push(DrawCmd::Circle {
                    center: c,
                    radius: tr * vp.zoom,
                    fill: Some(mid_dark),
                    stroke: None,
                });
                cmds.push(DrawCmd::Circle {
                    center: Vec2f::new(c.x - 8.0 * vp.zoom, c.y - 16.0 * vp.zoom),
                    radius: tr * 0.72 * vp.zoom,
                    fill: Some(mid_lit),
                    stroke: None,
                });
            }

            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(Vec2f::new(-220.0, 410.0)),
                radius: 290.0 * vp.zoom,
                fill: Some(scene.hill_color),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(Vec2f::new(260.0, 425.0)),
                radius: 280.0 * vp.zoom,
                fill: Some(scene.hill_color),
                stroke: None,
            });

            // Golden diagonal sunlight rays
            for (ox, spread) in [(-310.0_f32, 72.0), (-110.0, 62.0), (120.0, 70.0)] {
                cmds.push(DrawCmd::Polygon {
                    points: vec![
                        vp.to_screen(Vec2f::new(ox, -280.0)),
                        vp.to_screen(Vec2f::new(ox + spread, -280.0)),
                        vp.to_screen(Vec2f::new(ox + spread + 185.0, 210.0)),
                        vp.to_screen(Vec2f::new(ox + 125.0, 210.0)),
                    ],
                    fill: ColorRgba::rgba(255, 248, 198, 26),
                    stroke: None,
                });
            }

            // Floating sunlit dust motes
            for i in 0..10 {
                let mx = -320.0 + (i as f32 * 73.0) + (time_sec * 1.1 + i as f32).sin() * 14.0;
                let my =
                    -90.0 + ((i * 53) % 210) as f32 - ((time_sec * 8.0 + i as f32 * 11.0) % 24.0);
                cmds.push(DrawCmd::Circle {
                    center: vp.to_screen(Vec2f::new(mx, my)),
                    radius: (2.2 + (i % 2) as f32 * 1.2) * vp.zoom,
                    fill: Some(ColorRgba::rgba(255, 250, 210, 120)),
                    stroke: None,
                });
            }

            // Grass border + tufts
            cmds.push(DrawCmd::Rect {
                x0: 0.0,
                y0: ground_y - 12.0 * vp.zoom,
                x1: vp.width,
                y1: ground_y + 2.0 * vp.zoom,
                fill: ColorRgba::rgb(78, 148, 58),
                stroke: None,
                radius: 0.0,
            });
            cmds.push(DrawCmd::Rect {
                x0: 0.0,
                y0: ground_y - 12.0 * vp.zoom,
                x1: vp.width,
                y1: ground_y - 7.0 * vp.zoom,
                fill: ColorRgba::rgb(112, 184, 72),
                stroke: None,
                radius: 0.0,
            });
            for gx in (-420..440).step_by(38) {
                let tp = vp.to_screen(Vec2f::new(gx as f32, 180.0));
                cmds.push(DrawCmd::Polygon {
                    points: vec![
                        Vec2f::new(tp.x - 6.0 * vp.zoom, tp.y),
                        Vec2f::new(tp.x, tp.y - 14.0 * vp.zoom),
                        Vec2f::new(tp.x + 5.0 * vp.zoom, tp.y),
                    ],
                    fill: ColorRgba::rgb(92, 168, 62),
                    stroke: None,
                });
            }
        }
        PlaceKind::SunsetCity => {
            let sun = vp.to_screen(Vec2f::new(0.0, 120.0));
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 90.0 * vp.zoom,
                fill: Some(ColorRgba::rgba(255, 200, 110, 95)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: sun,
                radius: 62.0 * vp.zoom,
                fill: Some(ColorRgba::rgb(255, 198, 92)),
                stroke: None,
            });
            let win_col = ColorRgba::rgba(255, 232, 138, 190);
            for (bx, bw, bh) in [
                (-380.0, 95.0, 210.0),
                (-270.0, 80.0, 260.0),
                (-175.0, 100.0, 180.0),
                (-60.0, 110.0, 290.0),
                (65.0, 85.0, 220.0),
                (165.0, 105.0, 275.0),
                (285.0, 95.0, 195.0),
            ] {
                let p0 = vp.to_screen(Vec2f::new(bx, 183.0 - bh));
                let p1 = vp.to_screen(Vec2f::new(bx + bw, 183.0));
                cmds.push(DrawCmd::Rect {
                    x0: p0.x,
                    y0: p0.y,
                    x1: p1.x,
                    y1: p1.y,
                    fill: scene.hill_color,
                    stroke: None,
                    radius: 0.0,
                });
                let mut wy = 183.0 - bh + 22.0;
                while wy < 160.0 {
                    let mut wx = bx + 14.0;
                    while wx < bx + bw - 22.0 {
                        let w0 = vp.to_screen(Vec2f::new(wx, wy));
                        let w1 = vp.to_screen(Vec2f::new(wx + 12.0, wy + 16.0));
                        cmds.push(DrawCmd::Rect {
                            x0: w0.x,
                            y0: w0.y,
                            x1: w1.x,
                            y1: w1.y,
                            fill: win_col,
                            stroke: None,
                            radius: 0.0,
                        });
                        wx += 24.0;
                    }
                    wy += 28.0;
                }
            }
        }
        PlaceKind::NightForest => {
            for (i, (sx, sy)) in [
                (-350.0, -210.0),
                (-260.0, -150.0),
                (-180.0, -225.0),
                (-90.0, -170.0),
                (-20.0, -215.0),
                (50.0, -180.0),
                (140.0, -220.0),
                (220.0, -160.0),
                (310.0, -205.0),
                (360.0, -135.0),
                (-310.0, -105.0),
                (190.0, -110.0),
            ]
            .into_iter()
            .enumerate()
            {
                cmds.push(DrawCmd::Circle {
                    center: vp.to_screen(Vec2f::new(sx, sy)),
                    radius: if i % 3 == 0 { 2.8 } else { 1.9 } * vp.zoom,
                    fill: Some(ColorRgba::rgb(255, 250, 210)),
                    stroke: None,
                });
            }
            let moon = vp.to_screen(Vec2f::new(260.0, -175.0));
            cmds.push(DrawCmd::Circle {
                center: moon,
                radius: 42.0 * vp.zoom,
                fill: Some(ColorRgba::rgba(220, 236, 255, 70)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: moon,
                radius: 28.0 * vp.zoom,
                fill: Some(ColorRgba::rgb(245, 242, 210)),
                stroke: None,
            });
            for tx in [-340.0, -240.0, -130.0, -20.0, 90.0, 210.0, 320.0] {
                cmds.push(DrawCmd::Polygon {
                    points: vec![
                        vp.to_screen(Vec2f::new(tx, -30.0)),
                        vp.to_screen(Vec2f::new(tx - 58.0, 183.0)),
                        vp.to_screen(Vec2f::new(tx + 58.0, 183.0)),
                    ],
                    fill: scene.hill_color,
                    stroke: None,
                });
            }
        }
        PlaceKind::Classroom => {
            let b0 = vp.to_screen(Vec2f::new(-220.0, -130.0));
            let b1 = vp.to_screen(Vec2f::new(220.0, 45.0));
            let pad = 10.0 * vp.zoom;
            cmds.push(DrawCmd::Rect {
                x0: b0.x - pad,
                y0: b0.y - pad,
                x1: b1.x + pad,
                y1: b1.y + pad,
                fill: ColorRgba::rgb(132, 86, 48),
                stroke: None,
                radius: 4.0 * vp.zoom,
            });
            cmds.push(DrawCmd::Rect {
                x0: b0.x,
                y0: b0.y,
                x1: b1.x,
                y1: b1.y,
                fill: ColorRgba::rgb(42, 92, 64),
                stroke: None,
                radius: 2.0 * vp.zoom,
            });
            let w0 = vp.to_screen(Vec2f::new(-900.0, 160.0));
            let w1 = vp.to_screen(Vec2f::new(900.0, 183.0));
            cmds.push(DrawCmd::Rect {
                x0: w0.x,
                y0: w0.y,
                x1: w1.x,
                y1: w1.y,
                fill: scene.hill_color,
                stroke: None,
                radius: 0.0,
            });
        }
        PlaceKind::Studio => {
            cmds.push(DrawCmd::Ellipse {
                center: vp.to_screen(Vec2f::new(0.0, 40.0)),
                rx: 420.0 * vp.zoom,
                ry: 220.0 * vp.zoom,
                fill: ColorRgba::rgba(255, 255, 255, 90),
            });
        }
    }

    // Ground plane
    cmds.push(DrawCmd::Rect {
        x0: 0.0,
        y0: ground_y,
        x1: vp.width,
        y1: vp.height,
        fill: scene.ground_color,
        stroke: None,
        radius: 0.0,
    });
    let edge = ColorRgba::rgb(
        scene.ground_color.r.saturating_sub(24),
        scene.ground_color.g.saturating_sub(24),
        scene.ground_color.b.saturating_sub(24),
    );
    cmds.push(DrawCmd::Rect {
        x0: 0.0,
        y0: ground_y,
        x1: vp.width,
        y1: ground_y + 3.0 * vp.zoom,
        fill: edge,
        stroke: None,
        radius: 0.0,
    });

    if scene.place == PlaceKind::JungleVillage {
        cmds.push(DrawCmd::Rect {
            x0: 0.0,
            y0: ground_y + 26.0 * vp.zoom,
            x1: vp.width,
            y1: vp.height,
            fill: darken(scene.ground_color, 0.14),
            stroke: None,
            radius: 0.0,
        });
        let peb = darken(scene.ground_color, 0.22);
        for (px, py, rx) in [
            (-360.0, 200.0, 10.0),
            (-210.0, 212.0, 7.0),
            (-60.0, 204.0, 9.0),
            (85.0, 214.0, 8.0),
            (225.0, 202.0, 11.0),
            (355.0, 216.0, 7.0),
        ] {
            cmds.push(DrawCmd::Ellipse {
                center: vp.to_screen(Vec2f::new(px, py)),
                rx: rx * vp.zoom,
                ry: rx * 0.42 * vp.zoom,
                fill: peb,
            });
        }
    }
}

fn emit_cloud(cmds: &mut Vec<DrawCmd>, vp: &DrawViewport, pos: Vec2f, s: f32) {
    let c = ColorRgba::rgba(255, 255, 255, 232);
    let k = s * vp.zoom;
    let p = vp.to_screen(pos);
    cmds.push(DrawCmd::Circle {
        center: p,
        radius: 26.0 * k,
        fill: Some(c),
        stroke: None,
    });
    cmds.push(DrawCmd::Circle {
        center: Vec2f::new(p.x - 24.0 * k, p.y + 8.0 * k),
        radius: 20.0 * k,
        fill: Some(c),
        stroke: None,
    });
    cmds.push(DrawCmd::Circle {
        center: Vec2f::new(p.x + 24.0 * k, p.y + 8.0 * k),
        radius: 22.0 * k,
        fill: Some(c),
        stroke: None,
    });
    cmds.push(DrawCmd::OrientedRoundedRect {
        center: Vec2f::new(p.x, p.y + 16.0 * k),
        width: 56.0 * k,
        height: 22.0 * k,
        radius: 8.0 * k,
        rotation: 0.0,
        fill: c,
        stroke: None,
    });
}

fn emit_steam(cmds: &mut Vec<DrawCmd>, x: f32, y: f32, s: f32, time_sec: f32) {
    for i in 0..4 {
        let phase = (time_sec * 0.85 + i as f32 * 0.25) % 1.0;
        let rise = phase * 68.0 * s;
        let sway = (phase * std::f32::consts::TAU + i as f32 * 1.6).sin() * 10.0 * s;
        let alpha = ((1.0 - phase) * 145.0) as u8;
        let r = (8.0 + phase * 14.0) * s;
        cmds.push(DrawCmd::Circle {
            center: Vec2f::new(x + sway, y - rise),
            radius: r,
            fill: Some(ColorRgba::rgba(255, 255, 255, alpha)),
            stroke: None,
        });
    }
}

fn emit_prop(cmds: &mut Vec<DrawCmd>, prop: &Prop, vp: &DrawViewport, time_sec: f32) {
    let p = vp.to_screen(prop.position);
    let (x, y) = (p.x, p.y);
    let s = prop.scale * vp.zoom;
    let outline = soft_ink(ColorRgba::rgb(42, 34, 48));

    match prop.kind {
        PropKind::Tree => {
            cmds.push(DrawCmd::TaperedCapsule {
                a: Vec2f::new(x, y - 4.0 * s),
                r1: 18.0 * s,
                b: Vec2f::new(x, y - 108.0 * s),
                r2: 11.0 * s,
                color: outline,
            });
            cmds.push(DrawCmd::TaperedCapsule {
                a: Vec2f::new(x, y - 4.0 * s),
                r1: 15.5 * s,
                b: Vec2f::new(x, y - 108.0 * s),
                r2: 8.8 * s,
                color: ColorRgba::rgb(122, 80, 48),
            });
            cmds.push(DrawCmd::TaperedCapsule {
                a: Vec2f::new(x - 4.0 * s, y - 8.0 * s),
                r1: 6.0 * s,
                b: Vec2f::new(x - 3.0 * s, y - 100.0 * s),
                r2: 3.0 * s,
                color: ColorRgba::rgb(154, 108, 66),
            });
            let leaf_dark = darken(prop.color, 0.24);
            let leaf_hi = lighten(prop.color, 0.24);
            for (dx, dy, r) in [
                (-42.0, -98.0, 38.0),
                (42.0, -98.0, 38.0),
                (0.0, -110.0, 48.0),
                (-22.0, -138.0, 42.0),
                (24.0, -136.0, 40.0),
            ] {
                cmds.push(DrawCmd::Circle {
                    center: Vec2f::new(x + dx * s, y + dy * s),
                    radius: r * s,
                    fill: Some(leaf_dark),
                    stroke: None,
                });
            }
            for (dx, dy, r) in [
                (-38.0, -104.0, 32.0),
                (38.0, -104.0, 32.0),
                (0.0, -118.0, 44.0),
                (-20.0, -142.0, 36.0),
                (22.0, -140.0, 34.0),
            ] {
                cmds.push(DrawCmd::Circle {
                    center: Vec2f::new(x + dx * s, y + dy * s),
                    radius: r * s,
                    fill: Some(prop.color),
                    stroke: None,
                });
            }
            for (dx, dy, r) in [
                (-24.0, -152.0, 20.0),
                (6.0, -146.0, 22.0),
                (28.0, -142.0, 14.0),
            ] {
                cmds.push(DrawCmd::Circle {
                    center: Vec2f::new(x + dx * s, y + dy * s),
                    radius: r * s,
                    fill: Some(leaf_hi),
                    stroke: None,
                });
            }
        }
        PropKind::Bush => {
            for (dx, dy, r) in [
                (-28.0, -16.0, 22.0),
                (0.0, -24.0, 28.0),
                (28.0, -16.0, 22.0),
            ] {
                cmds.push(DrawCmd::Circle {
                    center: Vec2f::new(x + dx * s, y + dy * s),
                    radius: r * s,
                    fill: Some(prop.color),
                    stroke: None,
                });
            }
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x - 14.0 * s, y - 22.0 * s),
                radius: 5.0 * s,
                fill: Some(ColorRgba::rgb(255, 112, 148)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x + 18.0 * s, y - 18.0 * s),
                radius: 5.0 * s,
                fill: Some(ColorRgba::rgb(255, 212, 82)),
                stroke: None,
            });
        }
        PropKind::House => {
            cmds.push(DrawCmd::Rect {
                x0: x - 65.0 * s,
                y0: y - 95.0 * s,
                x1: x + 65.0 * s,
                y1: y,
                fill: ColorRgba::rgb(245, 228, 198),
                stroke: Some(((1.8 * s).max(1.0), outline)),
                radius: 2.0,
            });
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 80.0 * s, y - 92.0 * s),
                    Vec2f::new(x, y - 158.0 * s),
                    Vec2f::new(x + 80.0 * s, y - 92.0 * s),
                ],
                fill: prop.color,
                stroke: Some(((1.8 * s).max(1.0), outline)),
            });
            cmds.push(DrawCmd::Rect {
                x0: x - 16.0 * s,
                y0: y - 48.0 * s,
                x1: x + 16.0 * s,
                y1: y,
                fill: ColorRgba::rgb(128, 78, 48),
                stroke: None,
                radius: 3.0,
            });
            for wx in [-50.0, 24.0] {
                cmds.push(DrawCmd::Rect {
                    x0: x + wx * s,
                    y0: y - 72.0 * s,
                    x1: x + (wx + 26.0) * s,
                    y1: y - 46.0 * s,
                    fill: ColorRgba::rgb(154, 212, 248),
                    stroke: Some((1.5, outline)),
                    radius: 2.0,
                });
            }
        }
        PropKind::Hut => {
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 52.0 * s),
                width: 132.0 * s,
                height: 106.0 * s,
                radius: 6.0 * s,
                rotation: 0.0,
                fill: outline,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 52.0 * s),
                width: 128.0 * s,
                height: 102.0 * s,
                radius: 5.0 * s,
                rotation: 0.0,
                fill: ColorRgba::rgb(212, 178, 126),
                stroke: None,
            });
            cmds.push(DrawCmd::Rect {
                x0: x - 62.0 * s,
                y0: y - 102.0 * s,
                x1: x + 62.0 * s,
                y1: y - 82.0 * s,
                fill: ColorRgba::rgba(112, 78, 42, 70),
                stroke: None,
                radius: 0.0,
            });
            for bx in [-48.0, -28.0, 28.0, 48.0] {
                cmds.push(DrawCmd::Rect {
                    x0: x + bx * s - 1.2,
                    y0: y - 102.0 * s,
                    x1: x + bx * s + 1.2,
                    y1: y,
                    fill: ColorRgba::rgba(146, 112, 68, 130),
                    stroke: None,
                    radius: 0.0,
                });
            }
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 34.0 * s),
                width: 40.0 * s,
                height: 68.0 * s,
                radius: 14.0 * s,
                rotation: 0.0,
                fill: ColorRgba::rgb(68, 42, 26),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x, y - 42.0 * s),
                radius: 18.0 * s,
                fill: Some(ColorRgba::rgba(255, 198, 92, 68)),
                stroke: None,
            });
            let roof_col = prop.color;
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 92.0 * s, y - 92.0 * s),
                    Vec2f::new(x, y - 174.0 * s),
                    Vec2f::new(x + 92.0 * s, y - 92.0 * s),
                ],
                fill: outline,
                stroke: None,
            });
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 88.0 * s, y - 94.0 * s),
                    Vec2f::new(x, y - 170.0 * s),
                    Vec2f::new(x + 88.0 * s, y - 94.0 * s),
                ],
                fill: roof_col,
                stroke: None,
            });
            for i in -4..=4 {
                let fx = x + i as f32 * 18.0 * s;
                cmds.push(DrawCmd::Line {
                    a: Vec2f::new(x, y - 166.0 * s),
                    b: Vec2f::new(fx, y - 96.0 * s),
                    width: (2.8 * s).max(1.0),
                    color: darken(roof_col, 0.18),
                });
            }
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 66.0 * s, y - 110.0 * s),
                    Vec2f::new(x, y - 170.0 * s),
                    Vec2f::new(x + 28.0 * s, y - 124.0 * s),
                ],
                fill: ColorRgba::rgba(255, 242, 180, 48),
                stroke: None,
            });
        }
        PropKind::Chulha => {
            let flick = (time_sec * 14.0).sin() * 4.5 * s;
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y + 6.0 * s),
                rx: 82.0 * s + flick,
                ry: 18.0 * s,
                fill: ColorRgba::rgba(255, 152, 42, 65),
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 28.0 * s),
                width: 124.0 * s,
                height: 58.0 * s,
                radius: 9.0 * s,
                rotation: 0.0,
                fill: outline,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 28.0 * s),
                width: 118.0 * s,
                height: 52.0 * s,
                radius: 8.0 * s,
                rotation: 0.0,
                fill: prop.color,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 48.0 * s),
                width: 120.0 * s,
                height: 10.0 * s,
                radius: 4.0 * s,
                rotation: 0.0,
                fill: lighten(prop.color, 0.14),
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 16.0 * s),
                width: 52.0 * s,
                height: 34.0 * s,
                radius: 12.0 * s,
                rotation: 0.0,
                fill: ColorRgba::rgb(42, 24, 18),
                stroke: None,
            });
            cmds.push(DrawCmd::Line {
                a: Vec2f::new(x - 22.0 * s, y - 3.0 * s),
                b: Vec2f::new(x + 22.0 * s, y - 9.0 * s),
                width: 8.4 * s,
                color: ColorRgba::rgb(96, 54, 30),
            });
            cmds.push(DrawCmd::Line {
                a: Vec2f::new(x - 20.0 * s, y - 10.0 * s),
                b: Vec2f::new(x + 20.0 * s, y - 2.0 * s),
                width: 7.6 * s,
                color: ColorRgba::rgb(78, 42, 24),
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x, y - 18.0 * s),
                radius: 34.0 * s + flick * 0.5,
                fill: Some(ColorRgba::rgba(255, 150, 34, 82)),
                stroke: None,
            });
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 18.0 * s, y - 4.0 * s),
                    Vec2f::new(x - 8.0 * s, y - 32.0 * s - flick),
                    Vec2f::new(x + 2.0 * s, y - 16.0 * s),
                    Vec2f::new(x + 12.0 * s, y - 34.0 * s + flick * 0.6),
                    Vec2f::new(x + 19.0 * s, y - 4.0 * s),
                ],
                fill: ColorRgba::rgb(255, 102, 22),
                stroke: None,
            });
            cmds.push(DrawCmd::Polygon {
                points: vec![
                    Vec2f::new(x - 10.0 * s, y - 4.0 * s),
                    Vec2f::new(x, y - 25.0 * s + flick * 0.4),
                    Vec2f::new(x + 10.0 * s, y - 4.0 * s),
                ],
                fill: ColorRgba::rgb(255, 188, 36),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x + flick * 0.12, y - 10.0 * s),
                radius: 7.5 * s,
                fill: Some(ColorRgba::rgb(255, 248, 178)),
                stroke: None,
            });
            let pot_col = ColorRgba::rgb(178, 86, 44);
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y - 70.0 * s),
                rx: 41.0 * s,
                ry: 28.0 * s,
                fill: outline,
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y - 70.0 * s),
                rx: 39.0 * s,
                ry: 26.0 * s,
                fill: darken(pot_col, 0.22),
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x - 3.0 * s, y - 73.0 * s),
                rx: 34.0 * s,
                ry: 22.0 * s,
                fill: pot_col,
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x - 12.0 * s, y - 80.0 * s),
                rx: 12.0 * s,
                ry: 6.0 * s,
                fill: ColorRgba::rgba(255, 214, 178, 72),
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 92.0 * s),
                width: 46.0 * s,
                height: 10.0 * s,
                radius: 4.0 * s,
                rotation: 0.0,
                fill: darken(pot_col, 0.18),
                stroke: None,
            });
            emit_steam(cmds, x, y - 102.0 * s, s * 1.15, time_sec);
        }
        PropKind::ClayPot => {
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y - 24.0 * s),
                rx: 36.0 * s,
                ry: 26.0 * s,
                fill: outline,
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y - 24.0 * s),
                rx: 34.0 * s,
                ry: 24.0 * s,
                fill: prop.color,
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x - 10.0 * s, y - 30.0 * s),
                rx: 12.0 * s,
                ry: 6.0 * s,
                fill: ColorRgba::rgba(255, 255, 255, 58),
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 44.0 * s),
                width: 44.0 * s,
                height: 10.0 * s,
                radius: 4.0 * s,
                rotation: 0.0,
                fill: darken(prop.color, 0.18),
                stroke: None,
            });
            emit_steam(cmds, x, y - 52.0 * s, s * 0.85, time_sec + 0.4);
        }
        PropKind::Signboard => {
            for px in [-52.0, 52.0] {
                cmds.push(DrawCmd::OrientedRoundedRect {
                    center: Vec2f::new(x + px * s, y - 105.0 * s),
                    width: 10.0 * s,
                    height: 210.0 * s,
                    radius: 4.0 * s,
                    rotation: 0.0,
                    fill: outline,
                    stroke: None,
                });
                cmds.push(DrawCmd::OrientedRoundedRect {
                    center: Vec2f::new(x + px * s, y - 105.0 * s),
                    width: 7.0 * s,
                    height: 206.0 * s,
                    radius: 3.0 * s,
                    rotation: 0.0,
                    fill: ColorRgba::rgb(176, 142, 76),
                    stroke: None,
                });
            }
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 165.0 * s),
                width: 162.0 * s,
                height: 58.0 * s,
                radius: 8.0 * s,
                rotation: 0.0,
                fill: outline,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 165.0 * s),
                width: 156.0 * s,
                height: 52.0 * s,
                radius: 6.0 * s,
                rotation: 0.0,
                fill: prop.color,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: Vec2f::new(x, y - 165.0 * s),
                width: 142.0 * s,
                height: 40.0 * s,
                radius: 4.0 * s,
                rotation: 0.0,
                fill: lighten(prop.color, 0.18),
                stroke: None,
            });
            cmds.push(DrawCmd::Line {
                a: Vec2f::new(x - 48.0 * s, y - 168.0 * s),
                b: Vec2f::new(x + 48.0 * s, y - 168.0 * s),
                width: 8.4 * s,
                color: ColorRgba::rgb(96, 48, 22),
            });
            cmds.push(DrawCmd::Line {
                a: Vec2f::new(x - 32.0 * s, y - 154.0 * s),
                b: Vec2f::new(x + 32.0 * s, y - 154.0 * s),
                width: 6.0 * s,
                color: ColorRgba::rgb(138, 72, 34),
            });
        }
        PropKind::Balloon => {
            cmds.push(DrawCmd::Line {
                a: Vec2f::new(x, y),
                b: Vec2f::new(x, y - 72.0 * s),
                width: (2.8 * s).max(1.0),
                color: outline,
            });
            cmds.push(DrawCmd::Ellipse {
                center: Vec2f::new(x, y - 96.0 * s),
                rx: 22.0 * s,
                ry: 27.0 * s,
                fill: prop.color,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x - 7.0 * s, y - 106.0 * s),
                radius: 6.0 * s,
                fill: Some(ColorRgba::rgba(255, 255, 255, 110)),
                stroke: None,
            });
        }
        PropKind::Bench => {
            cmds.push(DrawCmd::Rect {
                x0: x - 54.0 * s,
                y0: y - 28.0 * s,
                x1: x + 54.0 * s,
                y1: y - 20.0 * s,
                fill: prop.color,
                stroke: None,
                radius: 2.0,
            });
            cmds.push(DrawCmd::Rect {
                x0: x - 54.0 * s,
                y0: y - 50.0 * s,
                x1: x + 54.0 * s,
                y1: y - 40.0 * s,
                fill: prop.color,
                stroke: None,
                radius: 2.0,
            });
            for lx in [-42.0, 36.0] {
                cmds.push(DrawCmd::Rect {
                    x0: x + lx * s,
                    y0: y - 48.0 * s,
                    x1: x + (lx + 6.0) * s,
                    y1: y,
                    fill: outline,
                    stroke: None,
                    radius: 0.0,
                });
            }
        }
        PropKind::LampPost => {
            cmds.push(DrawCmd::Rect {
                x0: x - 4.0 * s,
                y0: y - 155.0 * s,
                x1: x + 4.0 * s,
                y1: y,
                fill: ColorRgba::rgb(52, 56, 66),
                stroke: None,
                radius: 0.0,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x, y - 160.0 * s),
                radius: 24.0 * s,
                fill: Some(ColorRgba::rgba(255, 232, 140, 80)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: Vec2f::new(x, y - 160.0 * s),
                radius: 12.0 * s,
                fill: Some(ColorRgba::rgb(255, 242, 168)),
                stroke: None,
            });
        }
    }
}

fn emit_character(
    cmds: &mut Vec<DrawCmd>,
    ch: &Character,
    world: &HashMap<u32, WorldTransform>,
    vp: &DrawViewport,
) {
    let eff_zoom = vp.zoom * ch.scale;

    // Rounded pelvis cap uniting hip & thighs seamlessly under the shirt.
    if let Some(hip_wt) = world.get(&1) {
        let pants = ch.sample_color("pants");
        let ink = soft_ink(ColorRgba::rgb(42, 34, 48));
        let base_stroke = (2.2 * eff_zoom).max(1.1);
        let p = vp.to_screen(hip_wt.transform_point(Vec2f::new(4.0, 0.0)));
        let rot = world_rot_with_flip(*hip_wt);
        cmds.push(DrawCmd::OrientedRoundedRect {
            center: p,
            width: 24.0 * eff_zoom + base_stroke * 1.9,
            height: 60.0 * eff_zoom + base_stroke * 1.9,
            radius: 13.0 * eff_zoom,
            rotation: rot,
            fill: ink,
            stroke: None,
        });
        cmds.push(DrawCmd::OrientedRoundedRect {
            center: p,
            width: 24.0 * eff_zoom,
            height: 60.0 * eff_zoom,
            radius: 11.0 * eff_zoom,
            rotation: rot,
            fill: pants,
            stroke: None,
        });
    }

    #[derive(Clone, Copy)]
    struct DrawItem<'a> {
        bone_id: u32,
        att: &'a Attachment,
        bone_len: f32,
        wt: WorldTransform,
    }

    let limb_group = |bone_id: u32, kind: &ShapeKind| -> Option<(u8, i32, u8)> {
        match (bone_id, kind) {
            (5, ShapeKind::Capsule { .. }) => Some((0, 0, 0)),
            (12, ShapeKind::RoundedRect { .. }) => Some((0, 0, 1)),
            (4, ShapeKind::Capsule { .. }) => Some((0, 0, 2)),
            (7, ShapeKind::Capsule { .. }) => Some((1, 4, 0)),
            (18, ShapeKind::RoundedRect { .. }) => Some((1, 4, 1)),
            (6, ShapeKind::Capsule { .. }) => Some((1, 4, 2)),
            (8, ShapeKind::Capsule { .. }) => Some((2, 1, 0)),
            (9, ShapeKind::Capsule { .. }) => Some((2, 1, 1)),
            (10, ShapeKind::Capsule { .. }) => Some((3, 1, 0)),
            (11, ShapeKind::Capsule { .. }) => Some((3, 1, 1)),
            _ => None,
        }
    };

    enum Entry<'a> {
        Single(DrawItem<'a>),
        LimbGroup(Vec<(u8, DrawItem<'a>)>),
    }

    let mut groups: [Vec<(u8, DrawItem<'_>)>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut group_z = [0_i32, 4, 1, 1];
    let mut entries: Vec<(i32, u8, Entry<'_>)> = Vec::new();

    for bone in &ch.bones {
        if let Some(wt) = world.get(&bone.id) {
            for att in &bone.attachments {
                let item = DrawItem {
                    bone_id: bone.id,
                    att,
                    bone_len: bone.length,
                    wt: *wt,
                };
                if let Some((gid, gz, prio)) = limb_group(bone.id, &att.kind) {
                    group_z[gid as usize] = gz;
                    groups[gid as usize].push((prio, item));
                } else {
                    let sub = if matches!(item.bone_id, 9 | 11) { 2 } else { 1 };
                    entries.push((att.z_order, sub, Entry::Single(item)));
                }
            }
        }
    }

    for (gid, grp) in groups.into_iter().enumerate() {
        if !grp.is_empty() {
            entries.push((group_z[gid], 0, Entry::LimbGroup(grp)));
        }
    }
    entries.sort_by_key(|(z, sub, _)| (*z, *sub));

    for (_, _, entry) in entries {
        match entry {
            Entry::Single(item) => match &item.att.kind {
                ShapeKind::Head { radius } => {
                    emit_head(
                        cmds,
                        item.wt,
                        item.att.offset,
                        *radius,
                        item.att.fill,
                        soft_ink(item.att.stroke),
                        ch,
                        vp,
                        eff_zoom,
                    );
                }
                _ if item.att.name == "Shirt" => {
                    emit_smooth_torso(
                        cmds,
                        item.wt,
                        item.att.fill,
                        soft_ink(item.att.stroke),
                        ch.outfit,
                        vp,
                        eff_zoom,
                    );
                }
                _ if item.att.name.starts_with("Shoe") => {
                    emit_shoe(
                        cmds,
                        item.wt,
                        item.att.offset,
                        item.att.fill,
                        soft_ink(item.att.stroke),
                        vp,
                        eff_zoom,
                    );
                }
                _ => {
                    emit_att_outline(
                        cmds,
                        item.bone_id,
                        item.att,
                        item.bone_len,
                        item.wt,
                        vp,
                        eff_zoom,
                    );
                    emit_att_fill(
                        cmds,
                        item.bone_id,
                        item.att,
                        item.bone_len,
                        item.wt,
                        vp,
                        eff_zoom,
                    );
                }
            },
            Entry::LimbGroup(mut items) => {
                items.sort_by_key(|(p, _)| *p);
                for (_, item) in &items {
                    emit_att_outline(
                        cmds,
                        item.bone_id,
                        item.att,
                        item.bone_len,
                        item.wt,
                        vp,
                        eff_zoom,
                    );
                }
                for (_, item) in &items {
                    emit_att_fill(
                        cmds,
                        item.bone_id,
                        item.att,
                        item.bone_len,
                        item.wt,
                        vp,
                        eff_zoom,
                    );
                }
            }
        }
    }
}

fn emit_att_outline(
    cmds: &mut Vec<DrawCmd>,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    vp: &DrawViewport,
    eff_zoom: f32,
) {
    let base_stroke = (2.3 * eff_zoom).max(1.1);
    let ink = soft_ink(att.stroke);
    match &att.kind {
        ShapeKind::Capsule { width } => {
            let a = vp.to_screen(wt.transform_point(att.offset));
            let b =
                vp.to_screen(wt.transform_point(Vec2f::new(att.offset.x + bone_len, att.offset.y)));
            let (r1, r2) = limb_radii(bone_id, *width);
            let border = (base_stroke * (width / 16.0).clamp(0.65, 1.0)).max(1.0);
            cmds.push(DrawCmd::TaperedCapsule {
                a,
                r1: r1 * eff_zoom + border,
                b,
                r2: r2 * eff_zoom + border,
                color: ink,
            });
        }
        ShapeKind::RoundedRect {
            width,
            height,
            radius,
        } => {
            let c = vp.to_screen(wt.transform_point(att.offset));
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: c,
                width: width * eff_zoom + base_stroke * 1.9,
                height: height * eff_zoom + base_stroke * 1.9,
                radius: radius * eff_zoom + base_stroke * 0.9,
                rotation: world_rot_with_flip(wt),
                fill: ink,
                stroke: None,
            });
        }
        ShapeKind::Circle { radius } => {
            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(wt.transform_point(att.offset)),
                radius: radius * eff_zoom + base_stroke,
                fill: Some(ink),
                stroke: None,
            });
        }
        ShapeKind::Head { .. } => {}
    }
}

fn emit_att_fill(
    cmds: &mut Vec<DrawCmd>,
    bone_id: u32,
    att: &Attachment,
    bone_len: f32,
    wt: WorldTransform,
    vp: &DrawViewport,
    eff_zoom: f32,
) {
    match &att.kind {
        ShapeKind::Capsule { width } => {
            let a = vp.to_screen(wt.transform_point(att.offset));
            let b =
                vp.to_screen(wt.transform_point(Vec2f::new(att.offset.x + bone_len, att.offset.y)));
            let (r1, r2) = limb_radii(bone_id, *width);
            cmds.push(DrawCmd::TaperedCapsule {
                a,
                r1: r1 * eff_zoom,
                b,
                r2: r2 * eff_zoom,
                color: att.fill,
            });
        }
        ShapeKind::RoundedRect {
            width,
            height,
            radius,
        } => {
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: vp.to_screen(wt.transform_point(att.offset)),
                width: width * eff_zoom,
                height: height * eff_zoom,
                radius: radius * eff_zoom,
                rotation: world_rot_with_flip(wt),
                fill: att.fill,
                stroke: None,
            });
        }
        ShapeKind::Circle { radius } => {
            cmds.push(DrawCmd::Circle {
                center: vp.to_screen(wt.transform_point(att.offset)),
                radius: radius * eff_zoom,
                fill: Some(att.fill),
                stroke: None,
            });
        }
        ShapeKind::Head { .. } => {}
    }
}

fn emit_smooth_torso(
    cmds: &mut Vec<DrawCmd>,
    wt: WorldTransform,
    fill: ColorRgba,
    ink: ColorRgba,
    outfit: OutfitKind,
    vp: &DrawViewport,
    eff_zoom: f32,
) {
    let base_stroke = (2.3 * eff_zoom).max(1.1);
    let b = vp.to_screen(wt.transform_point(Vec2f::new(26.0, 0.0)));
    let t = vp.to_screen(wt.transform_point(Vec2f::new(66.0, 0.0)));
    let r_bot = 36.0 * eff_zoom;
    let r_top = 34.0 * eff_zoom;
    let rot = world_rot_with_flip(wt);

    cmds.push(DrawCmd::TaperedCapsule {
        a: b,
        r1: r_bot + base_stroke,
        b: t,
        r2: r_top + base_stroke,
        color: ink,
    });
    cmds.push(DrawCmd::TaperedCapsule {
        a: b,
        r1: r_bot,
        b: t,
        r2: r_top,
        color: fill,
    });
    cmds.push(DrawCmd::TaperedCapsule {
        a: vp.to_screen(wt.transform_point(Vec2f::new(24.0, 9.0))),
        r1: r_bot * 0.66,
        b: vp.to_screen(wt.transform_point(Vec2f::new(62.0, 8.0))),
        r2: r_top * 0.62,
        color: darken(fill, 0.14),
    });
    cmds.push(DrawCmd::TaperedCapsule {
        a: vp.to_screen(wt.transform_point(Vec2f::new(29.0, -4.0))),
        r1: r_bot * 0.78,
        b: vp.to_screen(wt.transform_point(Vec2f::new(68.0, -3.5))),
        r2: r_top * 0.78,
        color: fill,
    });

    match outfit {
        OutfitKind::Casual => {}
        OutfitKind::KurtaDhoti => {
            let h = vp.to_screen(wt.transform_point(Vec2f::new(4.0, 0.0)));
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: h,
                width: 28.0 * eff_zoom + base_stroke * 1.4,
                height: 76.0 * eff_zoom + base_stroke * 1.4,
                radius: 10.0 * eff_zoom,
                rotation: rot,
                fill: ink,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: h,
                width: 26.0 * eff_zoom,
                height: 74.0 * eff_zoom,
                radius: 9.0 * eff_zoom,
                rotation: rot,
                fill,
                stroke: None,
            });
            for fy in [-18.0_f32, 18.0] {
                cmds.push(DrawCmd::Line {
                    a: vp.to_screen(wt.transform_point(Vec2f::new(50.0, fy))),
                    b: vp.to_screen(wt.transform_point(Vec2f::new(-4.0, fy * 1.15))),
                    width: 3.6 * eff_zoom,
                    color: darken(fill, 0.16),
                });
            }
            cmds.push(DrawCmd::Line {
                a: vp.to_screen(wt.transform_point(Vec2f::new(92.0, 0.0))),
                b: vp.to_screen(wt.transform_point(Vec2f::new(48.0, 0.0))),
                width: 6.4 * eff_zoom,
                color: lighten(fill, 0.25),
            });
            for bx in [80.0_f32, 68.0, 56.0] {
                cmds.push(DrawCmd::Circle {
                    center: vp.to_screen(wt.transform_point(Vec2f::new(bx, 0.0))),
                    radius: 2.3 * eff_zoom,
                    fill: Some(ColorRgba::rgb(248, 214, 96)),
                    stroke: None,
                });
            }
        }
        OutfitKind::Saree => {
            let s = vp.to_screen(wt.transform_point(Vec2f::new(4.0, 0.0)));
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: s,
                width: 28.0 * eff_zoom + base_stroke * 1.4,
                height: 76.0 * eff_zoom + base_stroke * 1.4,
                radius: 9.0 * eff_zoom,
                rotation: rot,
                fill: ink,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: s,
                width: 26.0 * eff_zoom,
                height: 74.0 * eff_zoom,
                radius: 8.0 * eff_zoom,
                rotation: rot,
                fill,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: vp.to_screen(wt.transform_point(Vec2f::new(-5.0, 0.0))),
                width: 6.0 * eff_zoom,
                height: 72.0 * eff_zoom,
                radius: 2.5 * eff_zoom,
                rotation: rot,
                fill: ColorRgba::rgb(252, 206, 72),
                stroke: None,
            });
            let a = vp.to_screen(wt.transform_point(Vec2f::new(82.0, -22.0)));
            let b2 = vp.to_screen(wt.transform_point(Vec2f::new(16.0, 27.0)));
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 29.0 * eff_zoom,
                color: ColorRgba::rgb(252, 206, 76),
            });
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 21.0 * eff_zoom,
                color: darken(fill, 0.08),
            });
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 4.0 * eff_zoom,
                color: ColorRgba::rgba(255, 232, 148, 175),
            });
            for ang in [-0.7_f32, -0.35, 0.0, 0.35, 0.7] {
                cmds.push(DrawCmd::Circle {
                    center: vp.to_screen(
                        wt.transform_point(Vec2f::new(88.0 - ang.abs() * 6.0, ang * 20.0)),
                    ),
                    radius: 2.6 * eff_zoom,
                    fill: Some(ColorRgba::rgb(252, 208, 72)),
                    stroke: None,
                });
            }
        }
        OutfitKind::ElderShawl => {
            let a = vp.to_screen(wt.transform_point(Vec2f::new(82.0, -22.0)));
            let b2 = vp.to_screen(wt.transform_point(Vec2f::new(18.0, 22.0)));
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 26.8 * eff_zoom,
                color: ink,
            });
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 24.0 * eff_zoom,
                color: ColorRgba::rgb(172, 118, 178),
            });
            cmds.push(DrawCmd::Line {
                a,
                b: b2,
                width: 6.0 * eff_zoom,
                color: ColorRgba::rgba(255, 232, 168, 180),
            });
        }
    }

    cmds.push(DrawCmd::Ellipse {
        center: vp.to_screen(wt.transform_point(Vec2f::new(68.0, -14.0))),
        rx: 11.0 * eff_zoom,
        ry: 7.0 * eff_zoom,
        fill: ColorRgba::rgba(255, 255, 255, 38),
    });
    cmds.push(DrawCmd::Ellipse {
        center: vp.to_screen(wt.transform_point(Vec2f::new(94.0, 0.0))),
        rx: 17.0 * eff_zoom,
        ry: 8.0 * eff_zoom,
        fill: lighten(fill, 0.55),
    });
}

fn emit_shoe(
    cmds: &mut Vec<DrawCmd>,
    wt: WorldTransform,
    offset: Vec2f,
    fill: ColorRgba,
    ink: ColorRgba,
    vp: &DrawViewport,
    eff_zoom: f32,
) {
    let base_stroke = (2.1 * eff_zoom).max(1.0);
    let c = vp.to_screen(wt.transform_point(offset));
    let rot = world_rot_with_flip(wt);
    cmds.push(DrawCmd::OrientedRoundedRect {
        center: c,
        width: 19.0 * eff_zoom + base_stroke * 1.9,
        height: 38.0 * eff_zoom + base_stroke * 1.9,
        radius: 9.5 * eff_zoom + base_stroke * 0.9,
        rotation: rot,
        fill: ink,
        stroke: None,
    });
    cmds.push(DrawCmd::OrientedRoundedRect {
        center: c,
        width: 19.0 * eff_zoom,
        height: 38.0 * eff_zoom,
        radius: 9.0 * eff_zoom,
        rotation: rot,
        fill,
        stroke: None,
    });
    cmds.push(DrawCmd::OrientedRoundedRect {
        center: vp.to_screen(wt.transform_point(Vec2f::new(offset.x + 6.5, offset.y))),
        width: 5.2 * eff_zoom,
        height: 35.0 * eff_zoom,
        radius: 2.6 * eff_zoom,
        rotation: rot,
        fill: ColorRgba::rgb(248, 248, 250),
        stroke: None,
    });
    cmds.push(DrawCmd::Circle {
        center: vp.to_screen(wt.transform_point(Vec2f::new(offset.x - 3.5, offset.y + 8.0))),
        radius: 3.6 * eff_zoom,
        fill: Some(ColorRgba::rgba(255, 255, 255, 115)),
        stroke: None,
    });
}

#[allow(clippy::too_many_arguments)]
fn emit_head(
    cmds: &mut Vec<DrawCmd>,
    wt: WorldTransform,
    offset: Vec2f,
    radius: f32,
    skin: ColorRgba,
    ink: ColorRgba,
    ch: &Character,
    vp: &DrawViewport,
    eff_zoom: f32,
) {
    let r = radius * eff_zoom;
    let base_stroke = (2.4 * eff_zoom).max(1.2);
    let hp = |up: f32, right: f32| {
        vp.to_screen(wt.transform_point(Vec2f::new(offset.x + up, offset.y + right)))
    };

    if ch.hair_style == HairStyle::Ponytail {
        cmds.push(DrawCmd::Circle {
            center: hp(10.0, -radius * 1.15),
            radius: r * 0.42,
            fill: Some(ch.hair_color),
            stroke: Some((base_stroke, ink)),
        });
    } else if ch.hair_style == HairStyle::Bun {
        cmds.push(DrawCmd::Circle {
            center: hp(24.0, -radius * 1.02),
            radius: r * 0.34,
            fill: Some(ch.hair_color),
            stroke: Some((base_stroke, ink)),
        });
    }

    for sign in [-1.0_f32, 1.0] {
        cmds.push(DrawCmd::Circle {
            center: hp(-2.0, sign * radius * 0.96),
            radius: r * 0.22,
            fill: Some(skin),
            stroke: Some((base_stroke, ink)),
        });
    }

    // Sculpted oval head with soft cel shading
    let rx = r * 1.05;
    let ry = r * 0.96;
    let hc = hp(0.0, 0.0);
    cmds.push(DrawCmd::Ellipse {
        center: hc,
        rx: ry + base_stroke,
        ry: rx + base_stroke,
        fill: ink,
    });
    cmds.push(DrawCmd::Ellipse {
        center: hc,
        rx: ry,
        ry: rx,
        fill: darken(skin, 0.11),
    });
    cmds.push(DrawCmd::Ellipse {
        center: hp(radius * 0.06, -radius * 0.05),
        rx: ry * 0.90,
        ry: rx * 0.90,
        fill: skin,
    });
    cmds.push(DrawCmd::Ellipse {
        center: hp(radius * 0.36, -radius * 0.28),
        rx: r * 0.26,
        ry: r * 0.13,
        fill: ColorRgba::rgba(255, 242, 224, 48),
    });

    // Hair styles
    match ch.hair_style {
        HairStyle::ShortCap | HairStyle::Ponytail | HairStyle::Bun => {
            let pts: Vec<Vec2f> = (0..=16)
                .map(|i| {
                    let a = -1.18 + (i as f32 / 16.0) * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * a.cos() + 10.0, rad * a.sin())
                })
                .collect();
            cmds.push(DrawCmd::Polygon {
                points: pts,
                fill: ch.hair_color,
                stroke: None,
            });
        }
        HairStyle::Spiky => {
            let dome: Vec<Vec2f> = (0..=16)
                .map(|i| {
                    let a = -1.18 + (i as f32 / 16.0) * 2.36;
                    let rad = radius * 1.04;
                    hp(rad * a.cos() + 10.0, rad * a.sin())
                })
                .collect();
            cmds.push(DrawCmd::Polygon {
                points: dome,
                fill: ch.hair_color,
                stroke: None,
            });
            for (b0, tip_h, b1) in [
                (-radius * 0.45, radius * 1.28, -radius * 0.15),
                (-radius * 0.10, radius * 1.42, radius * 0.22),
                (radius * 0.22, radius * 1.26, radius * 0.56),
            ] {
                cmds.push(DrawCmd::Polygon {
                    points: vec![
                        hp(radius * 0.72, b0),
                        hp(tip_h, (b0 + b1) * 0.5),
                        hp(radius * 0.72, b1),
                    ],
                    fill: ch.hair_color,
                    stroke: None,
                });
            }
        }
        HairStyle::Curly => {
            let dome: Vec<Vec2f> = (0..=14)
                .map(|i| {
                    let a = -1.12 + (i as f32 / 14.0) * 2.24;
                    let rad = radius * 0.96;
                    hp(rad * a.cos() + 12.0, rad * a.sin())
                })
                .collect();
            cmds.push(DrawCmd::Polygon {
                points: dome,
                fill: ch.hair_color,
                stroke: None,
            });
            for a in [-0.95_f32, -0.48, 0.0, 0.48, 0.95] {
                cmds.push(DrawCmd::Circle {
                    center: hp(radius * 0.94 * a.cos() + 8.0, radius * 0.94 * a.sin()),
                    radius: r * 0.28,
                    fill: Some(ch.hair_color),
                    stroke: None,
                });
            }
        }
        HairStyle::Cap => {
            let dome: Vec<Vec2f> = (0..=16)
                .map(|i| {
                    let a = -1.22 + (i as f32 / 16.0) * 2.44;
                    let rad = radius * 1.07;
                    hp(rad * a.cos() + 12.0, rad * a.sin())
                })
                .collect();
            cmds.push(DrawCmd::Polygon {
                points: dome,
                fill: ch.hair_color,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: hp(radius * 0.44, radius * 0.55),
                width: 14.0 * eff_zoom,
                height: radius * 1.02 * eff_zoom,
                radius: 6.0 * eff_zoom,
                rotation: world_rot_with_flip(wt),
                fill: ch.hair_color,
                stroke: None,
            });
        }
    }

    // Eyebrows driven by Expression
    let brow_up = radius * 0.40;
    let eye_spread = radius * 0.34;
    let (brow_dy, inner_tilt) = match ch.expression {
        Expression::Normal => (0.0, 0.0),
        Expression::Happy => (2.0, 1.8),
        Expression::Surprised => (6.5, 2.5),
        Expression::Angry => (-3.5, -4.5),
        Expression::Sad => (1.5, 4.0),
    };
    for sign in [-1.0_f32, 1.0] {
        cmds.push(DrawCmd::Line {
            a: hp(
                brow_up + brow_dy + sign * inner_tilt,
                sign * eye_spread - 7.5,
            ),
            b: hp(
                brow_up + brow_dy - sign * inner_tilt,
                sign * eye_spread + 7.5,
            ),
            width: (3.2 * eff_zoom).max(1.8),
            color: ink,
        });
    }

    if ch.has_bindi {
        cmds.push(DrawCmd::Circle {
            center: hp(radius * 0.30, 0.0),
            radius: (3.2 * eff_zoom).max(1.8),
            fill: Some(ColorRgba::rgb(208, 36, 46)),
            stroke: None,
        });
    }

    // Almond eyes with iris, pupil, double glints & eyelashes
    let eye_up = radius * 0.13;
    if ch.blinking {
        for sign in [-1.0_f32, 1.0] {
            cmds.push(DrawCmd::Line {
                a: hp(eye_up, sign * eye_spread - 9.0),
                b: hp(eye_up - 2.0, sign * eye_spread + 9.0),
                width: (3.4 * eff_zoom).max(1.8),
                color: ink,
            });
        }
    } else {
        let ew = r * if ch.expression == Expression::Surprised {
            0.22
        } else {
            0.19
        };
        let eh = r * if ch.expression == Expression::Surprised {
            0.25
        } else {
            0.20
        };
        let iris_col = ColorRgba::rgb(78, 46, 28);
        for sign in [-1.0_f32, 1.0] {
            let e = hp(eye_up, sign * eye_spread);
            let eb = (1.4 * eff_zoom).max(0.8);
            cmds.push(DrawCmd::Ellipse {
                center: e,
                rx: ew + eb,
                ry: eh + eb,
                fill: ink,
            });
            cmds.push(DrawCmd::Ellipse {
                center: e,
                rx: ew,
                ry: eh,
                fill: ColorRgba::rgb(255, 255, 255),
            });
            let iris = hp(eye_up - 1.2, sign * eye_spread + 1.5);
            cmds.push(DrawCmd::Circle {
                center: iris,
                radius: ew * 0.62,
                fill: Some(iris_col),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: iris,
                radius: ew * 0.38,
                fill: Some(ColorRgba::rgb(24, 18, 28)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: hp(eye_up + 2.8, sign * eye_spread + 3.6),
                radius: ew * 0.22,
                fill: Some(ColorRgba::rgb(255, 255, 255)),
                stroke: None,
            });
            cmds.push(DrawCmd::Circle {
                center: hp(eye_up - 2.5, sign * eye_spread - 1.5),
                radius: ew * 0.11,
                fill: Some(ColorRgba::rgba(255, 255, 255, 200)),
                stroke: None,
            });
            let lash_w = if ch.has_bindi || ch.hair_style == HairStyle::Ponytail {
                4.6
            } else {
                2.8
            } * eff_zoom;
            cmds.push(DrawCmd::Line {
                a: hp(
                    eye_up + eh * 0.72 / eff_zoom,
                    sign * eye_spread - ew * 0.85 / eff_zoom,
                ),
                b: hp(
                    eye_up + eh * 0.82 / eff_zoom,
                    sign * eye_spread + ew * 0.85 / eff_zoom,
                ),
                width: lash_w.max(1.6),
                color: ink,
            });
        }
    }

    // Cheek blush & sculpted nose
    let blush = ColorRgba::rgba(245, 118, 118, 92);
    cmds.push(DrawCmd::Ellipse {
        center: hp(-radius * 0.12, -radius * 0.54),
        rx: r * 0.16,
        ry: r * 0.09,
        fill: blush,
    });
    cmds.push(DrawCmd::Ellipse {
        center: hp(-radius * 0.12, radius * 0.54),
        rx: r * 0.16,
        ry: r * 0.09,
        fill: blush,
    });
    cmds.push(DrawCmd::Line {
        a: hp(radius * 0.02, -1.5),
        b: hp(-radius * 0.12, 2.5),
        width: (3.8 * eff_zoom).max(2.0),
        color: darken(skin, 0.24),
    });
    cmds.push(DrawCmd::Ellipse {
        center: hp(-radius * 0.11, 0.0),
        rx: r * 0.09,
        ry: r * 0.06,
        fill: darken(skin, 0.16),
    });

    if ch.has_beard {
        cmds.push(DrawCmd::Ellipse {
            center: hp(-radius * 0.68, 0.0),
            rx: r * 0.58,
            ry: r * 0.34,
            fill: ch.hair_color,
        });
        cmds.push(DrawCmd::Circle {
            center: hp(-radius * 0.45, -radius * 0.52),
            radius: r * 0.22,
            fill: Some(ch.hair_color),
            stroke: None,
        });
        cmds.push(DrawCmd::Circle {
            center: hp(-radius * 0.45, radius * 0.52),
            radius: r * 0.22,
            fill: Some(ch.hair_color),
            stroke: None,
        });
    }
    if ch.has_mustache {
        let mw = (6.8 * eff_zoom).max(3.2);
        cmds.push(DrawCmd::Line {
            a: hp(-radius * 0.20, 0.0),
            b: hp(-radius * 0.26, -13.0),
            width: mw,
            color: ch.hair_color,
        });
        cmds.push(DrawCmd::Line {
            a: hp(-radius * 0.20, 0.0),
            b: hp(-radius * 0.26, 13.0),
            width: mw,
            color: ch.hair_color,
        });
    }

    // Mouth visemes (with teeth & tongue)
    let m_up = -radius * 0.42;
    let m_w = (3.0 * eff_zoom).max(1.6);
    let rot = world_rot_with_flip(wt);
    match ch.mouth_shape {
        MouthShape::Closed => {
            cmds.push(DrawCmd::Line {
                a: hp(m_up, -12.0),
                b: hp(m_up, 12.0),
                width: m_w,
                color: ink,
            });
        }
        MouthShape::Smile => {
            let pts: Vec<Vec2f> = (0..=8)
                .map(|i| {
                    let t = (i as f32 / 8.0) * 2.0 - 1.0;
                    hp(m_up + t * t * 7.0 - 3.0, t * 14.0)
                })
                .collect();
            cmds.push(DrawCmd::Polyline {
                points: pts,
                width: m_w,
                color: ink,
            });
        }
        MouthShape::Small => {
            cmds.push(DrawCmd::Circle {
                center: hp(m_up, 0.0),
                radius: r * 0.11,
                fill: Some(ColorRgba::rgb(168, 52, 62)),
                stroke: Some((m_w * 0.85, ink)),
            });
        }
        MouthShape::Open => {
            let m = hp(m_up, 0.0);
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: m,
                width: 22.0 * eff_zoom,
                height: 27.0 * eff_zoom,
                radius: 10.0 * eff_zoom,
                rotation: rot,
                fill: ink,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: m,
                width: 19.0 * eff_zoom,
                height: 24.0 * eff_zoom,
                radius: 9.0 * eff_zoom,
                rotation: rot,
                fill: ColorRgba::rgb(112, 32, 42),
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: hp(m_up + 5.8, 0.0),
                width: 5.2 * eff_zoom,
                height: 18.0 * eff_zoom,
                radius: 2.2 * eff_zoom,
                rotation: rot,
                fill: ColorRgba::rgb(252, 250, 246),
                stroke: None,
            });
            cmds.push(DrawCmd::Ellipse {
                center: hp(m_up - 5.2, 0.0),
                rx: 8.0 * eff_zoom,
                ry: 4.6 * eff_zoom,
                fill: ColorRgba::rgb(232, 102, 114),
            });
        }
        MouthShape::Wide => {
            let m = hp(m_up, 0.0);
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: m,
                width: 16.0 * eff_zoom,
                height: 35.0 * eff_zoom,
                radius: 7.0 * eff_zoom,
                rotation: rot,
                fill: ink,
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: m,
                width: 13.0 * eff_zoom,
                height: 32.0 * eff_zoom,
                radius: 6.0 * eff_zoom,
                rotation: rot,
                fill: ColorRgba::rgb(112, 32, 42),
                stroke: None,
            });
            cmds.push(DrawCmd::OrientedRoundedRect {
                center: hp(m_up + 3.2, 0.0),
                width: 4.8 * eff_zoom,
                height: 26.0 * eff_zoom,
                radius: 2.0 * eff_zoom,
                rotation: rot,
                fill: ColorRgba::rgb(252, 250, 246),
                stroke: None,
            });
        }
        MouthShape::Round => {
            cmds.push(DrawCmd::Circle {
                center: hp(m_up, 0.0),
                radius: r * 0.17,
                fill: Some(ColorRgba::rgb(112, 32, 42)),
                stroke: Some((m_w * 0.85, ink)),
            });
            cmds.push(DrawCmd::Ellipse {
                center: hp(m_up - 4.0, 0.0),
                rx: r * 0.11,
                ry: r * 0.07,
                fill: ColorRgba::rgb(232, 102, 114),
            });
        }
    }
}

fn emit_speech_bubble(
    cmds: &mut Vec<DrawCmd>,
    ch: &Character,
    world: &HashMap<u32, WorldTransform>,
    vp: &DrawViewport,
) {
    let Some(head_wt) = world.get(&3) else {
        return;
    };
    let head_top = vp.to_screen(head_wt.transform_point(Vec2f::new(105.0, 0.0)));
    let dir = if ch.flip_x { -1.0 } else { 1.0 };
    let font_size = (15.0 * vp.zoom).clamp(13.0, 26.0);
    let (bw, bh, _) = crate::unicode_text::estimate_bubble_size(&ch.speech_text, font_size);
    let raw_x = head_top.x + dir * 24.0 * vp.zoom;
    let raw_y = head_top.y - 22.0 * vp.zoom;
    let pad = 12.0;
    let anchor_x = raw_x.clamp(
        bw * 0.5 + pad,
        (vp.width - bw * 0.5 - pad).max(bw * 0.5 + pad),
    );
    let anchor_y = raw_y.clamp(bh + pad, (vp.height - pad).max(bh + pad));
    let anchor = Vec2f::new(anchor_x, anchor_y);
    cmds.push(DrawCmd::SpeechBubble {
        anchor,
        text: ch.speech_text.clone(),
        tail_dir: dir,
        font_size,
    });
}

fn emit_sprite_quad<F>(
    cmds: &mut Vec<DrawCmd>,
    scene: &Scene,
    sprite: &SpriteLayer,
    char_worlds: &HashMap<u32, HashMap<u32, WorldTransform>>,
    rest_fk_cache: &mut HashMap<u32, HashMap<u32, WorldTransform>>,
    vp: &DrawViewport,
    sprite_size_fn: &F,
) where
    F: Fn(&str) -> Option<(f32, f32)>,
{
    let path = sprite.path.trim();
    if path.is_empty() {
        return;
    }

    if let Some(ref mesh) = sprite.mesh {
        let target_char_id = if mesh.bind_character_id != 0 {
            Some(mesh.bind_character_id)
        } else {
            sprite.character_id
        };
        if let Some(cid) = target_char_id {
            if let (Some(ch), Some(curr_world)) = (scene.character(cid), char_worlds.get(&cid)) {
                let rest_fk = rest_fk_cache
                    .entry(cid)
                    .or_insert_with(|| solve_rest_fk_local(ch));
                let sprite_size = sprite_size_fn(path).unwrap_or((128.0, 128.0));
                let world_pts =
                    deform_mesh_world(mesh, sprite, sprite_size, ch, curr_world, rest_fk);
                let vertices: Vec<(Vec2f, Vec2f)> = world_pts
                    .into_iter()
                    .zip(mesh.vertices.iter())
                    .map(|(wp, mv)| (vp.to_screen(wp), mv.uv))
                    .collect();
                cmds.push(DrawCmd::TexturedMesh {
                    path: path.to_string(),
                    vertices,
                    indices: mesh.indices.clone(),
                    opacity: sprite.opacity.clamp(0.0, 1.0),
                });
                return;
            }
        }
    }

    // Sprite dimensions are resolved by the adapter via texture cache when drawing.
    // Pack sprite-space origin + X/Y unit axes (scaled by `sprite.scale`) in corners[0..3]:
    // resolved identically by both adapters with real image dimensions.
    let (s, c) = sprite.rotation.sin_cos();
    let parent_wt = match (sprite.character_id, sprite.bone_id) {
        (Some(cid), Some(bid)) => char_worlds.get(&cid).and_then(|w| w.get(&bid)).copied(),
        _ => None,
    };

    let xform = |lx: f32, ly: f32| -> Vec2f {
        let px = if sprite.flip_x { -lx } else { lx };
        let rx = sprite.offset.x + px * c - ly * s;
        let ry = sprite.offset.y + px * s + ly * c;
        let wp = parent_wt
            .map(|wt| wt.transform_point(Vec2f::new(rx, ry)))
            .unwrap_or(Vec2f::new(rx, ry));
        vp.to_screen(wp)
    };

    let center = xform(0.0, 0.0);
    let axis_x = xform(sprite.scale, 0.0);
    let axis_y = xform(0.0, sprite.scale);
    let neg_xy = xform(-sprite.scale, -sprite.scale);

    cmds.push(DrawCmd::SpriteQuad {
        path: path.to_string(),
        corners: [center, axis_x, axis_y, neg_xy],
        opacity: sprite.opacity.clamp(0.0, 1.0),
    });
}

fn emit_stroke(
    cmds: &mut Vec<DrawCmd>,
    stroke: &Stroke2D,
    char_worlds: &HashMap<u32, HashMap<u32, WorldTransform>>,
    vp: &DrawViewport,
) {
    if stroke.points.len() < 2 && stroke.ink.is_none() {
        return;
    }
    let bone_wt = match (stroke.character_id, stroke.bone_id) {
        (Some(cid), Some(bid)) => char_worlds.get(&cid).and_then(|w| w.get(&bid)),
        _ => None,
    };
    let points: Vec<Vec2f> = stroke
        .points
        .iter()
        .map(|&p| {
            let wp = bone_wt.map(|wt| wt.transform_point(p)).unwrap_or(p);
            vp.to_screen(wp)
        })
        .collect();
    if let Some(ink) = stroke.ink {
        cmds.push(DrawCmd::Ink {
            ink,
            points,
            width: stroke.thickness * vp.zoom,
            color: stroke.color,
        });
        return;
    }
    cmds.push(DrawCmd::Polyline {
        points,
        width: (stroke.thickness * vp.zoom).max(1.0),
        color: stroke.color,
    });
}

/// Helper used identically by both adapters to compute the 4 screen-space quad corners
/// of a `DrawCmd::SpriteQuad` once the actual image `(width, height)` is loaded.
pub fn resolve_sprite_corners(corners: &[Vec2f; 4], img_w: f32, img_h: f32) -> [Vec2f; 4] {
    let center = corners[0];
    let ax = Vec2f::new(corners[1].x - center.x, corners[1].y - center.y);
    let ay = Vec2f::new(corners[2].x - center.x, corners[2].y - center.y);
    let hw = img_w * 0.5;
    let hh = img_h * 0.5;
    let pt = |sx: f32, sy: f32| {
        Vec2f::new(
            center.x + ax.x * sx + ay.x * sy,
            center.y + ax.y * sx + ay.y * sy,
        )
    };
    [pt(-hw, -hh), pt(hw, -hh), pt(hw, hh), pt(-hw, hh)]
}
