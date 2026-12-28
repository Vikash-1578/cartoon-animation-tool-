# Cartoon Maker Pro (Rust 2D Studio)

A fast, lightweight **2D skeletal cartoon animation studio** written in **Rust** (`eframe`/`egui` + `serde_json` + pure-Rust SDF software renderer + `ffmpeg` MP4 export).

![Demo Cartoon Frame](demo_frame.png)

## Features
- **Full 23-Bone Skeletal Rig:** Head, Torso, Hip, Arms, Legs, Palms, and **10 individually articulated fingers** (Thumb, Index, Middle, Ring, Pinky).
- **Anatomical Joint Limits & Pinned Neck:** Elbows and knees only bend in the correct direction; the head stays locked to the neck socket.
- **Two-Bone IK Solver:** Drag the green rings on hands or feet directly in the viewport to bend the entire arm or leg automatically (works with scaling and horizontal flip).
- **Two-Pass Smooth Limb Rendering:** Seamless elbows, knees, and wrists with zero dark circle seams.
- **Multi-Character Studio:** Built-in presets (**Chintu**, **Meera**, **Raju**), custom colors, **5 hair styles** (`Short`, `Spiky`, `Ponytail`, `Curly`, `Cap`), scale, flip X, and speech bubbles (live viewport).
- **Places & Props:** **5 backgrounds** (`Sunny Park`, `Sunset City`, `Night Forest`, `Classroom`, `Clean Studio`) and **6 props** (`Tree`, `Bush`, `House`, `Balloon`, `Bench`, `Lamp Post`).
- **Animation Timeline:** Play/Pause/Stop/Loop, scrubber, diamond keyframes, Auto-Key, easing (`Smooth`, `Linear`, `Ease In`, `Ease Out`), and **4 presets** (`Wave`, `Walk`, `Talk`, `Jump`).
- **Automatic Lip-Sync:** Generate mouth visemes from Hindi/Hinglish/English dialogue text or from 8-bit/16-bit PCM `.wav` audio.
- **JSON Save/Load:** Save and reload full scenes, poses, and animations as `.cartoon.json` (see `demo_scene.cartoon.json`).
- **Headless MP4 Export (GUI & CLI):** Pure-Rust anti-aliased renderer piped directly into `ffmpeg` (`H.264 yuv420p`) for `720p`, `1080p`, and vertical `9:16` Shorts/Reels.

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
