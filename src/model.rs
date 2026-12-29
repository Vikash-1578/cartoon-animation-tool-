use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Vec2f {
    pub x: f32,
    pub y: f32,
}

impl Vec2f {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
    pub const ONE: Self = Self { x: 1.0, y: 1.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Transform2D {
    pub position: Vec2f,
    /// Rotation in radians.
    pub rotation: f32,
    pub scale: Vec2f,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: Vec2f::ZERO,
            rotation: 0.0,
            scale: Vec2f::ONE,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum MouthShape {
    Closed,
    #[default]
    Smile,
    Small,
    Open,
    Wide,
    Round,
}

impl MouthShape {
    pub const ALL: &'static [MouthShape] = &[
        MouthShape::Closed,
        MouthShape::Smile,
        MouthShape::Small,
        MouthShape::Open,
        MouthShape::Wide,
        MouthShape::Round,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MouthShape::Closed => "Closed",
            MouthShape::Smile => "Smile",
            MouthShape::Small => "Small (M/F)",
            MouthShape::Open => "Open (A)",
            MouthShape::Wide => "Wide (E)",
            MouthShape::Round => "Round (O)",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Expression {
    #[default]
    Normal,
    Happy,
    Surprised,
    Angry,
    Sad,
}

impl Expression {
    pub const ALL: &'static [Expression] = &[
        Expression::Normal,
        Expression::Happy,
        Expression::Surprised,
        Expression::Angry,
        Expression::Sad,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Expression::Normal => "Normal",
            Expression::Happy => "Happy",
            Expression::Surprised => "Surprised",
            Expression::Angry => "Angry",
            Expression::Sad => "Sad",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum OutfitKind {
    #[default]
    Casual,
    KurtaDhoti,
    Saree,
    ElderShawl,
}

impl OutfitKind {
    pub const ALL: &'static [OutfitKind] = &[
        OutfitKind::Casual,
        OutfitKind::KurtaDhoti,
        OutfitKind::Saree,
        OutfitKind::ElderShawl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OutfitKind::Casual => "Casual",
            OutfitKind::KurtaDhoti => "Kurta Dhoti",
            OutfitKind::Saree => "Saree",
            OutfitKind::ElderShawl => "Elder + Shawl",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum HairStyle {
    #[default]
    ShortCap,
    Spiky,
    Ponytail,
    Curly,
    Cap,
    Bun,
}

impl HairStyle {
    pub const ALL: &'static [HairStyle] = &[
        HairStyle::ShortCap,
        HairStyle::Spiky,
        HairStyle::Ponytail,
        HairStyle::Curly,
        HairStyle::Cap,
        HairStyle::Bun,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HairStyle::ShortCap => "Short Hair",
            HairStyle::Spiky => "Spiky",
            HairStyle::Ponytail => "Ponytail",
            HairStyle::Curly => "Curly",
            HairStyle::Cap => "Sport Cap",
            HairStyle::Bun => "Hair Bun",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum PlaceKind {
    #[default]
    SunnyPark,
    JungleVillage,
    SunsetCity,
    NightForest,
    Classroom,
    Studio,
}

impl PlaceKind {
    pub const ALL: &'static [PlaceKind] = &[
        PlaceKind::SunnyPark,
        PlaceKind::JungleVillage,
        PlaceKind::SunsetCity,
        PlaceKind::NightForest,
        PlaceKind::Classroom,
        PlaceKind::Studio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PlaceKind::SunnyPark => "Sunny Park",
            PlaceKind::JungleVillage => "Jungle Village",
            PlaceKind::SunsetCity => "Sunset City",
            PlaceKind::NightForest => "Night Forest",
            PlaceKind::Classroom => "Classroom",
            PlaceKind::Studio => "Clean Studio",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PropKind {
    Tree,
    Bush,
    House,
    Hut,
    Chulha,
    ClayPot,
    Signboard,
    Balloon,
    Bench,
    LampPost,
}

impl PropKind {
    pub const ALL: &'static [PropKind] = &[
        PropKind::Tree,
        PropKind::Bush,
        PropKind::House,
        PropKind::Hut,
        PropKind::Chulha,
        PropKind::ClayPot,
        PropKind::Signboard,
        PropKind::Balloon,
        PropKind::Bench,
        PropKind::LampPost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PropKind::Tree => "Tree",
            PropKind::Bush => "Bush",
            PropKind::House => "House",
            PropKind::Hut => "Bamboo Hut",
            PropKind::Chulha => "Chulha + Fire",
            PropKind::ClayPot => "Matka + Steam",
            PropKind::Signboard => "Signboard",
            PropKind::Balloon => "Balloon",
            PropKind::Bench => "Bench",
            PropKind::LampPost => "Lamp Post",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prop {
    pub id: u32,
    pub name: String,
    pub kind: PropKind,
    pub position: Vec2f,
    pub scale: f32,
    pub color: ColorRgba,
    /// True draws behind characters, false draws in front.
    #[serde(default = "default_true")]
    pub behind: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FramingMode {
    /// Uniformly fits the standard stage (`860x500`) inside the output frame.
    #[default]
    Fit,
    /// Fills the output frame while preserving aspect ratio (great for portrait/shorts).
    Fill,
    /// Uses exact camera position and zoom with zero automatic aspect adjustment.
    Manual,
    /// Automatically frames visible characters tightly with balanced padding (ideal for 9:16 portrait).
    CharacterFocus,
}

impl FramingMode {
    #[allow(dead_code)]
    pub const ALL: &'static [FramingMode] = &[
        FramingMode::Fit,
        FramingMode::Fill,
        FramingMode::CharacterFocus,
        FramingMode::Manual,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            FramingMode::Fit => "Fit",
            FramingMode::Fill => "Fill",
            FramingMode::CharacterFocus => "Character Focus",
            FramingMode::Manual => "Manual",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Camera2D {
    pub position: Vec2f,
    pub zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            position: Vec2f::ZERO,
            zoom: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ShapeKind {
    /// Limb-like rounded segment running along the bone's local +X axis.
    Capsule { width: f32 },
    /// Solid rounded rectangle centered at `offset`.
    RoundedRect {
        width: f32,
        height: f32,
        radius: f32,
    },
    /// Circle centered at `offset`.
    Circle { radius: f32 },
    /// Cartoon character head with eyes, hair style, and expressive mouth.
    Head { radius: f32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub offset: Vec2f,
    pub fill: ColorRgba,
    pub stroke: ColorRgba,
    pub kind: ShapeKind,
    /// Draw order (higher draws on top).
    pub z_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bone {
    pub id: u32,
    pub name: String,
    pub parent: Option<u32>,
    pub local: Transform2D,
    /// Visual/rest length along local +X axis.
    pub length: f32,
    pub rest_position: Vec2f,
    pub rest_rotation: f32,
    /// Minimum allowed local rotation (radians).
    pub min_rotation: f32,
    /// Maximum allowed local rotation (radians).
    pub max_rotation: f32,
    /// If true, local position is locked to `rest_position` (e.g. head stays attached to neck).
    pub pin_position: bool,
    pub attachments: Vec<Attachment>,
}

impl Bone {
    /// Clamps this bone's local rotation to its anatomical joint limits.
    pub fn clamp_rotation(&mut self) {
        self.local.rotation = self
            .local
            .rotation
            .clamp(self.min_rotation, self.max_rotation);
    }

    /// Sets this bone's local rotation while respecting joint limits.
    pub fn set_rotation_clamped(&mut self, radians: f32) {
        self.local.rotation = radians.clamp(self.min_rotation, self.max_rotation);
    }

    /// Ensures pinned bones (like Head on Neck) remain attached to their parent socket.
    pub fn enforce_constraints(&mut self) {
        self.clamp_rotation();
        if self.pin_position {
            self.local.position = self.rest_position;
        }
    }
}

fn default_one() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_hair_color() -> ColorRgba {
    ColorRgba::rgb(48, 38, 52)
}

/// Defines a serializable two-bone IK chain owned by a `Character`
/// (e.g. Upper Arm -> Forearm, Thigh -> Shin, or any custom parent -> child bone pair).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IkChain {
    pub name: String,
    pub upper_id: u32,
    pub lower_id: u32,
    /// +1.0 bends counter-clockwise (left elbow/knee), -1.0 bends clockwise (right elbow/knee).
    pub bend_sign: f32,
}

impl IkChain {
    pub fn new(name: impl Into<String>, upper_id: u32, lower_id: u32, bend_sign: f32) -> Self {
        Self {
            name: name.into(),
            upper_id,
            lower_id,
            bend_sign: if bend_sign >= 0.0 { 1.0 } else { -1.0 },
        }
    }
}

/// Returns the standard 4 IK chains for built-in humanoid character presets.
pub fn default_humanoid_ik_chains() -> Vec<IkChain> {
    vec![
        IkChain::new("Hand L IK", 4, 5, 1.0),
        IkChain::new("Hand R IK", 6, 7, -1.0),
        IkChain::new("Foot L IK", 8, 9, 1.0),
        IkChain::new("Foot R IK", 10, 11, -1.0),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Character {
    pub id: u32,
    pub name: String,
    pub root_position: Vec2f,
    pub bones: Vec<Bone>,
    /// Per-character two-bone IK chains (supports custom bone IDs and blank rigs).
    #[serde(default)]
    pub ik_chains: Vec<IkChain>,
    pub mouth_shape: MouthShape,
    pub blinking: bool,
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default)]
    pub hair_style: HairStyle,
    #[serde(default = "default_hair_color")]
    pub hair_color: ColorRgba,
    #[serde(default)]
    pub speech_text: String,
    #[serde(default)]
    pub show_bubble: bool,
    #[serde(default)]
    pub expression: Expression,
    #[serde(default)]
    pub outfit: OutfitKind,
    #[serde(default)]
    pub has_mustache: bool,
    #[serde(default)]
    pub has_beard: bool,
    #[serde(default)]
    pub has_bindi: bool,
    /// Rest X/Y used when resetting the character position.
    #[serde(default = "default_root_pos")]
    pub rest_root_position: Vec2f,
}

fn default_root_pos() -> Vec2f {
    Vec2f::new(0.0, 45.0)
}

impl Character {
    pub fn bone_mut(&mut self, id: u32) -> Option<&mut Bone> {
        self.bones.iter_mut().find(|b| b.id == id)
    }

    pub fn bone(&self, id: u32) -> Option<&Bone> {
        self.bones.iter().find(|b| b.id == id)
    }

    pub fn reset_pose(&mut self) {
        self.root_position = self.rest_root_position;
        for bone in &mut self.bones {
            bone.local.position = bone.rest_position;
            bone.local.rotation = bone
                .rest_rotation
                .clamp(bone.min_rotation, bone.max_rotation);
            bone.local.scale = Vec2f::ONE;
        }
        self.mouth_shape = MouthShape::Smile;
        self.blinking = false;
    }

    /// Enforces rotation limits, pinned attachment positions, and removes dangling IK chains.
    pub fn enforce_all_constraints(&mut self) {
        if !self.scale.is_finite() || self.scale < 0.25 {
            self.scale = 1.0;
        }
        self.scale = self.scale.clamp(0.25, 3.0);
        for bone in &mut self.bones {
            bone.enforce_constraints();
        }
        // Remove any IK chain referencing missing/invalid bone pairs
        let valid_ids: std::collections::HashSet<u32> = self.bones.iter().map(|b| b.id).collect();
        self.ik_chains.retain(|c| {
            c.upper_id != c.lower_id
                && valid_ids.contains(&c.upper_id)
                && valid_ids.contains(&c.lower_id)
        });
    }

    /// Updates attachment colors by role name (skin/shirt/pants/shoe) cleanly.
    pub fn recolor(&mut self, part: &str, color: ColorRgba) {
        for bone in &mut self.bones {
            for att in &mut bone.attachments {
                let n = att.name.as_str();
                let matches = match part {
                    "shirt" => n == "Shirt" || n.starts_with("Sleeve"),
                    "pants" => n.starts_with("Pant") || n.starts_with("Leg"),
                    "shoe" => n.starts_with("Shoe"),
                    "skin" => {
                        n == "Neck"
                            || n == "Head"
                            || n.starts_with("Arm")
                            || n.starts_with("Palm")
                            || n.starts_with("Thumb")
                            || n.starts_with("Index")
                            || n.starts_with("Middle")
                            || n.starts_with("Ring")
                            || n.starts_with("Pinky")
                    }
                    _ => false,
                };
                if matches {
                    att.fill = color;
                }
            }
        }
    }

    pub fn sample_color(&self, part: &str) -> ColorRgba {
        for bone in &self.bones {
            for att in &bone.attachments {
                let n = att.name.as_str();
                let ok = match part {
                    "shirt" => n == "Shirt",
                    "pants" => n.starts_with("Pant"),
                    "shoe" => n.starts_with("Shoe"),
                    "skin" => n == "Head",
                    _ => false,
                };
                if ok {
                    return att.fill;
                }
            }
        }
        ColorRgba::rgb(200, 200, 200)
    }

    /// Returns bone ids paired with their hierarchy depth for UI indentation.
    pub fn hierarchy_order(&self) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        fn visit(
            char_ref: &Character,
            parent: Option<u32>,
            depth: usize,
            out: &mut Vec<(u32, usize)>,
        ) {
            for bone in &char_ref.bones {
                if bone.parent == parent {
                    out.push((bone.id, depth));
                    visit(char_ref, Some(bone.id), depth + 1, out);
                }
            }
        }
        visit(self, None, 0, &mut out);
        out
    }

    pub fn next_bone_id(&self) -> u32 {
        self.bones.iter().map(|b| b.id).max().unwrap_or(0) + 1
    }

    /// Adds a custom bone (Blender Armature style) parented to `parent_id` (or root if `None`).
    pub fn add_custom_bone(&mut self, name: &str, parent_id: Option<u32>, length: f32) -> u32 {
        let id = self.next_bone_id();
        let attach_pos = parent_id
            .and_then(|pid| self.bone(pid))
            .map(|pb| Vec2f::new(pb.length, 0.0))
            .unwrap_or(Vec2f::ZERO);
        let rest_rot = if parent_id.is_none() {
            -std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        let bone = Bone {
            id,
            name: name.to_string(),
            parent: parent_id,
            local: Transform2D {
                position: attach_pos,
                rotation: rest_rot,
                scale: Vec2f::ONE,
            },
            length: length.clamp(10.0, 220.0),
            rest_position: attach_pos,
            rest_rotation: rest_rot,
            min_rotation: rest_rot - std::f32::consts::PI,
            max_rotation: rest_rot + std::f32::consts::PI,
            pin_position: parent_id.is_some(),
            attachments: Vec::new(),
        };
        self.bones.push(bone);
        id
    }

    /// Removes a bone, re-parents its direct children, and removes any IK chain referencing it.
    pub fn delete_bone(&mut self, bone_id: u32) -> bool {
        if self.bones.len() <= 1 {
            return false;
        }
        let Some(pos) = self.bones.iter().position(|b| b.id == bone_id) else {
            return false;
        };
        let removed_parent = self.bones[pos].parent;
        self.bones.remove(pos);
        for b in &mut self.bones {
            if b.parent == Some(bone_id) {
                b.parent = removed_parent;
            }
        }
        self.ik_chains
            .retain(|chain| chain.upper_id != bone_id && chain.lower_id != bone_id);
        true
    }

    /// Adds a custom 2-bone IK chain if both bones exist and `lower` is a child of `upper`.
    /// Returns `true` if added, `false` if invalid or duplicate.
    pub fn add_ik_chain(
        &mut self,
        name: impl Into<String>,
        upper_id: u32,
        lower_id: u32,
        bend_sign: f32,
    ) -> bool {
        if upper_id == lower_id {
            return false;
        }
        let has_upper = self.bone(upper_id).is_some();
        let lower_parent_ok = self.bone(lower_id).and_then(|b| b.parent) == Some(upper_id);
        if !has_upper || !lower_parent_ok {
            return false;
        }
        if self
            .ik_chains
            .iter()
            .any(|c| c.upper_id == upper_id && c.lower_id == lower_id)
        {
            return false;
        }
        self.ik_chains
            .push(IkChain::new(name, upper_id, lower_id, bend_sign));
        true
    }

    /// Validates skeleton structural integrity (duplicate IDs, missing parents, cycles,
    /// invalid bone lengths, non-finite transforms). Returns empty `Vec` when healthy.
    #[allow(dead_code)]
    pub fn validate_rig(&self) -> Vec<String> {
        let mut issues = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut parent_map = std::collections::HashMap::new();

        for b in &self.bones {
            if !seen.insert(b.id) {
                issues.push(format!("Duplicate bone ID {} ('{}').", b.id, b.name));
            }
            parent_map.insert(b.id, b.parent);
            if !b.length.is_finite() || b.length <= 0.0 {
                issues.push(format!(
                    "Bone {} ('{}') has invalid length {}.",
                    b.id, b.name, b.length
                ));
            }
            if !b.local.position.x.is_finite()
                || !b.local.position.y.is_finite()
                || !b.local.rotation.is_finite()
                || !b.rest_position.x.is_finite()
                || !b.rest_position.y.is_finite()
                || !b.rest_rotation.is_finite()
            {
                issues.push(format!(
                    "Bone {} ('{}') has non-finite transform values.",
                    b.id, b.name
                ));
            }
            if b.min_rotation > b.max_rotation {
                issues.push(format!(
                    "Bone {} ('{}') has inverted joint limits ({} > {}).",
                    b.id, b.name, b.min_rotation, b.max_rotation
                ));
            }
        }

        for b in &self.bones {
            if let Some(pid) = b.parent {
                if !parent_map.contains_key(&pid) {
                    issues.push(format!(
                        "Bone {} ('{}') references missing parent ID {pid}.",
                        b.id, b.name
                    ));
                }
            }
            let mut visited = std::collections::HashSet::new();
            let mut cur = Some(b.id);
            while let Some(cid) = cur {
                if !visited.insert(cid) {
                    issues.push(format!(
                        "Circular parenting detected involving bone ID {cid}."
                    ));
                    break;
                }
                cur = parent_map.get(&cid).copied().flatten();
            }
        }

        issues
    }

    /// Removes the IK chain at `index` if present.
    pub fn remove_ik_chain(&mut self, index: usize) -> bool {
        if index < self.ik_chains.len() {
            self.ik_chains.remove(index);
            true
        } else {
            false
        }
    }
}

/// A freehand vector drawing stroke (Blender Grease Pencil style).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stroke2D {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<crate::ink::Ink>,
    pub id: u32,
    /// `None` = drawn in world canvas space; `Some(bone_id)` = moves & rotates with that bone!
    pub bone_id: Option<u32>,
    /// Character owning the bone if `bone_id` is `Some`.
    #[serde(default)]
    pub character_id: Option<u32>,
    pub color: ColorRgba,
    pub thickness: f32,
    pub points: Vec<Vec2f>,
    #[serde(default)]
    pub z_order: i32,
}

/// A user-imported custom PNG/JPEG sprite cutout (character part, prop, painted artwork, etc.).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpriteLayer {
    pub id: u32,
    pub name: String,
    pub path: String,
    /// `None` = free world layer; `Some(bone_id)` = parented directly to that bone!
    pub bone_id: Option<u32>,
    #[serde(default)]
    pub character_id: Option<u32>,
    pub offset: Vec2f,
    /// Local rotation in radians.
    pub rotation: f32,
    pub scale: f32,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub z_order: i32,
    /// Optional 2D deformable mesh (Linear Blend Skinning) for smooth bending.
    #[serde(default)]
    pub mesh: Option<crate::mesh2d::SpriteMesh>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    #[serde(default)]
    pub place: PlaceKind,
    pub sky_top: ColorRgba,
    pub sky_bottom: ColorRgba,
    pub ground_color: ColorRgba,
    pub hill_color: ColorRgba,
    pub characters: Vec<Character>,
    #[serde(default)]
    pub props: Vec<Prop>,
    #[serde(default)]
    pub camera: Camera2D,
    /// Optional custom painted PNG/JPG background image path.
    #[serde(default)]
    pub bg_image_path: Option<String>,
    /// User-imported custom PNG/JPG sprite cutouts (can be attached to any bone!).
    #[serde(default)]
    pub sprites: Vec<SpriteLayer>,
    /// Freehand vector strokes (Grease Pencil style — world or bone-attached!).
    #[serde(default)]
    pub strokes: Vec<Stroke2D>,
    /// When false, skips built-in procedural character shapes so pure custom sprites/drawings shine!
    #[serde(default = "default_true")]
    pub show_builtin_shapes: bool,
    /// Output framing mode used during MP4 export (`Fit`, `Fill`, `CharacterFocus`, `Manual`).
    #[serde(default)]
    pub framing_mode: FramingMode,
    /// Independent multi-track audio lanes on the shared scene timeline.
    #[serde(default)]
    pub audio_tracks: Vec<crate::audio::AudioTrack>,
    /// Policy controlling final video duration relative to audio length.
    #[serde(default)]
    pub audio_duration_policy: crate::audio::AudioDurationPolicy,
}

impl Scene {
    pub fn apply_place(&mut self, place: PlaceKind) {
        self.place = place;
        self.name = place.label().into();
        match place {
            PlaceKind::SunnyPark => {
                self.sky_top = ColorRgba::rgb(96, 178, 250);
                self.sky_bottom = ColorRgba::rgb(208, 240, 255);
                self.hill_color = ColorRgba::rgb(112, 194, 96);
                self.ground_color = ColorRgba::rgb(78, 162, 72);
            }
            PlaceKind::JungleVillage => {
                self.sky_top = ColorRgba::rgb(78, 172, 232);
                self.sky_bottom = ColorRgba::rgb(218, 244, 210);
                self.hill_color = ColorRgba::rgb(92, 158, 86);
                self.ground_color = ColorRgba::rgb(168, 128, 82);
            }
            PlaceKind::SunsetCity => {
                self.sky_top = ColorRgba::rgb(74, 48, 128);
                self.sky_bottom = ColorRgba::rgb(252, 152, 92);
                self.hill_color = ColorRgba::rgb(68, 56, 94);
                self.ground_color = ColorRgba::rgb(64, 68, 78);
            }
            PlaceKind::NightForest => {
                self.sky_top = ColorRgba::rgb(16, 26, 58);
                self.sky_bottom = ColorRgba::rgb(46, 68, 118);
                self.hill_color = ColorRgba::rgb(28, 62, 56);
                self.ground_color = ColorRgba::rgb(24, 52, 42);
            }
            PlaceKind::Classroom => {
                self.sky_top = ColorRgba::rgb(232, 224, 200);
                self.sky_bottom = ColorRgba::rgb(212, 202, 174);
                self.hill_color = ColorRgba::rgb(176, 146, 108);
                self.ground_color = ColorRgba::rgb(154, 116, 78);
            }
            PlaceKind::Studio => {
                self.sky_top = ColorRgba::rgb(238, 242, 248);
                self.sky_bottom = ColorRgba::rgb(216, 224, 236);
                self.hill_color = ColorRgba::rgb(198, 208, 222);
                self.ground_color = ColorRgba::rgb(184, 194, 210);
            }
        }
    }

    pub fn next_character_id(&self) -> u32 {
        self.characters.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }

    pub fn next_prop_id(&self) -> u32 {
        self.props.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }

    pub fn next_sprite_id(&self) -> u32 {
        self.sprites.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }

    pub fn next_stroke_id(&self) -> u32 {
        self.strokes.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }

    #[allow(dead_code)]
    pub fn next_audio_track_id(&self) -> u32 {
        self.audio_tracks.iter().map(|t| t.id).max().unwrap_or(0) + 1
    }

    pub fn character(&self, id: u32) -> Option<&Character> {
        self.characters.iter().find(|c| c.id == id)
    }

    pub fn character_mut(&mut self, id: u32) -> Option<&mut Character> {
        self.characters.iter_mut().find(|c| c.id == id)
    }

    /// Removes weights referencing a deleted bone from all skinned sprite meshes bound to that character.
    #[allow(dead_code)]
    pub fn sanitize_meshes_after_bone_delete(&mut self, character_id: u32, bone_id: u32) {
        for sprite in &mut self.sprites {
            if let Some(ref mut mesh) = sprite.mesh {
                if mesh.bind_character_id == character_id {
                    mesh.prune_deleted_bone(bone_id);
                }
            }
        }
    }
}

/// Creates a completely blank studio scene with a single root bone so the user can build ANY cartoon from scratch!
pub fn blank_scene() -> Scene {
    let root_bone = Bone {
        id: 1,
        name: "Root Bone".into(),
        parent: None,
        local: Transform2D {
            position: Vec2f::ZERO,
            rotation: -std::f32::consts::FRAC_PI_2,
            scale: Vec2f::ONE,
        },
        length: 60.0,
        rest_position: Vec2f::ZERO,
        rest_rotation: -std::f32::consts::FRAC_PI_2,
        min_rotation: -std::f32::consts::PI,
        max_rotation: std::f32::consts::PI,
        pin_position: false,
        attachments: vec![],
    };

    let ch = Character {
        id: 1,
        name: "Custom Rig".into(),
        root_position: Vec2f::new(0.0, 40.0),
        rest_root_position: Vec2f::new(0.0, 40.0),
        bones: vec![root_bone],
        ik_chains: Vec::new(),
        mouth_shape: MouthShape::Smile,
        blinking: false,
        scale: 1.0,
        flip_x: false,
        hair_style: HairStyle::ShortCap,
        hair_color: ColorRgba::rgb(48, 38, 52),
        speech_text: String::new(),
        show_bubble: false,
        expression: Expression::Normal,
        outfit: OutfitKind::Casual,
        has_mustache: false,
        has_beard: false,
        has_bindi: false,
    };

    Scene {
        name: "Blank Studio".into(),
        place: PlaceKind::Studio,
        sky_top: ColorRgba::rgb(240, 244, 250),
        sky_bottom: ColorRgba::rgb(220, 226, 236),
        hill_color: ColorRgba::rgb(200, 208, 220),
        ground_color: ColorRgba::rgb(184, 192, 206),
        characters: vec![ch],
        props: Vec::new(),
        camera: Camera2D::default(),
        bg_image_path: None,
        sprites: Vec::new(),
        strokes: Vec::new(),
        show_builtin_shapes: false,
        framing_mode: FramingMode::Fit,
        audio_tracks: Vec::new(),
        audio_duration_policy: crate::audio::AudioDurationPolicy::PadToTimeline,
    }
}

/// Builds a preset cartoon character with the full 206-bone adult human skeleton
/// (23 primary animated bones IDs 1–23 + 183 anatomical detail bones IDs 24–206).
#[allow(clippy::too_many_arguments)]
pub fn build_character(
    id: u32,
    name: &str,
    root_pos: Vec2f,
    skin: ColorRgba,
    shirt: ColorRgba,
    shirt_dark: ColorRgba,
    pants: ColorRgba,
    shoe: ColorRgba,
    hair_style: HairStyle,
    hair_color: ColorRgba,
) -> Character {
    use std::f32::consts::FRAC_PI_2;

    let outline = ColorRgba::rgb(42, 34, 48);

    let hip = Bone {
        id: 1,
        name: "Hip (Root)".into(),
        parent: None,
        local: Transform2D {
            position: Vec2f::new(0.0, 0.0),
            rotation: -FRAC_PI_2,
            scale: Vec2f::ONE,
        },
        length: 22.0,
        rest_position: Vec2f::new(0.0, 0.0),
        rest_rotation: -FRAC_PI_2,
        min_rotation: -FRAC_PI_2 - 0.65,
        max_rotation: -FRAC_PI_2 + 0.65,
        pin_position: false,
        attachments: vec![],
    };

    let torso = Bone {
        id: 2,
        name: "Torso".into(),
        parent: Some(1),
        local: Transform2D {
            position: Vec2f::new(0.0, 0.0),
            rotation: 0.0,
            scale: Vec2f::ONE,
        },
        length: 95.0,
        rest_position: Vec2f::new(0.0, 0.0),
        rest_rotation: 0.0,
        min_rotation: -0.55,
        max_rotation: 0.55,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Shirt".into(),
            offset: Vec2f::new(48.0, 0.0),
            fill: shirt,
            stroke: outline,
            kind: ShapeKind::RoundedRect {
                width: 96.0,
                height: 68.0,
                radius: 20.0,
            },
            z_order: 2,
        }],
    };

    let head = Bone {
        id: 3,
        name: "Head".into(),
        parent: Some(2),
        local: Transform2D {
            position: Vec2f::new(102.0, 0.0),
            rotation: 0.0,
            scale: Vec2f::ONE,
        },
        length: 72.0,
        rest_position: Vec2f::new(102.0, 0.0),
        rest_rotation: 0.0,
        min_rotation: -0.65,
        max_rotation: 0.65,
        pin_position: true,
        attachments: vec![
            Attachment {
                name: "Neck".into(),
                offset: Vec2f::new(-4.0, 0.0),
                fill: skin,
                stroke: outline,
                kind: ShapeKind::RoundedRect {
                    width: 24.0,
                    height: 22.0,
                    radius: 8.0,
                },
                z_order: 1,
            },
            Attachment {
                name: "Head".into(),
                offset: Vec2f::new(46.0, 0.0),
                fill: skin,
                stroke: outline,
                kind: ShapeKind::Head { radius: 46.0 },
                z_order: 5,
            },
        ],
    };

    let upper_arm_l = Bone {
        id: 4,
        name: "Upper Arm L".into(),
        parent: Some(2),
        local: Transform2D {
            position: Vec2f::new(82.0, -34.0),
            rotation: -2.55,
            scale: Vec2f::ONE,
        },
        length: 58.0,
        rest_position: Vec2f::new(82.0, -34.0),
        rest_rotation: -2.55,
        min_rotation: -3.45,
        max_rotation: -0.20,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Sleeve L".into(),
            offset: Vec2f::ZERO,
            fill: shirt_dark,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 22.0 },
            z_order: 0,
        }],
    };

    let forearm_l = Bone {
        id: 5,
        name: "Forearm L".into(),
        parent: Some(4),
        local: Transform2D {
            position: Vec2f::new(58.0, 0.0),
            rotation: 0.15,
            scale: Vec2f::ONE,
        },
        length: 52.0,
        rest_position: Vec2f::new(58.0, 0.0),
        rest_rotation: 0.15,
        min_rotation: 0.0,
        max_rotation: 2.40,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Arm L".into(),
            offset: Vec2f::ZERO,
            fill: skin,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 17.0 },
            z_order: 0,
        }],
    };

    let upper_arm_r = Bone {
        id: 6,
        name: "Upper Arm R".into(),
        parent: Some(2),
        local: Transform2D {
            position: Vec2f::new(82.0, 34.0),
            rotation: 2.55,
            scale: Vec2f::ONE,
        },
        length: 58.0,
        rest_position: Vec2f::new(82.0, 34.0),
        rest_rotation: 2.55,
        min_rotation: 0.20,
        max_rotation: 3.45,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Sleeve R".into(),
            offset: Vec2f::ZERO,
            fill: shirt,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 22.0 },
            z_order: 4,
        }],
    };

    let forearm_r = Bone {
        id: 7,
        name: "Forearm R".into(),
        parent: Some(6),
        local: Transform2D {
            position: Vec2f::new(58.0, 0.0),
            rotation: -0.15,
            scale: Vec2f::ONE,
        },
        length: 52.0,
        rest_position: Vec2f::new(58.0, 0.0),
        rest_rotation: -0.15,
        min_rotation: -2.40,
        max_rotation: 0.0,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Arm R".into(),
            offset: Vec2f::ZERO,
            fill: skin,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 17.0 },
            z_order: 4,
        }],
    };

    let thigh_l = Bone {
        id: 8,
        name: "Thigh L".into(),
        parent: Some(1),
        local: Transform2D {
            position: Vec2f::new(0.0, -18.0),
            rotation: std::f32::consts::PI + 0.03,
            scale: Vec2f::ONE,
        },
        length: 66.0,
        rest_position: Vec2f::new(0.0, -18.0),
        rest_rotation: std::f32::consts::PI + 0.03,
        min_rotation: std::f32::consts::PI - 1.15,
        max_rotation: std::f32::consts::PI + 1.35,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Pant L".into(),
            offset: Vec2f::ZERO,
            fill: pants,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 24.0 },
            z_order: 1,
        }],
    };

    let shin_l = Bone {
        id: 9,
        name: "Shin L".into(),
        parent: Some(8),
        local: Transform2D {
            position: Vec2f::new(66.0, 0.0),
            rotation: 0.0,
            scale: Vec2f::ONE,
        },
        length: 62.0,
        rest_position: Vec2f::new(66.0, 0.0),
        rest_rotation: 0.0,
        min_rotation: 0.0,
        max_rotation: 2.25,
        pin_position: true,
        attachments: vec![
            Attachment {
                name: "Leg L".into(),
                offset: Vec2f::ZERO,
                fill: pants,
                stroke: outline,
                kind: ShapeKind::Capsule { width: 20.0 },
                z_order: 1,
            },
            Attachment {
                name: "Shoe L".into(),
                offset: Vec2f::new(64.0, 10.0),
                fill: shoe,
                stroke: outline,
                kind: ShapeKind::RoundedRect {
                    width: 18.0,
                    height: 36.0,
                    radius: 8.0,
                },
                z_order: 1,
            },
        ],
    };

    let thigh_r = Bone {
        id: 10,
        name: "Thigh R".into(),
        parent: Some(1),
        local: Transform2D {
            position: Vec2f::new(0.0, 18.0),
            rotation: std::f32::consts::PI - 0.03,
            scale: Vec2f::ONE,
        },
        length: 66.0,
        rest_position: Vec2f::new(0.0, 18.0),
        rest_rotation: std::f32::consts::PI - 0.03,
        min_rotation: std::f32::consts::PI - 1.35,
        max_rotation: std::f32::consts::PI + 1.15,
        pin_position: true,
        attachments: vec![Attachment {
            name: "Pant R".into(),
            offset: Vec2f::ZERO,
            fill: pants,
            stroke: outline,
            kind: ShapeKind::Capsule { width: 24.0 },
            z_order: 1,
        }],
    };

    let shin_r = Bone {
        id: 11,
        name: "Shin R".into(),
        parent: Some(10),
        local: Transform2D {
            position: Vec2f::new(66.0, 0.0),
            rotation: 0.0,
            scale: Vec2f::ONE,
        },
        length: 62.0,
        rest_position: Vec2f::new(66.0, 0.0),
        rest_rotation: 0.0,
        min_rotation: -2.25,
        max_rotation: 0.0,
        pin_position: true,
        attachments: vec![
            Attachment {
                name: "Leg R".into(),
                offset: Vec2f::ZERO,
                fill: pants,
                stroke: outline,
                kind: ShapeKind::Capsule { width: 20.0 },
                z_order: 1,
            },
            Attachment {
                name: "Shoe R".into(),
                offset: Vec2f::new(64.0, 10.0),
                fill: shoe,
                stroke: outline,
                kind: ShapeKind::RoundedRect {
                    width: 18.0,
                    height: 36.0,
                    radius: 8.0,
                },
                z_order: 1,
            },
        ],
    };

    let mut bones = vec![
        hip,
        torso,
        head,
        upper_arm_l,
        forearm_l,
        upper_arm_r,
        forearm_r,
        thigh_l,
        shin_l,
        thigh_r,
        shin_r,
    ];

    bones.extend(build_hand_rig(12, 5, "L", 1.0, 0, skin, outline));
    bones.extend(build_hand_rig(18, 7, "R", -1.0, 4, skin, outline));
    bones.extend(crate::skeleton206::build_anatomical_detail_bones());

    Character {
        id,
        name: name.into(),
        root_position: root_pos,
        rest_root_position: root_pos,
        bones,
        ik_chains: default_humanoid_ik_chains(),
        mouth_shape: MouthShape::Smile,
        blinking: false,
        scale: 1.0,
        flip_x: false,
        hair_style,
        hair_color,
        speech_text: String::new(),
        show_bubble: false,
        expression: Expression::Normal,
        outfit: OutfitKind::Casual,
        has_mustache: false,
        has_beard: false,
        has_bindi: false,
    }
}

/// Indian story villager shopkeeper (green kurta-dhoti + mustache).
pub fn preset_ramesh(id: u32, pos: Vec2f) -> Character {
    let mut c = build_character(
        id,
        "Ramesh",
        pos,
        ColorRgba::rgb(232, 176, 134),
        ColorRgba::rgb(52, 164, 72),
        ColorRgba::rgb(36, 124, 52),
        ColorRgba::rgb(244, 238, 224),
        ColorRgba::rgb(138, 84, 48),
        HairStyle::ShortCap,
        ColorRgba::rgb(38, 30, 36),
    );
    c.outfit = OutfitKind::KurtaDhoti;
    c.has_mustache = true;
    c.expression = Expression::Happy;
    c
}

/// Indian story woman character (orange/gold saree + hair bun + bindi).
pub fn preset_sita(id: u32, pos: Vec2f) -> Character {
    let mut c = build_character(
        id,
        "Sita",
        pos,
        ColorRgba::rgb(238, 184, 144),
        ColorRgba::rgb(236, 128, 34),
        ColorRgba::rgb(196, 86, 26),
        ColorRgba::rgb(218, 86, 38),
        ColorRgba::rgb(142, 68, 42),
        HairStyle::Bun,
        ColorRgba::rgb(36, 28, 32),
    );
    c.outfit = OutfitKind::Saree;
    c.has_bindi = true;
    c.expression = Expression::Surprised;
    c
}

/// Indian village elder (white beard + moustache + shawl).
pub fn preset_dada(id: u32, pos: Vec2f) -> Character {
    let mut c = build_character(
        id,
        "Dada ji",
        pos,
        ColorRgba::rgb(226, 178, 142),
        ColorRgba::rgb(228, 214, 184),
        ColorRgba::rgb(186, 170, 142),
        ColorRgba::rgb(242, 238, 228),
        ColorRgba::rgb(122, 82, 54),
        HairStyle::ShortCap,
        ColorRgba::rgb(228, 228, 232),
    );
    c.outfit = OutfitKind::ElderShawl;
    c.has_mustache = true;
    c.has_beard = true;
    c.expression = Expression::Normal;
    c
}

pub fn preset_chintu(id: u32, pos: Vec2f) -> Character {
    build_character(
        id,
        "Chintu",
        pos,
        ColorRgba::rgb(255, 214, 173),
        ColorRgba::rgb(68, 146, 232),
        ColorRgba::rgb(48, 114, 194),
        ColorRgba::rgb(64, 78, 108),
        ColorRgba::rgb(225, 86, 74),
        HairStyle::Spiky,
        ColorRgba::rgb(48, 38, 52),
    )
}

pub fn preset_meera(id: u32, pos: Vec2f) -> Character {
    build_character(
        id,
        "Meera",
        pos,
        ColorRgba::rgb(246, 200, 162),
        ColorRgba::rgb(232, 92, 138),
        ColorRgba::rgb(194, 62, 106),
        ColorRgba::rgb(112, 74, 148),
        ColorRgba::rgb(250, 194, 64),
        HairStyle::Ponytail,
        ColorRgba::rgb(62, 34, 28),
    )
}

pub fn preset_raju(id: u32, pos: Vec2f) -> Character {
    build_character(
        id,
        "Raju",
        pos,
        ColorRgba::rgb(234, 184, 142),
        ColorRgba::rgb(62, 176, 112),
        ColorRgba::rgb(42, 140, 86),
        ColorRgba::rgb(88, 72, 58),
        ColorRgba::rgb(244, 136, 48),
        HairStyle::Cap,
        ColorRgba::rgb(238, 86, 54),
    )
}

/// Builds a starter 2D outdoor scene with a jointed demo character ("Chintu") and scenic props.
pub fn demo_scene() -> Scene {
    let chintu = preset_chintu(1, Vec2f::new(0.0, 45.0));

    let props = vec![
        Prop {
            id: 1,
            name: "Park Tree".into(),
            kind: PropKind::Tree,
            position: Vec2f::new(-285.0, 183.0),
            scale: 1.05,
            color: ColorRgba::rgb(72, 168, 76),
            behind: true,
        },
        Prop {
            id: 2,
            name: "Bush".into(),
            kind: PropKind::Bush,
            position: Vec2f::new(225.0, 183.0),
            scale: 0.95,
            color: ColorRgba::rgb(88, 180, 82),
            behind: true,
        },
    ];

    Scene {
        name: "Sunny Park".into(),
        place: PlaceKind::SunnyPark,
        sky_top: ColorRgba::rgb(96, 178, 250),
        sky_bottom: ColorRgba::rgb(208, 240, 255),
        hill_color: ColorRgba::rgb(112, 194, 96),
        ground_color: ColorRgba::rgb(78, 162, 72),
        characters: vec![chintu],
        props,
        camera: Camera2D::default(),
        bg_image_path: None,
        sprites: Vec::new(),
        strokes: Vec::new(),
        show_builtin_shapes: true,
        framing_mode: FramingMode::Fit,
        audio_tracks: Vec::new(),
        audio_duration_policy: crate::audio::AudioDurationPolicy::PadToTimeline,
    }
}

fn build_hand_rig(
    base_id: u32,
    forearm_id: u32,
    side: &str,
    thumb_sign: f32,
    palm_z: i32,
    skin: ColorRgba,
    outline: ColorRgba,
) -> Vec<Bone> {
    let hand_id = base_id;
    let finger_z = palm_z - 1;

    let hand = Bone {
        id: hand_id,
        name: format!("Hand {side}"),
        parent: Some(forearm_id),
        local: Transform2D {
            position: Vec2f::new(50.0, 0.0),
            rotation: 0.0,
            scale: Vec2f::ONE,
        },
        length: 20.0,
        rest_position: Vec2f::new(50.0, 0.0),
        rest_rotation: 0.0,
        min_rotation: -1.15,
        max_rotation: 1.15,
        pin_position: true,
        attachments: vec![Attachment {
            name: format!("Palm {side}"),
            offset: Vec2f::new(9.5, 0.0),
            fill: skin,
            stroke: outline,
            kind: ShapeKind::RoundedRect {
                width: 21.0,
                height: 22.0,
                radius: 8.0,
            },
            z_order: palm_z,
        }],
    };

    let specs: [(&str, f32, f32, f32, f32, f32); 5] = [
        ("Thumb", 9.0, thumb_sign * 9.5, thumb_sign * 0.88, 13.5, 6.2),
        (
            "Index",
            17.5,
            thumb_sign * 7.5,
            thumb_sign * 0.24,
            15.5,
            5.4,
        ),
        (
            "Middle",
            18.5,
            thumb_sign * 2.5,
            thumb_sign * 0.05,
            17.5,
            5.4,
        ),
        (
            "Ring",
            18.0,
            thumb_sign * -2.6,
            thumb_sign * -0.10,
            16.0,
            5.2,
        ),
        (
            "Pinky",
            16.0,
            thumb_sign * -7.4,
            thumb_sign * -0.28,
            12.5,
            4.7,
        ),
    ];

    let mut out = Vec::with_capacity(6);
    out.push(hand);

    for (i, (fname, ax, ay, rot, len, width)) in specs.into_iter().enumerate() {
        out.push(Bone {
            id: base_id + 1 + i as u32,
            name: format!("{fname} {side}"),
            parent: Some(hand_id),
            local: Transform2D {
                position: Vec2f::new(ax, ay),
                rotation: rot,
                scale: Vec2f::ONE,
            },
            length: len,
            rest_position: Vec2f::new(ax, ay),
            rest_rotation: rot,
            min_rotation: rot - 0.85,
            max_rotation: rot + 0.85,
            pin_position: true,
            attachments: vec![Attachment {
                name: format!("{fname} {side}"),
                offset: Vec2f::ZERO,
                fill: skin,
                stroke: outline,
                kind: ShapeKind::Capsule { width },
                z_order: finger_z,
            }],
        });
    }

    out
}
