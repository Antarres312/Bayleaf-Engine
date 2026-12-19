//! Value to Color, as material graphs and visual scripts both have it: its settings (colour stops
//! and how it goes from one to the next), what it says of itself, and the colour it gives at a
//! value, worked out as each domain's compiled code works it out. The compile steps stay with their
//! domains (`crates/render/src/material.rs`, `crates/script/src/visual.rs`).

use crate::{Graph, SettingDef, SettingKind, Stop};

/// How a Value to Color goes from one stop's colour to the next: evenly, all at once on reaching
/// the next stop (hard bands), or easing in and out.
pub const INTERPOLATIONS: &[&str] = &["Linear", "Constant", "Smooth"];

/// A Value to Color's stops until it is given its own: black at 0 to white at 1.
pub const DEFAULT_STOPS: &[Stop] = &[Stop::new(0.0, [0.0, 0.0, 0.0, 1.0]), Stop::new(1.0, [1.0, 1.0, 1.0, 1.0])];

/// A Value to Color's settings.
pub const SETTINGS: &[SettingDef] = &[
    SettingDef::new("stops", "Color Stops", SettingKind::Stops(DEFAULT_STOPS)),
    SettingDef::new("interpolation", "Interpolation", SettingKind::Choice(INTERPOLATIONS)),
];

/// Words the node menu finds Value to Color by.
pub const SEARCH: &[&str] = &["ramp", "bands", "stops", "palette", "toon", "cel", "lookup"];

/// What a Value to Color does.
pub const DESCRIPTION: &str = "A colour for a value from 0 to 1, picked along colour stops: below the first stop its colour, above the last the last one's. Interpolation Linear blends evenly from one stop to the next, Smooth eases in and out, Constant keeps each stop's colour up to the next (hard bands, for cel shading). Up to 16 stops, each with a position and a colour with alpha.";

/// A Value to Color's stops as the node keeps them (in their order there), or its defaults.
pub fn stops_of(graph: &Graph, node: u32) -> Vec<Stop> {
    graph.value(node, "stops").and_then(crate::as_stops).filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT_STOPS.to_vec())
}

/// A Value to Color's stops, as [`stops_of`], in order of position (equal ones in the order given).
pub fn ramp_stops(graph: &Graph, node: u32) -> Vec<Stop> {
    let mut stops = stops_of(graph, node);
    sort_stops(&mut stops);
    stops
}

/// A Value to Color's interpolation, as its place in [`INTERPOLATIONS`] (Linear when unset).
pub fn interpolation_of(graph: &Graph, node: u32) -> usize {
    let chosen = graph.value(node, "interpolation").and_then(|v| v.as_str()).unwrap_or_default();
    INTERPOLATIONS.iter().position(|c| *c == chosen).unwrap_or(0)
}

/// Puts stops in order of position, equal ones in the order given.
pub fn sort_stops(stops: &mut [Stop]) {
    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
}

/// How far a Value to Color has gone from the stop at `a` (0) to the next one at `b` (1) at
/// `value`, by `interpolation` (of [`INTERPOLATIONS`]). Equal stops make a hard edge.
pub fn step(value: f32, a: f32, b: f32, interpolation: usize) -> f32 {
    if interpolation == 1 {
        return f32::from(u8::from(value >= b));
    }
    let t = ((value - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    if interpolation == 2 { t * t * (3.0 - 2.0 * t) } else { t }
}

/// The colour with alpha a Value to Color gives at `value`, from `stops` in order of position:
/// the first stop's colour, each next one's blended in as far as the value has gone towards it.
pub fn ramp_color(stops: &[Stop], interpolation: usize, value: f32) -> [f32; 4] {
    let mut color = stops.first().map_or([0.0; 4], |s| s.color);
    for pair in stops.windows(2) {
        if let [a, b] = pair {
            let t = step(value, a.position, b.position, interpolation);
            for (c, to) in color.iter_mut().zip(b.color) {
                *c += (to - *c) * t;
            }
        }
    }
    color
}
