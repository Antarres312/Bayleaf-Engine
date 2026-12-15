// Particles the GPU moves and draws (bayleaf_render::particle_system): one instance a particle,
// six vertices a quad. Where a particle is comes from where and when it started alone (motion under
// gravity and drag in closed form), so nothing is kept from frame to frame but the starts.

struct System {
    // From the system's space into the frame's.
    model: mat4x4<f32>,
    // xyz: the camera's right; w: 1 when stretched along the motion
    right: vec4<f32>,
    // xyz: the camera's up; w: the system's clock, seconds
    up: vec4<f32>,
    // xyz: toward the camera; w: drag
    back: vec4<f32>,
    // xyz: gravity's pull in the system's space
    pull: vec4<f32>,
    // x, y: flipbook columns and rows
    frames: vec4<f32>,
};

@group(2) @binding(0) var<uniform> system: System;
// Colour over a life in row 0, size (in r) in row 1, evenly from birth to death.
@group(2) @binding(1) var over_life: texture_2d<f32>;
@group(2) @binding(2) var particle_image: texture_2d<f32>;
@group(2) @binding(3) var particle_sampler: sampler;

struct ParticleIn {
    // xyz: where it started; w: when
    @location(0) start: vec4<f32>,
    // xyz: how fast it started; w: seconds it lives
    @location(1) motion: vec4<f32>,
    // x: degrees at the start; y: degrees a second
    @location(2) turn: vec2<f32>,
};

struct ParticleOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
};

// The curve's value in `row` at `t` (0 to 1) through a life, between its two nearest points.
fn over_life_at(row: i32, t: f32) -> vec4<f32> {
    let steps = textureDimensions(over_life).x;
    let at = clamp(t, 0.0, 1.0) * f32(steps - 1u);
    let low = min(u32(floor(at)), steps - 1u);
    let high = min(low + 1u, steps - 1u);
    let a = textureLoad(over_life, vec2<i32>(i32(low), row), 0);
    let b = textureLoad(over_life, vec2<i32>(i32(high), row), 0);
    return mix(a, b, at - floor(at));
}

@vertex
fn vs_particle(@builtin(vertex_index) corner: u32, p: ParticleIn) -> ParticleOut {
    var out: ParticleOut;
    let age = system.up.w - p.start.w;
    let life = p.motion.w;
    if (age < 0.0 || age >= life) {
        // Not alive: outside the view, so drawn nowhere.
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.uv = vec2<f32>(0.0);
        out.color = vec4<f32>(0.0);
        out.world_pos = vec3<f32>(0.0);
        return out;
    }
    let t = age / life;
    // Where it is and how fast it goes: with drag its speed settles toward the pull's own.
    let k = system.back.w;
    let g = system.pull.xyz;
    var position: vec3<f32>;
    var velocity: vec3<f32>;
    if (k < 0.0001) {
        position = p.start.xyz + p.motion.xyz * age + g * (0.5 * age * age);
        velocity = p.motion.xyz + g * age;
    } else {
        let settled = g / k;
        let decay = exp(-k * age);
        position = p.start.xyz + settled * age + (p.motion.xyz - settled) * ((1.0 - decay) / k);
        velocity = settled + (p.motion.xyz - settled) * decay;
    }
    let center = (system.model * vec4<f32>(position, 1.0)).xyz;
    let moving = (system.model * vec4<f32>(velocity, 0.0)).xyz;
    let size = over_life_at(1, t).r;
    // The quad's corner, -0.5 to 0.5 each way, two triangles.
    let x = select(-0.5, 0.5, corner == 1u || corner == 2u || corner == 4u);
    let y = select(-0.5, 0.5, corner == 2u || corner == 4u || corner == 5u);
    var across: vec3<f32>;
    var up: vec3<f32>;
    let speed = length(moving);
    if (system.right.w > 0.5 && speed > 0.0001) {
        // Long along the motion (more the faster), facing the camera across it.
        let along = moving / speed;
        var side = cross(along, system.back.xyz);
        side = select(system.right.xyz, normalize(side), length(side) > 0.0001);
        across = side * size;
        up = along * (size + speed * size * 0.5);
    } else {
        let angle = radians(p.turn.x + p.turn.y * age);
        let c = cos(angle);
        let s = sin(angle);
        across = (system.right.xyz * c + system.up.xyz * s) * size;
        up = (system.up.xyz * c - system.right.xyz * s) * size;
    }
    let world = center + across * x + up * y;
    out.clip = globals.view_proj * vec4<f32>(world, 1.0);
    out.world_pos = world;
    out.color = over_life_at(0, t);
    // This point of its life's flipbook frame, left to right, top down.
    let columns = max(system.frames.x, 1.0);
    let rows = max(system.frames.y, 1.0);
    let frame = min(floor(t * columns * rows), columns * rows - 1.0);
    let column = frame - columns * floor(frame / columns);
    let row = floor(frame / columns);
    out.uv = vec2<f32>((column + x + 0.5) / columns, (row + 0.5 - y) / rows);
    return out;
}

@fragment
fn fs_particle(in: ParticleOut) -> @location(0) vec4<f32> {
    let color = in.color * textureSample(particle_image, particle_sampler, in.uv);
    var rgb = color.rgb;
    if (globals.fog.w > 0.0) {
        let hidden = 1.0 - exp(-globals.fog.w * distance(globals.camera_pos.xyz, in.world_pos));
        rgb = mix(rgb, globals.fog.rgb, hidden);
    }
    return vec4<f32>(rgb, color.a);
}
