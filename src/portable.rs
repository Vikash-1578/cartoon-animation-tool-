use crate::project::{load_project, save_project, ProjectFile};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub fn paths(
    p: &mut ProjectFile,
    mut visit: impl FnMut(&mut String) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(bg) = &mut p.scene.bg_image_path {
        visit(bg)?;
    }
    for sp in &mut p.scene.sprites {
        visit(&mut sp.path)?;
    }
    for a in &mut p.scene.audio_tracks {
        visit(&mut a.path)?;
    }
    for clip in p
        .character_clips
        .values_mut()
        .chain(std::iter::once(&mut p.clip))
    {
        if let Some(a) = &mut clip.audio_path {
            visit(a)?;
        }
    }
    Ok(())
}

/// Preserve the identity of existing and temporarily offline media across Save As.
pub fn rebase(path: &mut String, from: &Path, to: &Path) {
    if path.trim().is_empty() || Path::new(path.trim()).is_absolute() || from == to {
        return;
    }
    let src = from.join(path.trim());
    let mut prefix = PathBuf::new();
    for ancestor in to.ancestors() {
        if let Ok(tail) = src.strip_prefix(ancestor) {
            *path = prefix.join(tail).to_string_lossy().replace('\\', "/");
            return;
        }
        prefix.push("..");
    }
    *path = src.to_string_lossy().into_owned();
}

/// Create an independent bundle. Never merge into an existing destination.
pub fn package(src: &Path, out: &Path) -> Result<PathBuf, String> {
    let mut project = load_project(src)?;
    let mut copies = BTreeMap::new();
    let mut files = Vec::new();
    paths(&mut project, |raw| {
        if raw.trim().is_empty() {
            return Ok(());
        }
        let p = crate::assets::resolve_asset_path(raw, src.parent());
        if !p.is_file() {
            return Err(format!("Missing asset: {}", p.display()));
        }
        let key = p.canonicalize().map_err(|e| e.to_string())?;
        let name = p.file_name().unwrap().to_string_lossy();
        let rel = copies.entry(key).or_insert_with(|| {
            let dest = format!("assets/{:04}-{name}", files.len());
            files.push((p.clone(), dest.clone()));
            dest
        });
        *raw = rel.clone();
        Ok(())
    })?;
    fs::create_dir(out).map_err(|e| format!("Choose a new folder for the package: {e}"))?;
    let target = out.join("project.cartoon.json");
    let result = (|| {
        fs::create_dir(out.join("assets")).map_err(|e| e.to_string())?;
        for (source, rel) in &files {
            let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
            let mut dest = fs::File::create_new(out.join(rel)).map_err(|e| e.to_string())?;
            std::io::copy(&mut input, &mut dest).map_err(|e| e.to_string())?;
            dest.sync_all().map_err(|e| e.to_string())?;
        }
        save_project(&target, &project)
    })();
    result.map_err(|e| format!("Incomplete bundle in {}: {e}", out.display()))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundle_reopens_after_source_removed_and_rejects_overwrite() {
        let root = std::env::temp_dir().join(crate::recovery::new_doc_id());
        let src = crate::fixtures::generate_robu_fixture(&root.join("source")).unwrap();
        let out = root.join("bundle");
        let target = package(&src, &out).unwrap();
        assert!(package(&src, &out).is_err());
        fs::remove_dir_all(root.join("source")).unwrap();
        let mut p = load_project(&target).unwrap();
        paths(&mut p, |name| {
            assert!(out.join(name).is_file());
            Ok(())
        })
        .unwrap();
        assert!(p.scene.sprites.iter().any(|s| s.mesh.is_some()));
        fs::remove_dir_all(root).unwrap();
    }
}
