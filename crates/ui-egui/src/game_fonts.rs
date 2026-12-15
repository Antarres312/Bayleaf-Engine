//! The project's fonts in egui, for the text of game interfaces in the Game view, the interface
//! preview and the player: a style's `fontFamily` (with the file of its family that has the
//! `fontWeight` and `italic` asked for, beside it), else the game's font for the language it plays
//! in (Project Settings > Game Text), else the built-in face.
//!
//! Each file becomes an egui font family of its own, whose fallbacks are the editor's faces, so a
//! letter the file lacks still shows. A file is registered once (again when it changes); egui takes
//! it from the next frame, and until then its text draws in the built-in face.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bayleaf_engine::Session;
use bayleaf_engine::project_cmds::TextSettings;
use bayleaf_render::assets::font;

/// Gives `cache` the program's own face for text in the world that names no font (when the game
/// has none either): the first of egui's faces for ordinary text. Only the first time.
pub fn give_fallback(ctx: &egui::Context, cache: &mut bayleaf_render::assets::AssetCache) {
    if cache.fallback_tried() {
        return;
    }
    let bytes = ctx.fonts(|f| {
        let definitions = f.definitions();
        let first = definitions.families.get(&egui::FontFamily::Proportional).and_then(|names| names.first())?;
        definitions.font_data.get(first).map(|data| (*data.font).as_ref().to_vec())
    });
    if let Some(bytes) = bytes {
        // A face that does not bake leaves labels without a font undrawn; the frame says so.
        let _ = cache.set_fallback_font(&bytes);
    }
}

/// Project Settings' fonts, and the files registered with egui.
#[derive(Default)]
pub struct GameFonts {
    /// Project Settings > Game Text, as the session last had them.
    settings: Option<TextSettings>,
    /// By the file asked for, weight and slant: when the asked file changed, and the file drawn.
    variants: HashMap<(PathBuf, u16, bool), (Option<SystemTime>, PathBuf)>,
    /// Files that do not read as fonts, with when they changed, so they are not read every frame.
    broken: HashMap<PathBuf, Option<SystemTime>>,
}

impl GameFonts {
    /// Takes Project Settings > Game Text as the session has them now.
    pub fn refresh(&mut self, session: &Session) {
        self.settings = Some(session.text_settings());
    }

    /// The language the game starts in, as Project Settings say (English outside a project).
    pub fn default_language(&self) -> String {
        self.settings.as_ref().map_or_else(|| "en".to_owned(), |s| s.default_language.clone())
    }

    /// The font file Project Settings give `language` itself (not the game's font), relative to
    /// the project: the face a language menu writes the language's name in.
    pub fn own_font(&self, language: &str) -> Option<String> {
        let settings = self.settings.as_ref()?;
        settings.fonts.iter().find(|(code, _)| code.eq_ignore_ascii_case(language)).map(|(_, f)| f.clone()).filter(|f| !f.is_empty())
    }

    /// The egui family text in `style` draws in while the game plays in `language`, its files
    /// relative to `base`.
    pub fn family(&mut self, ctx: &egui::Context, base: &Path, style: &bayleaf_interface::Style, language: &str) -> egui::FontFamily {
        let named = if style.font_family.is_empty() {
            match self.settings.as_ref().and_then(|s| s.font_for(language)) {
                Some(font) => font.to_owned(),
                None => return egui::FontFamily::Proportional,
            }
        } else {
            style.font_family.clone()
        };
        let asked = base.join(&named);
        let stamp = bayleaf_core::files::modified(&asked);
        let key = (asked.clone(), style.font_weight, style.italic);
        let drawn = match self.variants.get(&key) {
            Some((when, drawn)) if *when == stamp => drawn.clone(),
            _ => {
                let drawn = font::variant(&asked, style.font_weight, style.italic);
                self.variants.insert(key, (stamp, drawn.clone()));
                drawn
            }
        };
        self.register(ctx, &drawn).unwrap_or(egui::FontFamily::Proportional)
    }

    /// `path`'s egui family, registered when it is not yet; `None` while it is not usable (it does
    /// not read, or egui takes it from the next frame).
    fn register(&mut self, ctx: &egui::Context, path: &Path) -> Option<egui::FontFamily> {
        let stamp = bayleaf_core::files::modified(path);
        let when = stamp.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let name = format!("game font {} {when}", path.display());
        let family = egui::FontFamily::Name(name.as_str().into());
        let known = |ctx: &egui::Context| ctx.fonts(|f| f.definitions().families.contains_key(&family));
        if known(ctx) {
            return Some(family);
        }
        if self.broken.get(path).is_some_and(|seen| *seen == stamp) {
            return None;
        }
        // Read as a font here first: a file egui cannot read would stop all text drawing.
        let Ok(bytes) = font::read_font(path).and_then(|bytes| font::font_info(&bytes).map(|_| bytes)) else {
            self.broken.insert(path.to_path_buf(), stamp);
            return None;
        };
        let mut definitions = ctx.fonts(|f| f.definitions().clone());
        let fallbacks = definitions.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        definitions.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        definitions.families.insert(family.clone(), std::iter::once(name).chain(fallbacks).collect());
        ctx.set_fonts(definitions);
        ctx.request_repaint();
        known(ctx).then_some(family)
    }
}
