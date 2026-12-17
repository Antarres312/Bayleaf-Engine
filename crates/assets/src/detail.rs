//! Levels of detail: a model made with simpler copies of its shapes for when it is far away. The
//! copies are nodes named for their level, as Blender's objects export: `Rock_LOD0` is the full
//! rock, `Rock_LOD1` a simpler one, `Rock_LOD2` simpler still. A node without such a name is in
//! every level. The renderer picks a level by how much of the screen the model covers.

use std::collections::HashSet;

/// Most levels a model has, the full one included.
pub const MAX_LEVELS: u32 = 8;

/// Share of the screen's height below which a model drawn at its first level switches to the
/// next, unless its import settings say otherwise; each further level switches at half the size
/// of the one before.
pub const DEFAULT_SIZE: f32 = 0.4;

/// A node name's level: `Rock_LOD1` (or `Rock.LOD1`, `Rock-lod1`, `Rock LOD1`) is `("Rock", 1)`.
/// `None` for a name without one, or with a level past the last.
pub fn tagged(name: &str) -> Option<(&str, u32)> {
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 2 {
        return None;
    }
    let (rest, number) = name.split_at(name.len() - digits);
    let level: u32 = number.parse().ok()?;
    let at = rest.len().checked_sub(3)?;
    if !rest.is_char_boundary(at) || !rest[at..].eq_ignore_ascii_case("lod") {
        return None;
    }
    let base = rest[..at].strip_suffix(['_', '.', '-', ' '])?;
    (!base.is_empty() && level < MAX_LEVELS).then_some((base, level))
}

/// How many levels nodes named `names` give: 1 when none is named for a level.
pub fn level_count(names: &[String]) -> u32 {
    names.iter().filter_map(|n| tagged(n)).map(|(_, level)| level + 1).max().unwrap_or(1)
}

/// The nodes (by index into `names`) left out of level `level`: a node named for a level is in it
/// when its level is the highest of its name's levels up to `level` (or, when its name has none up
/// to it, the lowest it has).
pub fn left_out(names: &[String], level: u32) -> HashSet<usize> {
    let tags: Vec<Option<(&str, u32)>> = names.iter().map(|n| tagged(n)).collect();
    let chosen = |base: &str| {
        let levels = tags.iter().flatten().filter(|(b, _)| *b == base).map(|(_, l)| *l);
        levels.clone().filter(|l| *l <= level).max().or_else(|| levels.min())
    };
    tags.iter().enumerate().filter_map(|(i, tag)| tag.filter(|(base, l)| chosen(base) != Some(*l)).map(|_| i)).collect()
}

/// The level of `count` to draw at `size`, the share of the screen's height the model covers:
/// level 1 below `first`, each next one below half the size of the one before.
pub fn level_for(size: f32, first: f32, count: usize) -> usize {
    let mut level = 0;
    let mut below = first;
    while level + 1 < count && size < below {
        level += 1;
        below *= 0.5;
    }
    level
}

/// Share of a switch's size over which the level before fades out as the next fades in.
pub const FADE: f32 = 0.2;

/// How far the switch to the level [`level_for`] gives has come at `size`, from just past 0 where
/// it starts to 1: `None` when it is done, or for the first level. Over the last [`FADE`] of a
/// level's sizes the level before still shows where this one does not, so the switch is not seen.
pub fn fading(size: f32, first: f32, count: usize) -> Option<f32> {
    let level = level_for(size, first, count);
    let level = i32::try_from(level).ok().filter(|l| *l > 0)?;
    // The size below which this level starts.
    let start = first * 0.5f32.powi(level - 1);
    let done = (start - size) / (start * FADE);
    (done < 1.0).then_some(done.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_their_level_and_a_name_without_one_is_in_every_level() {
        assert_eq!(tagged("Rock_LOD0"), Some(("Rock", 0)));
        assert_eq!(tagged("Rock.lod2"), Some(("Rock", 2)));
        assert_eq!(tagged("Big Rock LOD1"), Some(("Big Rock", 1)));
        for not in ["Rock", "LOD1", "Rock_LOD", "RockLOD1", "Rock_LOD123", "Rock_LOD9"] {
            assert_eq!(tagged(not), None, "{not}");
        }
        let names: Vec<String> = ["Ground", "Rock_LOD0", "Rock_LOD1", "Rock_LOD2", "Tree_LOD0", "Tree_LOD1", "Bush_LOD1"].map(str::to_owned).to_vec();
        assert_eq!(level_count(&names), 3);
        let kept = |level| (0..names.len()).filter(|i| !left_out(&names, level).contains(i)).map(|i| names[i].as_str()).collect::<Vec<_>>();
        assert_eq!(kept(0), ["Ground", "Rock_LOD0", "Tree_LOD0", "Bush_LOD1"], "a name with only a simpler level shows it from the start");
        assert_eq!(kept(1), ["Ground", "Rock_LOD1", "Tree_LOD1", "Bush_LOD1"]);
        assert_eq!(kept(2), ["Ground", "Rock_LOD2", "Tree_LOD1", "Bush_LOD1"], "a name without this level keeps its simplest");
    }

    #[test]
    fn smaller_on_screen_draws_a_simpler_level_down_to_the_last() {
        let levels = (0..12).map(|i| level_for(1.0 / 2f32.powi(i), DEFAULT_SIZE, 3)).collect::<Vec<_>>();
        assert!(levels.windows(2).all(|w| w[0] <= w[1]), "never fuller when smaller: {levels:?}");
        assert_eq!((levels[0], levels[11]), (0, 2), "full when large, the simplest when tiny");
        assert_eq!(level_for(0.0, DEFAULT_SIZE, 1), 0, "a model with one level always draws it");
    }

    #[test]
    fn a_switch_fades_in_further_as_the_model_shrinks_and_is_done_before_the_next() {
        let sizes: Vec<f32> = (0..400).map(|i| 0.6 - i as f32 * 0.0015).collect();
        let mut last: Option<(usize, f32)> = None;
        let mut fades = 0;
        for size in sizes {
            let level = level_for(size, DEFAULT_SIZE, 3);
            match (fading(size, DEFAULT_SIZE, 3), last) {
                (Some(done), Some((before, was))) if before == level => assert!(done >= was && done < 1.0, "further as it shrinks: {was} then {done}"),
                (Some(done), _) => {
                    fades += 1;
                    assert!(level > 0 && done < 0.1, "a fade starts at the switch, not partway: level {level} at {done}");
                }
                (None, _) => assert!(level == 0 || last.is_some_and(|(l, _)| l == level), "a level is fully in only after it faded in"),
            }
            last = Some((level, fading(size, DEFAULT_SIZE, 3).unwrap_or(1.0)));
        }
        assert_eq!(fades, 2, "each switch fades");
        assert_eq!(fading(0.0, DEFAULT_SIZE, 1), None, "a model with one level never fades");
    }
}
