//! Sound groups: every voice plays into a group (Music, Effects, Voices and the project's own),
//! groups play into their parent and the master group into the output. Each group has a volume,
//! can be muted, and runs its sound through its effects (high-pass, low-pass, echo) before it goes
//! up. A group may lower another while it has sounds playing (ducking: Voices lower Music), with
//! an attack and a release, and sound areas change a group's volume and effects where the listener
//! is ([`AreaEffect`], [`area_weight`]).
//!
//! Everything here is plain arithmetic on buffers, so it is tested without a sound device.

use craft_audio_dsp::biquad::{Biquad, Coeffs, FilterType};

/// Most groups a mixer keeps; more are left out.
pub const MAX_GROUPS: usize = 64;
/// Longest echo delay, in seconds.
pub const MAX_ECHO_SECONDS: f32 = 2.0;
/// The cutoff an open low-pass filter stands for, in Hz: above what is heard.
pub const OPEN_LOW_PASS: f32 = 20_000.0;
/// The cutoff an open high-pass filter stands for, in Hz: below what is heard.
pub const OPEN_HIGH_PASS: f32 = 10.0;
/// The name of the group every other one plays into.
pub const MASTER: &str = "Master";

/// An echo: the sound again after `delay` seconds, each repeat `feedback` as loud as the one
/// before, added at `mix`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Echo {
    pub on: bool,
    pub delay: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for Echo {
    fn default() -> Self {
        Self { on: false, delay: 0.3, feedback: 0.35, mix: 0.3 }
    }
}

/// A filter that lets sound through above (high-pass) or below (low-pass) its cutoff, in Hz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter {
    pub on: bool,
    pub cutoff: f32,
}

/// A group's effects, in the order they run: high-pass, low-pass, echo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    pub high_pass: Filter,
    pub low_pass: Filter,
    pub echo: Echo,
}

impl Default for Effects {
    fn default() -> Self {
        Self { high_pass: Filter { on: false, cutoff: 200.0 }, low_pass: Filter { on: false, cutoff: 2_000.0 }, echo: Echo::default() }
    }
}

/// How a group lowers another while it has sounds playing.
#[derive(Clone, Debug, PartialEq)]
pub struct Duck {
    /// The group lowered, by name.
    pub group: String,
    /// How much lower, from 0 (not at all) to 1 (silent).
    pub amount: f32,
    /// Seconds to go down once a sound starts.
    pub attack: f32,
    /// Seconds to come back once the last sound ends.
    pub release: f32,
}

/// A group as the project describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSpec {
    pub name: String,
    /// The group it plays into, by name; empty (or one that does not exist) for the master group.
    pub parent: String,
    /// 0 silent, 1 as mixed.
    pub volume: f32,
    pub muted: bool,
    pub effects: Effects,
    pub duck: Option<Duck>,
}

impl GroupSpec {
    /// A group at full volume with no effects.
    pub fn plain(name: &str, parent: &str) -> Self {
        Self { name: name.to_owned(), parent: parent.to_owned(), volume: 1.0, muted: false, effects: Effects::default(), duck: None }
    }
}

/// The groups a project starts with: Master, and Music, Effects and Voices in it.
pub fn default_groups() -> Vec<GroupSpec> {
    vec![GroupSpec::plain(MASTER, ""), GroupSpec::plain("Music", MASTER), GroupSpec::plain("Effects", MASTER), GroupSpec::plain("Voices", MASTER)]
}

/// What a sound area does to a group where the listener is fully inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaEffect {
    /// The group changed, by name.
    pub group: String,
    /// The group's volume is multiplied by this.
    pub volume: f32,
    /// Each effect that is on replaces the group's own.
    pub effects: Effects,
}

/// How much of a sound area reaches the listener: 1 inside its box, falling to 0 at `fade` world
/// units outside it, 0 beyond. `local` is where the listener is from the box's centre along the
/// box's own axes, and `half` half the box's width, height and depth, both in world units.
pub fn area_weight(local: [f64; 3], half: [f64; 3], fade: f32) -> f32 {
    let outside = (0..3).map(|i| (local[i].abs() - half[i].abs()).max(0.0).powi(2)).sum::<f64>().sqrt();
    if !outside.is_finite() || local.iter().any(|v| v.is_nan()) {
        return 0.0;
    }
    if outside <= 0.0 {
        return 1.0;
    }
    if !(fade.is_finite() && fade > 0.0) {
        return 0.0;
    }
    (1.0 - outside / f64::from(fade)).max(0.0) as f32
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Blends between cutoffs on a log scale, as pitch is heard.
fn blend_cutoff(from: f32, to: f32, t: f32) -> f32 {
    if t >= 1.0 {
        return to;
    }
    (lerp(from.max(1.0).ln(), to.max(1.0).ln(), t)).exp()
}

/// A group's volume factor and effects with an area's `weight` of `area` blended in: the area's
/// volume factor, and each effect the area has on, from the group's own (or an open filter, or no
/// echo) toward the area's.
pub fn blend(volume: f32, effects: &Effects, area: &AreaEffect, weight: f32) -> (f32, Effects) {
    let w = weight.clamp(0.0, 1.0);
    let mut out = *effects;
    let volume = lerp(volume, volume * area.volume.max(0.0), w);
    if area.effects.low_pass.on && w > 0.0 {
        let from = if effects.low_pass.on { effects.low_pass.cutoff } else { OPEN_LOW_PASS };
        out.low_pass = Filter { on: true, cutoff: blend_cutoff(from, area.effects.low_pass.cutoff, w) };
    }
    if area.effects.high_pass.on && w > 0.0 {
        let from = if effects.high_pass.on { effects.high_pass.cutoff } else { OPEN_HIGH_PASS };
        out.high_pass = Filter { on: true, cutoff: blend_cutoff(from, area.effects.high_pass.cutoff, w) };
    }
    if area.effects.echo.on && w > 0.0 {
        let own = effects.echo;
        let (mix, feedback, delay) = if own.on { (own.mix, own.feedback, own.delay) } else { (0.0, 0.0, area.effects.echo.delay) };
        out.echo = Echo {
            on: true,
            delay: lerp(delay, area.effects.echo.delay, w),
            feedback: lerp(feedback, area.effects.echo.feedback, w),
            mix: lerp(mix, area.effects.echo.mix, w),
        };
    }
    (volume, out)
}

/// The echo's delay line, one per side.
#[derive(Debug, Default)]
struct Delay {
    left: Vec<f32>,
    right: Vec<f32>,
    at: usize,
}

/// A filter's two sides and the coefficients for its cutoff now.
#[derive(Debug)]
struct Section {
    sides: [Biquad; 2],
    coeffs: Coeffs,
    /// The cutoff and rate `coeffs` were made for.
    made_for: (f32, u32),
}

impl Default for Section {
    fn default() -> Self {
        Self { sides: [Biquad::new(); 2], coeffs: Coeffs::IDENTITY, made_for: (f32::NAN, 0) }
    }
}

impl Section {
    fn run(&mut self, kind: FilterType, filter: Filter, rate: u32, left: &mut [f32], right: &mut [f32]) {
        if !filter.on {
            self.sides = [Biquad::new(); 2];
            return;
        }
        if self.made_for != (filter.cutoff, rate) {
            self.coeffs = Coeffs::design(kind, f64::from(rate), f64::from(filter.cutoff), std::f64::consts::FRAC_1_SQRT_2, 0.0);
            self.made_for = (filter.cutoff, rate);
        }
        self.sides[0].process(&self.coeffs, left);
        self.sides[1].process(&self.coeffs, right);
    }
}

/// One group in the mixer: its settings, what its areas make of them, and its sound this block.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) spec: GroupSpec,
    /// The parent's index; `None` for the root.
    parent: Option<usize>,
    /// The duck's target, by index.
    duck_target: Option<usize>,
    /// The volume factor and effects after sound areas.
    area_volume: f32,
    effects: Effects,
    /// The gain the last block ended on, so a change ramps instead of clicking.
    gain: f32,
    /// How far down ducking holds it now: 1 not at all.
    duck_gain: f32,
    /// Seconds to come back up and how far, from the last group that ducked it.
    release: (f32, f32),
    high_pass: Section,
    low_pass: Section,
    delay: Delay,
    pub(crate) left: Vec<f32>,
    pub(crate) right: Vec<f32>,
}

impl Group {
    fn new(spec: GroupSpec) -> Self {
        let effects = spec.effects;
        Self {
            spec,
            parent: None,
            duck_target: None,
            area_volume: 1.0,
            effects,
            gain: f32::NAN,
            duck_gain: 1.0,
            release: (0.0, 0.0),
            high_pass: Section::default(),
            low_pass: Section::default(),
            delay: Delay::default(),
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    /// The gain its settings ask for now: volume, mute and areas (not ducking).
    fn target_gain(&self) -> f32 {
        if self.spec.muted { 0.0 } else { (self.spec.volume * self.area_volume).max(0.0) }
    }

    fn run_echo(&mut self, rate: u32) {
        let echo = self.effects.echo;
        if !echo.on || echo.mix <= 0.0 {
            return;
        }
        let length = ((echo.delay.clamp(0.001, MAX_ECHO_SECONDS)) * rate as f32).round().max(1.0) as usize;
        let delay = &mut self.delay;
        if delay.left.len() != length {
            delay.left = vec![0.0; length];
            delay.right = vec![0.0; length];
            delay.at = 0;
        }
        let feedback = echo.feedback.clamp(0.0, 0.95);
        for (l, r) in self.left.iter_mut().zip(self.right.iter_mut()) {
            let (dl, dr) = (delay.left[delay.at], delay.right[delay.at]);
            delay.left[delay.at] = *l + dl * feedback;
            delay.right[delay.at] = *r + dr * feedback;
            *l += dl * echo.mix;
            *r += dr * echo.mix;
            delay.at = (delay.at + 1) % length;
        }
    }
}

/// The groups of a mixer, in the order they are summed: children before their parents.
#[derive(Debug)]
pub(crate) struct Groups {
    pub(crate) list: Vec<Group>,
    order: Vec<usize>,
}

impl Groups {
    pub(crate) fn new(specs: Vec<GroupSpec>) -> Self {
        let mut groups = Self { list: Vec::new(), order: Vec::new() };
        groups.set(specs);
        groups
    }

    /// Takes new settings; a group that keeps its name keeps its echo, filters, ducking and the
    /// volume a game set for it. With no groups there is one master group. The first group is the
    /// root; a group whose parent is missing (or that would play into itself) plays into it.
    pub(crate) fn set(&mut self, specs: Vec<GroupSpec>) {
        let mut specs: Vec<GroupSpec> = specs.into_iter().take(MAX_GROUPS).collect();
        if specs.is_empty() {
            specs.push(GroupSpec::plain(MASTER, ""));
        }
        let mut old: Vec<Group> = std::mem::take(&mut self.list);
        self.list = specs
            .into_iter()
            .map(|spec| match old.iter().position(|g| g.spec.name == spec.name) {
                Some(at) => {
                    let mut group = old.swap_remove(at);
                    group.spec = spec;
                    group.effects = group.spec.effects;
                    group.area_volume = 1.0;
                    group
                }
                None => Group::new(spec),
            })
            .collect();
        let index = |name: &str| self.list.iter().position(|g| g.spec.name == name);
        let parents: Vec<Option<usize>> =
            self.list.iter().enumerate().map(|(i, g)| if i == 0 { None } else { Some(index(&g.spec.parent).filter(|p| *p != i).unwrap_or(0)) }).collect();
        // A loop of parents is broken by sending its groups to the root.
        let mut parents = parents;
        for start in 1..parents.len() {
            let mut at = start;
            for _ in 0..=parents.len() {
                match parents[at] {
                    Some(p) => at = p,
                    None => break,
                }
            }
            if parents[at].is_some() {
                parents[start] = Some(0);
            }
        }
        let ducks: Vec<Option<usize>> =
            self.list.iter().enumerate().map(|(i, g)| g.spec.duck.as_ref().and_then(|d| index(&d.group)).filter(|t| *t != i)).collect();
        for (i, group) in self.list.iter_mut().enumerate() {
            group.parent = parents[i];
            group.duck_target = ducks[i];
        }
        // Deepest first, so each group is done before its parent takes its sound.
        let depth = |mut i: usize| {
            let mut d = 0;
            while let Some(p) = parents[i] {
                i = p;
                d += 1;
            }
            d
        };
        let mut order: Vec<usize> = (0..self.list.len()).collect();
        order.sort_by_key(|i| std::cmp::Reverse(depth(*i)));
        self.order = order;
    }

    /// The group named `name`, or the root.
    pub(crate) fn index(&self, name: &str) -> usize {
        self.list.iter().position(|g| g.spec.name == name).unwrap_or(0)
    }

    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|g| g.spec.name == name)
    }

    /// Sets the area effects of every group: each group's own volume and effects with the areas
    /// that name it blended in, weakest first. `areas` are pairs of what an area does and how far
    /// in the listener is.
    pub(crate) fn set_areas(&mut self, areas: &[(AreaEffect, f32)]) {
        let mut sorted: Vec<&(AreaEffect, f32)> = areas.iter().filter(|(_, w)| *w > 0.0).collect();
        sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
        for group in &mut self.list {
            let (mut volume, mut effects) = (1.0, group.spec.effects);
            for (area, weight) in sorted.iter().filter(|(a, _)| a.group == group.spec.name) {
                (volume, effects) = blend(volume, &effects, area, *weight);
            }
            group.area_volume = volume;
            group.effects = effects;
        }
    }

    /// How loud the group at `index` is heard now: its gain times its parents', with ducking.
    pub(crate) fn level(&self, index: usize) -> f32 {
        let mut level = 1.0;
        let mut at = Some(index);
        let mut steps = 0;
        while let Some(i) = at {
            let Some(group) = self.list.get(i) else { break };
            level *= group.target_gain() * group.duck_gain;
            at = group.parent;
            steps += 1;
            if steps > self.list.len() {
                break;
            }
        }
        level
    }

    /// Readies every group's buffer for `frames` frames of silence.
    pub(crate) fn clear(&mut self, frames: usize) {
        for group in &mut self.list {
            group.left.clear();
            group.left.resize(frames, 0.0);
            group.right.clear();
            group.right.resize(frames, 0.0);
        }
    }

    /// Runs each group's effects, volume and ducking over what its voices and children put in
    /// it, and adds it into its parent, the root into `left` and `right`. `sounding` says which
    /// groups had voices this block (directly or in a child).
    pub(crate) fn finish(&mut self, rate: u32, sounding: &[bool], left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        // What each group is ducked to: the deepest cut of the groups ducking it that sound.
        let mut ducked: Vec<Option<(f32, f32, f32)>> = vec![None; self.list.len()];
        for (i, group) in self.list.iter().enumerate() {
            let (Some(target), Some(duck)) = (group.duck_target, group.spec.duck.as_ref()) else { continue };
            if !sounding.get(i).copied().unwrap_or(false) {
                continue;
            }
            let floor = 1.0 - duck.amount.clamp(0.0, 1.0);
            if ducked[target].is_none_or(|(f, _, _)| floor < f) {
                ducked[target] = Some((floor, duck.attack.max(0.0), duck.release.max(0.0)));
            }
        }
        let step = 1.0 / rate.max(1) as f32;
        for at in 0..self.order.len() {
            let i = self.order[at];
            let group = &mut self.list[i];
            group.high_pass.run(FilterType::HighPass, group.effects.high_pass, rate, &mut group.left, &mut group.right);
            group.low_pass.run(FilterType::LowPass, group.effects.low_pass, rate, &mut group.left, &mut group.right);
            group.run_echo(rate);
            let target = group.target_gain();
            let from = if group.gain.is_finite() { group.gain } else { target };
            // Ducking moves in a straight line: from 1 down to its floor in the attack time, and
            // from there back up in the release time once nothing ducks it.
            let (floor, down) = match ducked[i] {
                Some((floor, attack, release)) => {
                    group.release = (release, 1.0 - floor);
                    (floor, if attack > 0.0 { (1.0 - floor) * step / attack } else { f32::INFINITY })
                }
                None => (1.0, 0.0),
            };
            let up = if group.release.0 > 0.0 { group.release.1.max(1e-6) * step / group.release.0 } else { f32::INFINITY };
            let count = group.left.len().min(frames);
            for k in 0..count {
                if group.duck_gain > floor {
                    group.duck_gain = (group.duck_gain - down).max(floor);
                } else if group.duck_gain < floor {
                    group.duck_gain = (group.duck_gain + up).min(floor);
                }
                let gain = lerp(from, target, (k + 1) as f32 / count as f32) * group.duck_gain;
                group.left[k] *= gain;
                group.right[k] *= gain;
            }
            group.gain = target;
            let (l, r) = (std::mem::take(&mut group.left), std::mem::take(&mut group.right));
            let (out_left, out_right) = match group.parent {
                Some(p) => {
                    let parent = &mut self.list[p];
                    (&mut parent.left[..], &mut parent.right[..])
                }
                None => (&mut left[..], &mut right[..]),
            };
            for (o, v) in out_left.iter_mut().zip(&l) {
                *o += v;
            }
            for (o, v) in out_right.iter_mut().zip(&r) {
                *o += v;
            }
            let group = &mut self.list[i];
            group.left = l;
            group.right = r;
        }
    }

    /// The groups and how loud each is heard now, for listings.
    pub(crate) fn levels(&self) -> Vec<(String, f32, f32)> {
        self.list.iter().enumerate().map(|(i, g)| (g.spec.name.clone(), g.spec.volume, self.level(i))).collect()
    }

    /// Which groups have a voice in them or in a group under them, from the groups of the voices.
    pub(crate) fn sounding(&self, voice_groups: impl Iterator<Item = usize>) -> Vec<bool> {
        let mut sounding = vec![false; self.list.len()];
        for g in voice_groups {
            let mut at = Some(g);
            let mut steps = 0;
            while let Some(i) = at {
                if i >= sounding.len() || steps > sounding.len() {
                    break;
                }
                sounding[i] = true;
                at = self.list[i].parent;
                steps += 1;
            }
        }
        sounding
    }
}
