//! Embeds the built-in face that Text Labels naming no font fall back on in pictures drawn
//! without a window (`scene.render`): Inter Regular from the craft-fonts checkout that
//! `CRAFT_FONTS_DIR` names (its Latin manifest, `fonts/latin-manifest.txt`). Without a checkout,
//! or for the web, the face is `None`, and such labels are left out of the picture with a warning
//! that says why.

use std::path::{Path, PathBuf};

/// The family and style embedded, as the manifest spells them.
const FACE: (&str, &str) = ("Inter", "Regular");

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_DIR");
    let Some(out) = std::env::var_os("OUT_DIR") else {
        println!("cargo::error=OUT_DIR is not set");
        return;
    };
    let table = match face() {
        Some((name, path)) => format!("Some(({name:?}, include_bytes!({:?}) as &[u8]))", path.display().to_string()),
        None => "None".to_owned(),
    };
    if let Err(e) = std::fs::write(Path::new(&out).join("builtin_face.rs"), table) {
        println!("cargo::error=cannot write the built-in face's table: {e}");
    }
}

/// The face's name and file in the checkout, if there is one to embed.
fn face() -> Option<(String, PathBuf)> {
    if craft_fonts_build::target_is_wasm() {
        return None;
    }
    let dir = std::env::var_os("CRAFT_FONTS_DIR").filter(|d| !d.is_empty()).map(PathBuf::from)?;
    let manifest = dir.join("fonts/latin-manifest.txt");
    println!("cargo::rerun-if-changed={}", manifest.display());
    let text = match std::fs::read_to_string(&manifest) {
        Ok(text) => text,
        Err(e) => {
            println!("cargo::warning=building without a built-in face for Text Labels: cannot read {}: {e}", manifest.display());
            return None;
        }
    };
    let entries = match craft_fonts_build::parse_manifest(&text) {
        Ok(entries) => entries,
        Err(e) => {
            println!("cargo::warning=building without a built-in face for Text Labels: {} line {}: {}", manifest.display(), e.line, e.reason);
            return None;
        }
    };
    let Some(entry) = entries.iter().find(|e| e.family == FACE.0 && e.style == FACE.1 && e.index == 0) else {
        println!("cargo::warning=building without a built-in face for Text Labels: {} lists no {} {}", manifest.display(), FACE.0, FACE.1);
        return None;
    };
    let path = dir.join(&entry.file);
    if !path.is_file() {
        println!("cargo::warning=building without a built-in face for Text Labels: {} is missing", path.display());
        return None;
    }
    println!("cargo::rerun-if-changed={}", path.display());
    Some((format!("{} {}", entry.family, entry.style), path))
}
