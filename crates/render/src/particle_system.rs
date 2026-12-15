//! Particles that move and draw on the GPU: the CPU starts each one (where, how fast, how long it
//! lives) into a ring the GPU keeps, and the GPU works out where every particle is, its size and
//! colour, from its start and its age alone. Motion under gravity and drag has a closed form, so
//! nothing is stepped on the GPU and no compute shaders are needed (WebGL has none).

use std::sync::Arc;

use bayleaf_core::math::{Mat4, Vec3, Vec4};

use crate::assets::Image;

/// Points of a size or colour curve over a life the GPU reads, evenly from birth to death.
pub const OVER_LIFE_STEPS: usize = 64;

/// One particle as it started, as the GPU reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuParticle {
    /// Where it started, in its system's space.
    pub position: [f32; 3],
    /// When it started, seconds on its system's clock; never started: below every clock.
    pub born: f32,
    pub velocity: [f32; 3],
    /// Seconds it lives.
    pub life: f32,
    /// Degrees at the start, and degrees a second.
    pub rotation: f32,
    pub spin: f32,
}

impl GpuParticle {
    /// A slot no particle has started in.
    pub const EMPTY: GpuParticle = GpuParticle { position: [0.0; 3], born: f32::MIN, velocity: [0.0; 3], life: 0.0, rotation: 0.0, spin: 0.0 };

    /// Whether it lives at `time`.
    pub fn alive(&self, time: f32) -> bool {
        let age = time - self.born;
        age >= 0.0 && age < self.life
    }
}

/// The particles of one system: a ring of slots, each new particle in the next, and how many have
/// started in all (so a renderer uploads only the new ones).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleRing {
    pub slots: Vec<GpuParticle>,
    pub started: u64,
}

/// How particles move: gravity's pull (units a second squared, in the system's space) and how fast
/// air slows them (`drag`, a share of their speed a second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub pull: Vec3,
    pub drag: f32,
}

impl Motion {
    /// Where a particle that started at `position` with `velocity` is `age` seconds later, and how
    /// fast it moves then. With drag, speed decays toward the pull's own speed as e^(-drag·age).
    pub fn at(&self, position: Vec3, velocity: Vec3, age: f32) -> (Vec3, Vec3) {
        if self.drag < 1e-4 {
            return (position + velocity * age + self.pull * (0.5 * age * age), velocity + self.pull * age);
        }
        let k = self.drag;
        let settled = self.pull / k;
        let decay = (-k * age).exp();
        (position + settled * age + (velocity - settled) * ((1.0 - decay) / k), settled + (velocity - settled) * decay)
    }
}

/// A particle system the GPU moves and draws, as the camera sees it this frame.
#[derive(Clone, Debug)]
pub struct ParticleSystem {
    /// Stays the same while its ring does, so the GPU keeps its particles; a new ring, a new key.
    pub key: u64,
    pub ring: Arc<ParticleRing>,
    /// From the system's space into the frame's.
    pub model: Mat4,
    /// Its clock, seconds; particles' `born` are read against it.
    pub time: f32,
    pub motion: Motion,
    /// Colour (RGBA) and size (in x) over a life, [`OVER_LIFE_STEPS`] of each; `over_life_key`
    /// changes when they do.
    pub over_life: Arc<Vec<[f32; 4]>>,
    pub over_life_key: u64,
    /// The particles' image (a soft dot without one), as a grid of flipbook frames shown over
    /// each life, columns then rows.
    pub image: Arc<Image>,
    pub frames: [u32; 2],
    /// Adds its light to what is behind; else blends over it.
    pub additive: bool,
    /// Long along their motion; else square, facing the camera and turned by their rotation.
    pub stretched: bool,
}

/// Most particles a blended system may keep for them to be sorted back to front, on the CPU, every
/// frame; a system with room for more draws them in the order they started (the profiler counts
/// such systems). Particles that add their light need no order.
pub const SORT_MOST: usize = 4096;

impl ParticleSystem {
    /// Whether its particles are drawn farthest first: blended, with room for no more than
    /// [`SORT_MOST`].
    pub fn sorts(&self) -> bool {
        !self.additive && self.ring.slots.len() <= SORT_MOST
    }

    /// Whether it is blended but has too many particles to sort.
    pub fn unsorted(&self) -> bool {
        !self.additive && !self.sorts()
    }

    /// Its particles alive now, the farthest from a camera with `view` (from the frame's space)
    /// first, as they are to be drawn when it [`sorts`](Self::sorts).
    pub fn back_to_front(&self, view: Mat4) -> Vec<GpuParticle> {
        let to_view = view * self.model;
        let mut alive: Vec<(f32, GpuParticle)> = self
            .ring
            .slots
            .iter()
            .filter(|p| p.alive(self.time))
            .map(|p| {
                let (at, _) = self.motion.at(Vec3::from(p.position), Vec3::from(p.velocity), self.time - p.born);
                // The camera looks down -z: the farther, the lower.
                let depth = to_view.transform_point3(at).z;
                (if depth.is_finite() { depth } else { 0.0 }, *p)
            })
            .collect();
        alive.sort_by(|a, b| a.0.total_cmp(&b.0));
        alive.into_iter().map(|(_, p)| p).collect()
    }
}

/// The colour and size `t` (0 to 1) through a life, from [`ParticleSystem::over_life`].
pub fn over_life_at(over_life: &[[f32; 4]], t: f32) -> (Vec4, f32) {
    let steps = over_life.len() / 2;
    if steps == 0 {
        return (Vec4::ONE, 1.0);
    }
    let at = (t.clamp(0.0, 1.0) * (steps - 1) as f32).min((steps - 1) as f32);
    let (low, share) = (at.floor() as usize, at.fract());
    let high = (low + 1).min(steps - 1);
    let color = Vec4::from(over_life[low]).lerp(Vec4::from(over_life[high]), share);
    let size = over_life[steps + low][0] + (over_life[steps + high][0] - over_life[steps + low][0]) * share;
    (color, size)
}
