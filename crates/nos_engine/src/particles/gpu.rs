//! Particles worked out on the graphics card: an emitter's Simulate On set to Graphics
//! Card ([`SimulateOn::GraphicsCard`]), for tens of thousands (rain, snow, dust). Unreal:
//! Niagara's Sim Target GPU Compute Sim; Unity: the VFX Graph; Godot: GPUParticles3D.
//!
//! * The processor still says when and how many are given off (the emitter's rate, burst,
//!   rounds and delay, as for one worked out there), but not each particle: each frame's
//!   **steps** ([`CardStep`]) go to the graphics card, where a compute shader
//!   (`gpu_particles.wgsl`) gives off the new ones into a ring of room for the emitter's
//!   most out at once ([`room_for`], the oldest given way to) and moves them all (speed,
//!   spread, gravity, drag, wander, size, colour and speed over life), once a frame before
//!   any view is drawn. What's out is counted by when they were given off and how long
//!   they live at most ([`OnCard::out`]).
//! * They're drawn by the engine's own material ([`NosMaterial::particles`]: the same light,
//!   fog, colour levels, dither and blending as those of the processor) from a mesh of
//!   quads made once for that room and shared ([`quads`]), each quad a particle, facing
//!   each view that sees it. They aren't sorted from far to near (Unreal's GPU sprites
//!   aren't unless asked), they cast no shadow, and the processor can't say where each one
//!   is ([`super::particle_places`] gives none).
//! * Left out there, as the emitter's file says ([`super::ParticleSystem::problems`]):
//!   hitting the level (Collision), Starts of its own, starts from others, and so the
//!   systems those play.

use std::collections::{HashMap, VecDeque};

use bevy::{
    asset::{load_internal_asset, weak_handle, RenderAssetUsages},
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_asset::RenderAssets,
        render_graph::{self, NodeRunError, RenderGraph, RenderGraphContext, RenderLabel},
        render_resource::{
            binding_types::{storage_buffer_sized, uniform_buffer},
            *,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue},
        storage::{GpuShaderStorageBuffer, ShaderStorageBuffer},
        Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
};

use super::{system::LifeKey, ColorKey, Particles};
use crate::render::linear_rgb;
#[cfg(doc)]
use crate::render::NosMaterial;
#[cfg(doc)]
use super::SimulateOn;

/// Most one emitter worked out on the graphics card can have out at once: past it, the
/// oldest give way to new ones.
pub const MOST_ON_GRAPHICS_CARD: u32 = 131_072;

/// Keys of each of Size, Colour and Speed over life the graphics card uses: the first so
/// many.
pub const MOST_KEYS_ON_GRAPHICS_CARD: usize = 8;

/// Least room an emitter is given.
const LEAST_ROOM: u32 = 256;

/// Particles each of the compute shader's work groups moves (`@workgroup_size`).
const GROUP: u32 = 64;

/// Frames a step waits for the shader or its buffer to be ready before it's let go.
const MOST_FRAMES_WAITED: u32 = 120;

const SIMULATE_SHADER: Handle<Shader> = weak_handle!("8d2f61c4-3b7e-4a95-9e08-c51f7a2d64b3");

pub(crate) use shader_types::{CardParticle, CardStep};

mod shader_types {
    // The ShaderType derive makes a `check` of each field that rustc says is never used.
    #![allow(dead_code)]
    use super::MOST_KEYS_ON_GRAPHICS_CARD;
    use bevy::{
        math::{Mat4, UVec4, Vec4},
        render::render_resource::ShaderType,
    };

    /// One particle as the graphics card keeps it; must match `NosGpuParticle` in
    /// `gpu_particles.wgsl` and `nos_vertex_lit.wgsl` ([`crate::render::GPU_PARTICLE_BYTES`]).
    #[derive(Clone, Copy, Debug, Default, ShaderType)]
    pub(crate) struct CardParticle {
        /// Where, and its age in seconds.
        pub at_age: Vec4,
        /// Metres a second, and how long it lives.
        pub speed_life: Vec4,
        /// Linear, as it's drawn.
        pub colour: Vec4,
        /// Half its streak along its way, and half its size.
        pub stretch_half: Vec4,
        /// Its own place in the wandering, and 1 if it's streaked.
        pub seed: Vec4,
    }

    /// What a frame's step of one emitter tells the compute shader: must match `Step` in
    /// `gpu_particles.wgsl`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
    pub(crate) struct CardStep {
        /// From the emitter's place to the world's, and its turn alone.
        pub emitter: Mat4,
        pub turn: Mat4,
        /// Its speed along its axes, and its spread.
        pub speed_spread: Vec4,
        /// The box they're given off in, and gravity.
        pub area_gravity: Vec4,
        /// Drag, wander, the shortest and the longest life.
        pub drag_wander_life: Vec4,
        /// Size at the start and the end, the streak, and the step's seconds.
        pub size_streak_dt: Vec4,
        /// Linear, at the start and the end of a life.
        pub colour: Vec4,
        pub end_colour: Vec4,
        /// The first new one's place in the ring, how many are new, the room, and 1 to clear
        /// all out first.
        pub counts: UVec4,
        /// How many keys of Size, Colour and Speed over life, and this step's random seed.
        pub keys: UVec4,
        /// Size over life (at, size) and Speed over life (at, times its speed).
        pub size_speed_keys: [Vec4; MOST_KEYS_ON_GRAPHICS_CARD],
        pub colour_keys: [Vec4; MOST_KEYS_ON_GRAPHICS_CARD],
        /// Where in a life each colour key is, four to a line.
        pub colour_key_at: [Vec4; MOST_KEYS_ON_GRAPHICS_CARD / 4],
    }
}

/// The room an emitter needs on the graphics card for what it has out at once at most:
/// its rate times its longest life and its burst, with some to spare, in steps of powers
/// of two, at most [`MOST_ON_GRAPHICS_CARD`]. A change that needs another room (a rate,
/// a parameter) makes the ring again, those out gone; a small one doesn't.
pub(crate) fn room_for(settings: &Particles) -> u32 {
    let life = settings.life[0].max(settings.life[1]).max(0.02);
    let most = settings.rate.max(0.0) * life + settings.burst as f32;
    let wanted = (most * 1.25).ceil().clamp(0.0, MOST_ON_GRAPHICS_CARD as f32) as u32;
    wanted.max(LEAST_ROOM).next_power_of_two().min(MOST_ON_GRAPHICS_CARD)
}

/// The quads `room` particles on the graphics card are drawn with, made once: each a
/// particle's, its corners at -1 to 1 across and up and the particle's place in the ring
/// as their depth (the shader puts them where it is), white.
pub(crate) fn quads(room: u32) -> Mesh {
    let room = room as usize;
    let (mut positions, mut indices) = (Vec::with_capacity(room * 4), Vec::with_capacity(room * 6));
    for nth in 0..room {
        let start = positions.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            positions.push([x, y, nth as f32]);
        }
        indices.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
    }
    let colors = vec![[1.0f32; 4]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices))
}

/// The quad meshes made, by their room, shared by every emitter with that much.
#[derive(Resource, Default)]
pub(crate) struct CardQuads(HashMap<u32, Handle<Mesh>>);

impl CardQuads {
    pub(crate) fn of(&mut self, room: u32, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.0.entry(room).or_insert_with(|| meshes.add(quads(room))).clone()
    }
}

/// One emitter's particles on the graphics card, as the processor keeps track of them.
#[derive(Debug)]
pub(crate) struct OnCard {
    /// Its particles ([`CardParticle`] each), `room` of them, the oldest given way to.
    pub(crate) buffer: Handle<ShaderStorageBuffer>,
    pub(crate) room: u32,
    /// Where in the ring the next new one goes.
    next: u32,
    /// Seconds it's been stepped for.
    lived: f32,
    /// How many were given off when ([`lived`](Self::lived)), while some may be out.
    given: VecDeque<(f32, u32)>,
    /// All out to go at the next step.
    clear: bool,
    /// This frame's steps.
    pub(crate) steps: Vec<CardStep>,
}

impl OnCard {
    pub(crate) fn new(buffer: Handle<ShaderStorageBuffer>, room: u32) -> Self {
        Self { buffer, room, next: 0, lived: 0.0, given: VecDeque::new(), clear: false, steps: Vec::new() }
    }

    /// How many may be out: those given off no longer ago than the longest life, at most
    /// its room.
    pub(crate) fn out(&self) -> usize {
        (self.given.iter().map(|(_, count)| *count as usize).sum::<usize>()).min(self.room as usize)
    }

    /// All out go.
    pub(crate) fn clear(&mut self) {
        self.given.clear();
        self.clear = true;
    }

    /// `dt` seconds on, with `new` given off at the emitter's place (`emitter`); `seed`
    /// scatters them.
    pub(crate) fn step(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32, new: u32, seed: u32) {
        let new = new.min(self.room);
        let life = settings.life[0].max(settings.life[1]).max(0.02);
        self.lived += dt;
        if new > 0 {
            self.given.push_back((self.lived - dt, new));
        }
        // Born `at`, aged up to a step more then, by now older than it can live.
        while self.given.front().is_some_and(|(at, _)| self.lived - at >= life) {
            self.given.pop_front();
        }
        if dt <= 0.0 && new == 0 && !self.clear {
            return;
        }
        self.steps.push(step_of(settings, emitter, dt, [self.next, new, self.room, self.clear as u32], seed));
        self.next = (self.next + new) % self.room.max(1);
        self.clear = false;
    }
}

/// What a step tells the shader: `counts` as [`CardStep::counts`].
fn step_of(settings: &Particles, emitter: &GlobalTransform, dt: f32, counts: [u32; 4], seed: u32) -> CardStep {
    let linear = |c: [f32; 4]| linear_rgb(Color::srgb(c[0], c[1], c[2])).extend(c[3]);
    let (_, rotation, _) = emitter.to_scale_rotation_translation();
    let first = |count: usize| count.min(MOST_KEYS_ON_GRAPHICS_CARD);
    let mut size_speed_keys = [Vec4::ZERO; MOST_KEYS_ON_GRAPHICS_CARD];
    let key = |keys: &[LifeKey], nth: usize| keys.get(nth).map_or(Vec2::ZERO, |key| Vec2::new(key.at, key.value));
    for (nth, both) in size_speed_keys.iter_mut().enumerate() {
        let (size, speed) = (key(&settings.size_over_life, nth), key(&settings.speed_over_life, nth));
        *both = Vec4::new(size.x, size.y, speed.x, speed.y);
    }
    let mut colour_keys = [Vec4::ZERO; MOST_KEYS_ON_GRAPHICS_CARD];
    let mut colour_key_at = [Vec4::ZERO; MOST_KEYS_ON_GRAPHICS_CARD / 4];
    for (nth, ColorKey { at, color }) in settings.color_over_life.iter().take(MOST_KEYS_ON_GRAPHICS_CARD).enumerate() {
        colour_keys[nth] = linear(*color);
        colour_key_at[nth / 4][nth % 4] = *at;
    }
    let [shortest, longest] = settings.life;
    CardStep {
        emitter: emitter.compute_matrix(),
        turn: Mat4::from_quat(rotation),
        speed_spread: Vec3::from(settings.speed).extend(settings.spread),
        area_gravity: Vec3::from(settings.area).extend(settings.gravity),
        drag_wander_life: Vec4::new(settings.drag, settings.wander, shortest, longest),
        size_streak_dt: Vec4::new(settings.size[0], settings.size[1], settings.streak, dt),
        colour: linear(settings.color),
        end_colour: linear(settings.end_color),
        counts: UVec4::from_array(counts),
        keys: UVec4::new(
            first(settings.size_over_life.len()) as u32,
            first(settings.color_over_life.len()) as u32,
            first(settings.speed_over_life.len()) as u32,
            seed,
        ),
        size_speed_keys,
        colour_keys,
        colour_key_at,
    }
}

/// Every emitter's steps on the graphics card this frame, for the render world: filled
/// by `simulate`, taken as the frame is drawn.
#[derive(Resource, Default)]
pub(crate) struct CardSteps(pub(crate) Vec<CardRun>);

/// One emitter's steps this frame.
#[derive(Clone, Debug)]
pub(crate) struct CardRun {
    pub(crate) buffer: AssetId<ShaderStorageBuffer>,
    pub(crate) room: u32,
    pub(crate) steps: Vec<CardStep>,
}

/// The graphics card's part: the compute shader, run once a frame before the views.
pub(crate) struct OnCardPlugin;

impl Plugin for OnCardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CardSteps>().init_resource::<CardQuads>();
        // (A test's app may have no shaders, and draws nothing.)
        if app.world().contains_resource::<Assets<Shader>>() {
            load_internal_asset!(app, SIMULATE_SHADER, "gpu_particles.wgsl", Shader::from_wgsl);
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<Runs>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(Render, prepare.in_set(RenderSet::PrepareBindGroups));
        let mut graph = render_app.world_mut().resource_mut::<RenderGraph>();
        graph.add_node(SimulateLabel, SimulateNode);
        // Before any camera draws them.
        graph.add_node_edge(SimulateLabel, bevy::render::graph::CameraDriverLabel);
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app.init_resource::<SimulatePipeline>();
    }
}

/// The steps waiting to be run, and those ready this frame.
#[derive(Resource, Default)]
struct Runs {
    /// With the frames each has waited.
    waiting: Vec<(CardRun, u32)>,
    ready: Vec<ReadyRun>,
    steps: DynamicUniformBuffer<CardStep>,
}

/// One emitter's steps, ready to run: its bind group and each step's place among the
/// steps.
struct ReadyRun {
    bind_group: BindGroup,
    offsets: Vec<u32>,
    groups: u32,
}

/// This frame's steps join those waiting (as the shader is made, a buffer sent).
fn extract(steps: Extract<Res<CardSteps>>, mut runs: ResMut<Runs>) {
    for run in &steps.0 {
        match runs.waiting.iter_mut().find(|(waiting, _)| waiting.buffer == run.buffer && waiting.room == run.room) {
            Some((waiting, _)) => waiting.steps.extend_from_slice(&run.steps),
            None => runs.waiting.push((run.clone(), 0)),
        }
    }
}

fn prepare(
    mut runs: ResMut<Runs>,
    buffers: Res<RenderAssets<GpuShaderStorageBuffer>>,
    pipeline: Res<SimulatePipeline>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let runs = &mut *runs;
    runs.ready.clear();
    let ready = cache.get_compute_pipeline(pipeline.id).is_some();
    let mut taken = Vec::new();
    runs.waiting.retain_mut(|(run, waited)| {
        if ready && buffers.get(run.buffer).is_some() {
            taken.push(std::mem::replace(run, CardRun { buffer: run.buffer, room: run.room, steps: Vec::new() }));
            return false;
        }
        *waited += 1;
        *waited < MOST_FRAMES_WAITED
    });
    if taken.is_empty() {
        return;
    }
    runs.steps.clear();
    let offsets: Vec<Vec<u32>> = taken.iter().map(|run| run.steps.iter().map(|step| runs.steps.push(step)).collect()).collect();
    runs.steps.write_buffer(&device, &queue);
    let Some(steps) = runs.steps.binding() else { return };
    for (run, offsets) in taken.iter().zip(offsets) {
        let Some(buffer) = buffers.get(run.buffer) else { continue };
        let bind_group = device.create_bind_group(
            "nos_gpu_particles",
            &pipeline.layout,
            &BindGroupEntries::sequential((buffer.buffer.as_entire_binding(), steps.clone())),
        );
        runs.ready.push(ReadyRun { bind_group, offsets, groups: run.room.div_ceil(GROUP) });
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct SimulateLabel;

/// Runs every emitter's steps, in order, before the views are drawn.
struct SimulateNode;

impl render_graph::Node for SimulateNode {
    fn run(&self, _graph: &mut RenderGraphContext, render_context: &mut RenderContext, world: &World) -> Result<(), NodeRunError> {
        let runs = world.resource::<Runs>();
        if runs.ready.is_empty() {
            return Ok(());
        }
        let (cache, pipeline) = (world.resource::<PipelineCache>(), world.resource::<SimulatePipeline>());
        let Some(simulate) = cache.get_compute_pipeline(pipeline.id) else { return Ok(()) };
        let mut pass = render_context
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor { label: Some("nos_gpu_particles_pass"), timestamp_writes: None });
        pass.set_pipeline(simulate);
        for run in &runs.ready {
            for offset in &run.offsets {
                pass.set_bind_group(0, &run.bind_group, &[*offset]);
                pass.dispatch_workgroups(run.groups, 1, 1);
            }
        }
        Ok(())
    }
}

#[derive(Resource)]
struct SimulatePipeline {
    layout: BindGroupLayout,
    id: CachedComputePipelineId,
}

impl FromWorld for SimulatePipeline {
    fn from_world(world: &mut World) -> Self {
        let layout = world.resource::<RenderDevice>().create_bind_group_layout(
            "nos_gpu_particles_layout",
            &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, (storage_buffer_sized(false, None), uniform_buffer::<CardStep>(true))),
        );
        let id = world.resource::<PipelineCache>().queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("nos_gpu_particles_pipeline".into()),
            layout: vec![layout.clone()],
            push_constant_ranges: vec![],
            shader: SIMULATE_SHADER,
            shader_defs: vec![],
            entry_point: "simulate".into(),
            zero_initialize_workgroup_memory: false,
        });
        Self { layout, id }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rain() -> Particles {
        Particles { simulate_on: super::super::SimulateOn::GraphicsCard, ..Particles::rain() }
    }

    #[test]
    fn room_is_kept_for_what_is_out_at_once_in_powers_of_two() {
        // 500 a second for up to a second: 625 with some to spare.
        assert_eq!(room_for(&rain()), 1024);
        assert_eq!(room_for(&Particles { rate: 0.0, burst: 10, ..rain() }), LEAST_ROOM);
        assert_eq!(room_for(&Particles { rate: 40_000.0, life: [1.0, 2.0], ..rain() }), MOST_ON_GRAPHICS_CARD);
        assert_eq!(room_for(&Particles { rate: f32::INFINITY, ..rain() }), MOST_ON_GRAPHICS_CARD);
        assert_eq!(room_for(&Particles { rate: f32::NAN, ..rain() }), LEAST_ROOM);
    }

    #[test]
    fn quads_have_four_corners_each_with_its_place_in_the_ring() {
        let mesh = quads(256);
        assert_eq!(mesh.count_vertices(), 1024);
        assert_eq!(mesh.indices().unwrap().len(), 256 * 6);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(at)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        assert_eq!(at[4 * 7 + 2], [1.0, 1.0, 7.0]);
    }

    /// What's out is counted from what was given off, until their longest life is over;
    /// the ring goes round; a clear takes all and tells the shader once.
    #[test]
    fn what_is_out_is_counted_by_when_it_was_given_off() {
        let settings = Particles { life: [0.5, 1.0], ..rain() };
        let mut card = OnCard::new(Handle::default(), 256);
        let at = GlobalTransform::IDENTITY;
        card.step(&settings, &at, 0.125, 200, 1);
        card.step(&settings, &at, 0.125, 100, 2);
        assert_eq!(card.out(), 256, "no more than its room");
        let counts: Vec<UVec4> = card.steps.iter().map(|step| step.counts).collect();
        assert_eq!(counts, [UVec4::new(0, 200, 256, 0), UVec4::new(200, 100, 256, 0)]);
        for _ in 0..6 {
            card.step(&settings, &at, 0.125, 0, 3);
        }
        assert_eq!(card.out(), 100, "the first gone once a second is over");
        card.step(&settings, &at, 0.125, 0, 3);
        assert_eq!(card.out(), 0);
        card.step(&settings, &at, 0.125, 10, 4);
        assert_eq!(card.steps.last().unwrap().counts, UVec4::new(44, 10, 256, 0), "round the ring");
        card.clear();
        assert_eq!(card.out(), 0);
        card.step(&settings, &at, 0.0, 0, 5);
        card.step(&settings, &at, 0.0, 0, 6);
        let last: Vec<u32> = card.steps.iter().rev().take(2).map(|step| step.counts.w).collect();
        assert_eq!(last, [1, 0], "cleared once");
        assert_eq!(card.steps.len(), 11, "a still step with nothing new isn't sent");
    }

    /// The step's numbers: the emitter's settings, its colours made linear, its keys.
    #[test]
    fn a_step_carries_the_emitters_settings_and_keys() {
        let settings = Particles {
            size_over_life: vec![LifeKey { at: 0.0, value: 0.1 }, LifeKey { at: 1.0, value: 0.3 }],
            color_over_life: (0..10).map(|nth| ColorKey { at: nth as f32 / 9.0, color: [1.0, 0.5, 0.0, 1.0] }).collect(),
            ..rain()
        };
        let at = GlobalTransform::from(Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(Quat::from_rotation_y(1.0)));
        let step = step_of(&settings, &at, 0.016, [0, 5, 256, 0], 9);
        assert_eq!(step.emitter.w_axis, Vec4::new(1.0, 2.0, 3.0, 1.0));
        assert_eq!(step.turn.w_axis, Vec4::W);
        assert_eq!(step.keys, UVec4::new(2, MOST_KEYS_ON_GRAPHICS_CARD as u32, 0, 9));
        assert_eq!(step.size_speed_keys[1], Vec4::new(1.0, 0.3, 0.0, 0.0));
        assert!((step.colour_keys[0].y - 0.214).abs() < 0.01, "linear: {}", step.colour_keys[0]);
        assert_eq!(step.colour_key_at[1].x, 4.0 / 9.0);
        assert_eq!(step.size_streak_dt.w, 0.016);
    }

    /// The shaders read the particles and the steps as laid out here.
    #[test]
    fn the_shaders_read_the_same_numbers() {
        let fields = |shader: &str, name: &str| -> Vec<String> {
            let body = shader.split(&format!("struct {name} {{")).nth(1).unwrap().split('}').next().unwrap();
            body.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//")).map(|line| line.split(':').next().unwrap().to_owned()).collect()
        };
        let (simulate, drawn) = (include_str!("gpu_particles.wgsl"), include_str!("../render/nos_vertex_lit.wgsl"));
        let particle = ["at_age", "speed_life", "colour", "stretch_half", "seed"];
        assert_eq!(fields(simulate, "NosGpuParticle"), particle);
        assert_eq!(fields(drawn, "NosGpuParticle"), particle);
        let step = [
            "emitter", "turn", "speed_spread", "area_gravity", "drag_wander_life", "size_streak_dt", "colour", "end_colour", "counts", "keys",
            "size_speed_keys", "colour_keys", "colour_key_at",
        ];
        assert_eq!(fields(simulate, "Step"), step);
        assert_eq!(CardParticle::min_size().get() as usize, crate::render::GPU_PARTICLE_BYTES);
        assert_eq!(CardStep::min_size().get(), 16 * 4 * 2 + 16 * 8 + 16 * (8 + 8 + 2));
        assert!(simulate.contains(&format!("@workgroup_size({GROUP})")));
        assert!(simulate.contains(&format!("const MOST_KEYS: u32 = {}u;", MOST_KEYS_ON_GRAPHICS_CARD)));
    }
}
