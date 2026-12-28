# Cartoon Studio v0.2 (Rust 2D Animation Tool)

A fast, lightweight **general-purpose 2D cartoon creation & rigging studio** written in **Rust** (`eframe`/`egui` + `image` + `serde_json` + `ffmpeg` MP4 export) — inspired by **Blender 2D (Grease Pencil), Moho, and Spine**.

![Demo Cartoon Frame](demo_frame.png)

## Tool Modes & Features
- **Blender-Style Mode Switcher:** `Pose / IK` | `Draw` (freehand vector strokes, attachable to ANY bone!) | `Erase` | `Move Sprite`
- **Custom Artwork Import (PNG / JPG):**
  - Import ANY painted background image (`Set BG`).
  - Import ANY transparent PNG cutout sprite (head, torso, arm, prop, hand, animal part) and **attach it directly to any bone** with live Offset, Rotation, Scale, Opacity, Z-Order, and Flip X.
  - Toggle `Show Built-in Body Shapes` off or click **`New Blank`** to build 100% original cartoons from scratch!
- **Custom Bone Armature Builder:** `+ Child Bone`, `+ Root Bone`, `Delete`, Rename, custom Length, Pin to Parent Socket, and editable Min/Max Joint Angle Limits.
- **Full 206-Bone Human Skeleton Starter Rig + Two-Bone IK:** 23 primary animated bones (IDs 1–23, including 10 fingers) + 183 anatomical sub-bones (IDs 24–206: full spine, rib cage, skull/face/ossicles, pelvis, shoulder girdle, ulnae, carpals/metacarpals/phalanges, patellae/fibulae, tarsals/metatarsals/toes) with a `206` canvas toggle and bone search filter. Drag green rings on hands/feet to bend arms & legs automatically (supports scale & flip X) + two-pass smooth joints.
- **Freehand Grease Pencil Drawing:** Draw directly on the canvas or onto a selected bone (moves with the bone during animation!), `Ctrl+Z` undo, Erase tool.
- **Multi-Character, Places & Props:** Built-in presets, 6 places (incl. `Jungle Village`), 10 props (incl. `Hut`, `Chulha + Fire`, `Matka + Steam`), outfits, expressions, and speech bubbles.
- **Animation Timeline:** Play/Pause/Stop/Loop, scrubber, diamond keyframes, Auto-Key, easing, and `Wave` / `Walk` / `Talk` / `Jump` presets.
- **Automatic Lip-Sync:** Text-to-Lip-Sync (Hindi/Hinglish/English) + 8-bit/16-bit PCM `.wav` analysis (muxed into MP4!).
- **Headless MP4 Export (GUI & CLI):** Renders custom BG images + PNG sprites + freehand strokes + animations straight to `H.264 yuv420p` `.mp4` (`720p`, `1080p`, `9:16 Shorts`).

## Requirements
- Rust (`cargo` / `rustc`)
- `ffmpeg` on `PATH` (for MP4 video export)

## Run the Studio UI
```powershell
cargo run --release
```

## Export Video via CLI
Render the multi-shot **Jungle Dhaba** Hindi Kahani demo (2 shots, camera zoom/pan, animated fire & rising steam, lip-sync):
```powershell
.\target\release\cartoon-maker.exe --demo-story --out jungle_dhaba_demo.mp4 --width 1280 --height 720 --fps 30
```

Render any lightweight multi-shot `.story.json` file:
```powershell
.\target\release\cartoon-maker.exe --story my_story.story.json --out full_kahani.mp4 --width 1280 --height 720 --fps 30
```

Render the built-in showcase demo (`Chintu` & `Meera`):
```powershell
.\target\release\cartoon-maker.exe --demo-video --out demo_cartoon.mp4 --width 1280 --height 720 --fps 30
```

Render any saved `.cartoon.json` project:
```powershell
.\target\release\cartoon-maker.exe --render demo_scene.cartoon.json --out video.mp4 --width 1280 --height 720 --fps 30
```

Vertical YouTube Shorts / Reels (`9:16`):
```powershell
.\target\release\cartoon-maker.exe --render demo_scene.cartoon.json --out shorts.mp4 --width 720 --height 1280 --fps 30
```

## Run Tests
```powershell
cargo test
```

## Media and recovery

Open a project from any working directory. Preview and export resolve image paths relative to the project. Save As keeps references pointing to the original assets, including paths inside undo history. Moving just the JSON does not move those assets.

For an independent copy, use a new destination directory and move the resulting folder as a unit.

```powershell
cargo run --release --locked -- --generate-fixture robu --out robu
cargo run --release --locked -- --package robu/robu.cartoon.json --out portable-robu
cargo run --release --locked -- --render portable-robu/project.cartoon.json --out robu.mp4 --fps 24
```

Package copies referenced backgrounds, sprites, mesh textures and WAV tracks. Check the input project and referenced files before sharing. Missing media blocks packaging. Existing destinations are never merged.

Each editor session owns a separate recovery snapshot. A local file lock keeps live snapshots out of other recovery lists and is released by the OS on exit. This protects recovery snapshots, not concurrent edits of the same original project file. Use Rust 1.89 or newer for standard-library file locking.
