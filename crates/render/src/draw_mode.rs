//! How a frame's shapes are drawn: lit as the game shows them, or one of the views the editor
//! offers for looking into a scene (its colours alone, its triangles as lines, which way its
//! surfaces face, or the light alone falling on plain grey).
//!
//! The mode reaches the shaders as `globals.view_mode.x` ([`DrawMode::index`]); the lines of the
//! wireframe modes are a pass of their own (line lists, which every GPU and the web draw).

use serde::{Deserialize, Serialize};

/// How a frame draws its shapes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DrawMode {
    /// As the game shows them: lit, shadowed, with post-processing.
    #[default]
    Lit,
    /// Each surface's own colour and images, without light, shadow or post-processing.
    Unlit,
    /// Only the edges of the triangles, as lines over the background.
    Wireframe,
    /// Lit, with the edges of the triangles drawn over the shapes.
    LitWireframe,
    /// Which way each point of a surface faces, as a colour: x red, y green, z blue.
    Normals,
    /// The light alone: every surface plain light grey, lit and shadowed, without post-processing.
    Lighting,
}

impl DrawMode {
    /// Every mode, in the order the editor offers them.
    pub const ALL: [DrawMode; 6] = [DrawMode::Lit, DrawMode::Unlit, DrawMode::Wireframe, DrawMode::LitWireframe, DrawMode::Normals, DrawMode::Lighting];

    /// As commands and saved settings spell it.
    pub fn key(self) -> &'static str {
        match self {
            DrawMode::Lit => "lit",
            DrawMode::Unlit => "unlit",
            DrawMode::Wireframe => "wireframe",
            DrawMode::LitWireframe => "litWireframe",
            DrawMode::Normals => "normals",
            DrawMode::Lighting => "lighting",
        }
    }

    /// The mode spelt `key`, if there is one.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == key)
    }

    /// The name the editor shows (English; translated where shown).
    pub fn label(self) -> &'static str {
        match self {
            DrawMode::Lit => "Lit",
            DrawMode::Unlit => "Unlit",
            DrawMode::Wireframe => "Wireframe",
            DrawMode::LitWireframe => "Lit with Wireframe",
            DrawMode::Normals => "Normals",
            DrawMode::Lighting => "Lighting Only",
        }
    }

    /// The number the shaders read it by (`globals.view_mode.x`).
    pub fn index(self) -> f32 {
        match self {
            DrawMode::Lit => 0.0,
            DrawMode::Unlit => 1.0,
            DrawMode::Wireframe => 2.0,
            DrawMode::LitWireframe => 3.0,
            DrawMode::Normals => 4.0,
            DrawMode::Lighting => 5.0,
        }
    }

    /// Whether the shapes' surfaces are drawn (all but the bare wireframe).
    pub fn fills(self) -> bool {
        self != DrawMode::Wireframe
    }

    /// Whether the triangles' edges are drawn as lines.
    pub fn wires(self) -> bool {
        matches!(self, DrawMode::Wireframe | DrawMode::LitWireframe)
    }

    /// Whether the picture gets the scene's post-processing: only the lit modes, so the others
    /// show their plain values.
    pub fn shows_effects(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe)
    }
}

#[cfg(test)]
mod tests {
    use super::DrawMode;

    #[test]
    fn every_mode_reads_back_from_its_key_and_has_its_own_shader_number() {
        for mode in DrawMode::ALL {
            assert_eq!(DrawMode::from_key(mode.key()), Some(mode));
            assert_eq!(serde_json::to_value(mode).ok(), Some(serde_json::Value::String(mode.key().to_owned())), "saved as its key");
        }
        let mut numbers: Vec<i32> = DrawMode::ALL.iter().map(|m| m.index() as i32).collect();
        numbers.dedup();
        assert_eq!(numbers.len(), DrawMode::ALL.len());
        assert_eq!(DrawMode::from_key("xray"), None);
    }
}
