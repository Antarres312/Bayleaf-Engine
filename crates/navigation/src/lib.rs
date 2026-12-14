//! L4: navigation, an opt-in module (the engine's `navigation` feature). Walkable ground is baked
//! from a scene's colliders into a grid of cells for each Navigation Area ([`bake`], [`grid`]),
//! paths are found on it and across Navigation Links ([`path`]), and agents follow them while
//! going around each other ([`crowd`]). [`gather`] reads what these need from a scene. On the
//! ground it works in 3D (floors above floors, slopes, steps); flat, on the XY plane for 2D games.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod bake;
pub mod crowd;
pub mod gather;
pub mod grid;
pub mod obstacle;
pub mod path;

pub use bake::{BakeSettings, Geometry, Shape2, bake};
pub use crowd::{AgentParams, Crowd, Status};
pub use grid::NavGrid;
pub use obstacle::Obstacle;
pub use path::{Link, LinkKind, Waypoint, find_path, find_path_at, find_path_avoiding};

/// The extension of baked navigation files.
pub const EXTENSION: &str = "bnav";

#[cfg(test)]
mod tests;
