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
/// of two, at most [`MOST_ON_GRAPHICS_CARD`]. Its ring only grows while it plays (a rate
/// or a parameter raised past it: [`OnCard::grown`], those out kept); one lowered keeps
/// the room it had, so a value going up and down doesn't make it again each time.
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
    // (Only the graphics card's: no copy kept here, 18 MB at the most room.)
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices))
}

/// The quad meshes made, by their room, shared by every emitter with that much; one no
/// emitter uses any more is let go of ([`keep_only`](Self::keep_only)).
#[derive(Resource, Default)]
pub(crate) struct CardQuads(pub(crate) HashMap<u32, Handle<Mesh>>);

impl CardQuads {
    pub(crate) fn of(&mut self, room: u32, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.0.entry(room).or_insert_with(|| meshes.add(quads(room))).clone()
    }

    /// Lets go of the quads of every room but those `used`: gone once no emitter draws
    /// with them.
    pub(crate) fn keep_only(&mut self, used: &[u32]) {
        self.0.retain(|room, _| used.contains(room));
    }
}

/// A ring of `room` particles on the graphics card, all out (nothing in it yet), which a
/// larger one it grows into can be copied from.
pub(crate) fn ring(room: u32) -> ShaderStorageBuffer {
    let mut ring = ShaderStorageBuffer::with_size(room as usize * CardParticle::min_size().get() as usize, RenderAssetUsages::default());
    ring.buffer_description.usage |= BufferUsages::COPY_SRC | BufferUsages::COPY_DST;
    ring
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
    /// The smaller ring it has grown from, to be copied into the start of this one first:
    /// its buffer and room, until told to the graphics card.
    pub(crate) grown_from: Option<(AssetId<ShaderStorageBuffer>, u32)>,
}

impl OnCard {
    pub(crate) fn new(buffer: Handle<ShaderStorageBuffer>, room: u32) -> Self {
        Self { buffer, room, next: 0, lived: 0.0, given: VecDeque::new(), clear: false, steps: Vec::new(), grown_from: None }
    }

    /// The same particles in a larger ring (`buffer`, of `room`): those out are copied
    /// into its start on the graphics card and live on, counted as they were; new ones
    /// are given off after them. (Unity's VFX Graph and Godot make theirs again, those out
    /// gone; Niagara grows its GPU buffers as needed.)
    pub(crate) fn grown(self, buffer: Handle<ShaderStorageBuffer>, room: u32) -> Self {
        let grown_from = Some((self.buffer.id(), self.room));
        Self { next: self.room % room.max(1), buffer, room, grown_from, ..self }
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
    pub(crate) steps: Vec<CardStep>,
    /// The smaller ring it grew from this frame ([`OnCard::grown_from`]).
    pub(crate) grown_from: Option<(AssetId<ShaderStorageBuffer>, u32)>,
}

/// Leaves out the first of `steps` waiting to be run whose particles are all gone by the
/// end of those after them (older than the longest life a step gives), so steps waiting for
/// the compute shader don't pile up: they're run in one frame, so nothing they leave out
/// would have been seen. A clear among those left out is kept, by the first that's run.
fn trim(steps: &mut Vec<CardStep>) {
    let mut after: f32 = steps.iter().map(|step| step.size_streak_dt.w).sum();
    let mut gone = 0;
    while gone + 1 < steps.len() {
        let step = &steps[gone];
        after -= step.size_streak_dt.w;
        if after < step.drag_wander_life.z.max(step.drag_wander_life.w) {
            break;
        }
        gone += 1;
    }
    if gone == 0 {
        return;
    }
    let clear = steps[..gone].iter().any(|step| step.counts.w != 0);
    steps.drain(..gone);
    if clear {
        steps[0].counts.w = 1;
    }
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
    waiting: Vec<Waiting>,
    ready: Vec<ReadyRun>,
    steps: DynamicUniformBuffer<CardStep>,
    /// The compute shader couldn't be made: said once.
    failed: bool,
}

/// One emitter's steps waiting to be run, as long as the compute shader or its buffer
/// isn't ready (a cold driver cache can take seconds), while its buffer is there.
#[derive(Default)]
struct Waiting {
    buffer: Option<AssetId<ShaderStorageBuffer>>,
    steps: Vec<CardStep>,
    /// The ring it grew from, held until copied into its start: that buffer, and how
    /// many bytes.
    copy: Option<(Buffer, u64)>,
}

/// One emitter's steps, ready to run: what's copied into its buffer first, its bind group
/// and each step's place among the steps.
struct ReadyRun {
    copy: Option<(Buffer, Buffer, u64)>,
    bind_group: BindGroup,
    offsets: Vec<u32>,
    groups: u32,
}

/// This frame's steps join those waiting; a ring grown takes what its smaller one had
/// waiting (never run, so not in the copy) or else a copy of it, held as it's let go of.
/// Those whose buffer is gone (its emitter gone, moved to the processor, grown) go.
fn extract(
    steps: Extract<Res<CardSteps>>,
    stored: Extract<Option<Res<Assets<ShaderStorageBuffer>>>>,
    buffers: Res<RenderAssets<GpuShaderStorageBuffer>>,
    mut runs: ResMut<Runs>,
) {
    for run in &steps.0 {
        let mut joined = Waiting { buffer: Some(run.buffer), ..default() };
        if let Some((from, room)) = run.grown_from {
            if let Some(nth) = runs.waiting.iter().position(|waiting| waiting.buffer == Some(from)) {
                joined = Waiting { buffer: Some(run.buffer), ..runs.waiting.remove(nth) };
            } else if let Some(from) = buffers.get(from) {
                joined.copy = Some((from.buffer.clone(), room as u64 * crate::render::GPU_PARTICLE_BYTES as u64));
            }
        }
        joined.steps.extend_from_slice(&run.steps);
        join(&mut runs.waiting, joined);
    }
    let there = |id: AssetId<ShaderStorageBuffer>| stored.as_ref().is_none_or(|stored| stored.contains(id));
    runs.waiting.retain(|waiting| waiting.buffer.is_some_and(there));
    for waiting in &mut runs.waiting {
        trim(&mut waiting.steps);
    }
}

/// `run` joins what's waiting for its buffer, or waits by itself.
fn join(waiting: &mut Vec<Waiting>, run: Waiting) {
    match waiting.iter_mut().find(|other| other.buffer == run.buffer) {
        Some(other) => {
            other.steps.extend(run.steps);
            other.copy = other.copy.take().or(run.copy);
        }
        None => waiting.push(run),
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
    if let CachedPipelineState::Err(error) = cache.get_compute_pipeline_state(pipeline.id) {
        if !runs.failed {
            error!("Particles on the graphics card can't be worked out there, the compute shader couldn't be made: {error}");
            runs.failed = true;
        }
        runs.waiting.clear();
        return;
    }
    // Until the shader is made, all wait; then each as its buffer is sent.
    if cache.get_compute_pipeline(pipeline.id).is_none() {
        return;
    }
    let mut taken = Vec::new();
    runs.waiting.retain_mut(|waiting| match waiting.buffer.and_then(|id| buffers.get(id)) {
        Some(buffer) => {
            taken.push((buffer.buffer.clone(), std::mem::take(waiting)));
            false
        }
        None => true,
    });
    if taken.is_empty() {
        return;
    }
    runs.steps.clear();
    let offsets: Vec<Vec<u32>> = taken.iter().map(|(_, run)| run.steps.iter().map(|step| runs.steps.push(step)).collect()).collect();
    runs.steps.write_buffer(&device, &queue);
    let Some(steps) = runs.steps.binding() else { return };
    for ((buffer, run), offsets) in taken.into_iter().zip(offsets) {
        let bind_group = device.create_bind_group("nos_gpu_particles", &pipeline.layout, &BindGroupEntries::sequential((buffer.as_entire_binding(), steps.clone())));
        // (Its room, as the buffer's size says.)
        let room = (buffer.size() / crate::render::GPU_PARTICLE_BYTES as u64) as u32;
        let copy = run.copy.map(|(from, bytes)| {
            let bytes = bytes.min(buffer.size()).min(from.size());
            (from, buffer.clone(), bytes)
        });
        runs.ready.push(ReadyRun { copy, bind_group, offsets, groups: room.div_ceil(GROUP) });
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
        let encoder = render_context.command_encoder();
        // A grown ring's particles first, from the smaller one (stepped no more).
        for (from, to, bytes) in runs.ready.iter().filter_map(|run| run.copy.as_ref()) {
            encoder.copy_buffer_to_buffer(from, 0, to, 0, *bytes);
        }
        let mut pass = encoder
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
        assert_eq!(mesh.asset_usage, RenderAssetUsages::RENDER_WORLD, "no copy kept on the processor's side");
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

    /// A larger ring keeps what's out and how it's counted, says once what it grew from,
    /// and gives off its new ones after the smaller one's room.
    #[test]
    fn a_grown_ring_keeps_what_is_out() {
        let settings = Particles { life: [0.5, 1.0], ..rain() };
        let at = GlobalTransform::IDENTITY;
        let weak = |n: u128| Handle::<ShaderStorageBuffer>::Weak(AssetId::Uuid { uuid: bevy::asset::uuid::Uuid::from_u128(n) });
        let (smaller, larger) = (weak(1), weak(2));
        let mut card = OnCard::new(smaller.clone(), 256);
        card.step(&settings, &at, 0.125, 200, 1);
        card.steps.clear();
        let mut card = card.grown(larger.clone(), 1024);
        assert_eq!((card.buffer.id(), card.room, card.out()), (larger.id(), 1024, 200));
        assert_eq!(card.grown_from, Some((smaller.id(), 256)));
        card.step(&settings, &at, 0.125, 10, 2);
        assert_eq!(card.steps[0].counts, UVec4::new(256, 10, 1024, 0), "after the smaller one's");
        assert_eq!(card.out(), 210);
    }

    /// Steps waiting long for the compute shader are kept, but for those whose particles
    /// are all gone by the end of the rest; a clear among those is kept. Steps for one
    /// buffer wait together, the first copy kept.
    #[test]
    fn steps_wait_for_the_shader_and_only_unseen_ones_are_left_out() {
        let settings = Particles { life: [0.5, 1.0], ..rain() };
        let at = GlobalTransform::IDENTITY;
        let step = |nth: u32| step_of(&settings, &at, 0.125, [nth % 256, 1, 256, (nth == 0) as u32], nth);
        // 40 frames of 1/8 s: the last second's 8 kept.
        let mut steps: Vec<CardStep> = (0..40).map(step).collect();
        trim(&mut steps);
        assert_eq!(steps.iter().map(|step| step.keys.w).collect::<Vec<_>>(), (32..40).collect::<Vec<_>>());
        assert_eq!(steps[0].counts.w, 1, "the clear kept");
        let mut few: Vec<CardStep> = (1..6).map(step).collect();
        trim(&mut few);
        assert_eq!((few.len(), few[0].counts.w), (5, 0), "all seen");
        let mut waiting = Vec::new();
        let buffer = Some(AssetId::<ShaderStorageBuffer>::default());
        join(&mut waiting, Waiting { buffer, steps: vec![step(1)], copy: None });
        join(&mut waiting, Waiting { buffer, steps: vec![step(2), step(3)], copy: None });
        join(&mut waiting, Waiting { buffer: None, steps: vec![step(4)], copy: None });
        assert_eq!(waiting.iter().map(|waiting| waiting.steps.len()).collect::<Vec<_>>(), [3, 1]);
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
