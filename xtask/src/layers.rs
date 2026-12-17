//! Layer map. A crate may depend only on Bayleaf crates in a strictly lower layer.
//! Register every new crate here in the same change that adds it.

pub const LAYERS: &[(&str, u8)] = &[
    ("bayleaf-core", 0),
    // Guest-side SDK for game scripts; the engine never depends on it.
    ("bayleaf-script-sdk", 0),
    ("bayleaf-ecs", 1),
    ("bayleaf-scene", 2),
    ("bayleaf-assets", 2),
    ("bayleaf-graph", 2),
    ("bayleaf-interface", 2),
    // Curves of points with handles; the engine's splines feature and scripts sample them.
    ("bayleaf-spline", 2),
    ("bayleaf-render", 3),
    // The API plugins are written against (docs/plugins.md): the ECS and the scene's types, built
    // into a program or into a plugin's WebAssembly.
    ("bayleaf-plugin-api", 3),
    ("bayleaf-animation", 3),
    // The renderer's drawing paths, on the base in bayleaf-render.
    ("bayleaf-render3d", 4),
    ("bayleaf-render2d", 4),
    ("bayleaf-script", 4),
    ("bayleaf-gameplay", 4),
    // Behaviour trees: their catalog, compiler and runner; the engine gives them the world.
    ("bayleaf-behaviour", 4),
    ("bayleaf-streaming", 4),
    ("bayleaf-navigation", 4),
    // Terrain and scattering: draws through the renderer, so above it.
    ("bayleaf-terrain", 4),
    ("bayleaf-particles", 4),
    ("bayleaf-physics", 4),
    ("bayleaf-audio", 4),
    ("bayleaf-engine", 5),
    ("bayleaf-ui-egui", 6),
    ("bayleaf-automation", 6),
    ("bayleaf", 7),
    ("bayleaf-cli", 7),
    ("bayleaf-player", 7),
    // Internal performance benchmark (bench/README.md).
    ("bayleaf-bench", 7),
    ("bayleaf-bench-physics", 7),
];

/// UI crates that nothing below layer 6 may use.
pub const UI_ONLY: &[&str] = &["egui", "egui-wgpu", "egui_dock", "eframe", "winit", "rfd"];

pub fn layer_of(name: &str) -> Option<u8> {
    LAYERS.iter().find(|(n, _)| *n == name).map(|(_, l)| *l)
}
