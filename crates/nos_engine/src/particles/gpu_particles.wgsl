// Particles worked out on the graphics card (`particles/gpu.rs`): one step of one
// emitter, each of its particles by one invocation. New ones are given off into the ring
// from `counts.x`, `counts.y` of them (the oldest give way); then each that's out moves as
// on the processor (`Cloud::step_hitting` in `particles.rs`, but for hitting the level) and
// gets its size and colour for its age, which `nos_vertex_lit.wgsl` draws.

// Must match `CardParticle` in `gpu.rs` and `NosGpuParticle` in `nos_vertex_lit.wgsl`.
struct NosGpuParticle {
    // Where, and its age in seconds.
    at_age: vec4<f32>,
    // Metres a second, and how long it lives.
    speed_life: vec4<f32>,
    // Linear, as it's drawn.
    colour: vec4<f32>,
    // Half its streak along its way, and half its size.
    stretch_half: vec4<f32>,
    // Its own place in the wandering, and 1 if it's streaked.
    seed: vec4<f32>,
}

// Must match `CardStep` in `gpu.rs`.
struct Step {
    emitter: mat4x4<f32>,
    turn: mat4x4<f32>,
    speed_spread: vec4<f32>,
    area_gravity: vec4<f32>,
    drag_wander_life: vec4<f32>,
    size_streak_dt: vec4<f32>,
    colour: vec4<f32>,
    end_colour: vec4<f32>,
    counts: vec4<u32>,
    keys: vec4<u32>,
    size_speed_keys: array<vec4<f32>, 8>,
    colour_keys: array<vec4<f32>, 8>,
    colour_key_at: array<vec4<f32>, 2>,
}

const MOST_KEYS: u32 = 8u;

@group(0) @binding(0) var<storage, read_write> particles: array<NosGpuParticle>;
@group(0) @binding(1) var<uniform> emitter_step: Step;

var<private> random_state: u32;

// PCG: good enough to scatter things.
fn hash(value: u32) -> u32 {
    let state = value * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// 0 to 1.
fn random() -> f32 {
    random_state = hash(random_state);
    return f32(random_state >> 8u) / 16777216.0;
}

// -1 to 1 each.
fn random_vec() -> vec3<f32> {
    return vec3<f32>(random(), random(), random()) * 2.0 - 1.0;
}

// Keys as `curve::straight_line_at` (`curve.rs`) reads them: the last at or before `t` and
// the first after it, a straight line between; `which` 0 the size's, 1 the speed's.
fn number_at(count: u32, which: u32, t: f32, fallback: f32) -> f32 {
    var before = -1;
    var after = -1;
    for (var nth = 0u; nth < min(count, MOST_KEYS); nth++) {
        let key = emitter_step.size_speed_keys[nth];
        let at = select(key.x, key.z, which == 1u);
        if at <= t {
            if before < 0 || at >= at_of(u32(before), which) {
                before = i32(nth);
            }
        } else if after < 0 || at < at_of(u32(after), which) {
            after = i32(nth);
        }
    }
    if before < 0 && after < 0 {
        return fallback;
    }
    if before < 0 {
        return value_of(u32(after), which);
    }
    if after < 0 {
        return value_of(u32(before), which);
    }
    let was = at_of(u32(before), which);
    let next = at_of(u32(after), which);
    return mix(value_of(u32(before), which), value_of(u32(after), which), clamp((t - was) / (next - was), 0.0, 1.0));
}

fn at_of(nth: u32, which: u32) -> f32 {
    let key = emitter_step.size_speed_keys[nth];
    return select(key.x, key.z, which == 1u);
}

fn value_of(nth: u32, which: u32) -> f32 {
    let key = emitter_step.size_speed_keys[nth];
    return select(key.y, key.w, which == 1u);
}

fn colour_key_at(nth: u32) -> f32 {
    return emitter_step.colour_key_at[nth / 4u][nth % 4u];
}

// The colour keys at `t`, as `number_at`; `has` false without keys.
fn colour_at(t: f32, has: ptr<function, bool>) -> vec4<f32> {
    let count = min(emitter_step.keys.y, MOST_KEYS);
    var before = -1;
    var after = -1;
    for (var nth = 0u; nth < count; nth++) {
        let at = colour_key_at(nth);
        if at <= t {
            if before < 0 || at >= colour_key_at(u32(before)) {
                before = i32(nth);
            }
        } else if after < 0 || at < colour_key_at(u32(after)) {
            after = i32(nth);
        }
    }
    *has = before >= 0 || after >= 0;
    if before < 0 && after < 0 {
        return vec4<f32>(0.0);
    }
    if before < 0 {
        return emitter_step.colour_keys[u32(after)];
    }
    if after < 0 {
        return emitter_step.colour_keys[u32(before)];
    }
    let was = colour_key_at(u32(before));
    let next = colour_key_at(u32(after));
    return mix(emitter_step.colour_keys[u32(before)], emitter_step.colour_keys[u32(after)], clamp((t - was) / (next - was), 0.0, 1.0));
}

// One given off now, at its place in the ring.
fn born(dt: f32) -> NosGpuParticle {
    var p: NosGpuParticle;
    let place = random_vec() * emitter_step.area_gravity.xyz / 2.0;
    let at = (emitter_step.emitter * vec4<f32>(place, 1.0)).xyz;
    var extra = random_vec();
    let reach = length(extra);
    if reach > 1.0 {
        extra = extra / reach;
    }
    let speed = (emitter_step.turn * vec4<f32>(emitter_step.speed_spread.xyz, 0.0)).xyz + extra * emitter_step.speed_spread.w;
    let shortest = emitter_step.drag_wander_life.z;
    let longest = emitter_step.drag_wander_life.w;
    let life = max(shortest + (longest - shortest) * random(), 0.02);
    // Not all at the start of the step.
    let age = random() * dt;
    p.at_age = vec4<f32>(at, age);
    p.speed_life = vec4<f32>(speed, life);
    p.seed = vec4<f32>(random() * 100.0, select(0.0, 1.0, emitter_step.size_streak_dt.z > 0.0), 0.0, 0.0);
    return p;
}

@compute @workgroup_size(64)
fn simulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let nth = id.x;
    let room = emitter_step.counts.z;
    if nth >= room {
        return;
    }
    let dt = emitter_step.size_streak_dt.w;
    var p = particles[nth];
    if emitter_step.counts.w != 0u {
        p.at_age.w = 0.0;
        p.speed_life.w = 0.0;
    }
    // New from `counts.x` on, round the ring.
    if (nth + room - emitter_step.counts.x) % room < emitter_step.counts.y {
        random_state = hash(nth ^ hash(emitter_step.keys.w));
        p = born(dt);
    }
    if p.at_age.w >= p.speed_life.w {
        particles[nth] = p;
        return;
    }
    var age = p.at_age.w + dt;
    var speed = p.speed_life.xyz;
    let life = p.speed_life.w;
    speed.y -= 9.81 * emitter_step.area_gravity.w * dt;
    speed *= max(1.0 - emitter_step.drag_wander_life.x * dt, 0.0);
    let t = age * 1.3 + p.seed.x;
    let wander = vec3<f32>(sin(t * 1.7), sin(t * 1.1 + 2.0) * 0.5, sin(t * 1.4 + 4.0));
    let part = age / life;
    let pace = number_at(emitter_step.keys.z, 1u, part, 1.0);
    let at = p.at_age.xyz + (speed * pace + wander * emitter_step.drag_wander_life.y) * dt;
    p.at_age = vec4<f32>(at, age);
    p.speed_life = vec4<f32>(speed, life);

    // Its look at that age, as `Cloud::draw` gives it.
    let first = emitter_step.size_streak_dt.x;
    let last = emitter_step.size_streak_dt.y;
    let size = number_at(emitter_step.keys.x, 0u, part, first + (last - first) * part);
    var has = false;
    var colour = colour_at(part, &has);
    if !has {
        // They appear softly.
        colour = mix(emitter_step.colour, emitter_step.end_colour, part) * vec4<f32>(1.0, 1.0, 1.0, min(age / (life * 0.15), 1.0));
    }
    p.colour = colour;
    p.stretch_half = vec4<f32>(speed * emitter_step.size_streak_dt.z / 2.0, max(size, 0.0) / 2.0);
    particles[nth] = p;
}
