//! The numbers of the `stats` pages beyond the frame's times ([`StatNumbers`]):
//! `stats draw` (meshes, triangles, vertices and lights drawn), `stats objects`
//! (entities, level objects, objects with a class and the classes with most),
//! `stats sound` (sounds playing, heard, the loudest) and `stats memory` (the
//! program's, the graphics card's, textures', meshes' and sounds'). Worked out
//! twice a second, only for the pages shown. Unreal: `stat rhi` and `stat
//! scenerendering`, `stat engine`, `stat soundwaves`, `stat memory`.

use std::time::{Duration, Instant};

use bevy::{
    prelude::*,
    render::{mesh::{Indices, PrimitiveTopology}, renderer::RenderDevice},
};

use super::ShownStats;
use crate::{
    actor::ActorData,
    level::LevelObject,
    render::{NosEnvironment, NosPointLight, NosSpotLight},
    sound::{SoundFile, Voice},
};

/// The numbers of the pages shown, none for those that aren't.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct StatNumbers {
    pub draw: Option<DrawNumbers>,
    pub objects: Option<ObjectNumbers>,
    pub sound: Option<SoundNumbers>,
    pub memory: Option<MemoryNumbers>,
}

/// What was drawn (`stats draw`): meshes in a view and what they're made of, as
/// the game asked for them, and lights.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawNumbers {
    /// Meshes seen by a view (each a draw of its own before Bevy batches them).
    pub meshes: usize,
    pub triangles: u64,
    pub vertices: u64,
    /// Point and spot lights, and the sun if it shines.
    pub lights: usize,
    /// Of them, those casting real-time shadows (per-pixel lighting).
    pub shadowed_lights: usize,
}

/// What's in the world (`stats objects`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectNumbers {
    /// Everything the engine keeps, the editor's own and the drawing's too.
    pub entities: u32,
    /// The level's objects, as Scene lists them.
    pub level_objects: usize,
    /// Objects of a game class (C++ or Rust).
    pub with_class: usize,
    /// The classes, those with most objects first: name, how many.
    pub classes: Vec<(String, usize)>,
}

/// The sounds (`stats sound`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundNumbers {
    pub playing: usize,
    /// Of them, those the mixer may play now (up to [`crate::sound::mixer::MAX_AUDIBLE`] are).
    pub heard: usize,
    /// The loudest heard: sound, volume reaching the ears (1 is full).
    pub loudest: Vec<(String, f32)>,
}

/// Memory (`stats memory`), in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryNumbers {
    /// The program's memory in use (Windows' working set) and all it has
    /// asked for (its committed memory); none where that can't be had.
    pub program: Option<(u64, u64)>,
    /// What the graphics card's memory holds of the engine's, where its driver says.
    pub graphics: Option<u64>,
    /// How many, and their bytes as the engine keeps them.
    pub textures: (usize, u64),
    pub meshes: (usize, u64),
    pub sounds: (usize, u64),
}

/// How often the numbers are worked out again.
pub const STATS_EVERY: Duration = Duration::from_millis(500);

/// The loudest sounds and the classes with most objects listed.
const LISTED: usize = 5;

/// Works out the pages shown again, twice a second (at once for a page just
/// shown); forgets those that aren't.
pub(super) fn gather_stats(world: &mut World, mut last: Local<Option<Instant>>) {
    let Some(shown) = world.get_resource::<ShownStats>().copied() else { return };
    let numbers = world.get_resource_or_init::<StatNumbers>().clone();
    let new_page = (shown.draw && numbers.draw.is_none())
        || (shown.objects && numbers.objects.is_none())
        || (shown.sound && numbers.sound.is_none())
        || (shown.memory && numbers.memory.is_none());
    let forgotten = (!shown.draw && numbers.draw.is_some())
        || (!shown.objects && numbers.objects.is_some())
        || (!shown.sound && numbers.sound.is_some())
        || (!shown.memory && numbers.memory.is_some());
    let due = last.is_none_or(|at| at.elapsed() >= STATS_EVERY);
    if !new_page && !forgotten && !(due && (shown.draw || shown.objects || shown.sound || shown.memory)) {
        return;
    }
    *last = Some(Instant::now());
    let numbers = StatNumbers {
        draw: shown.draw.then(|| draw_numbers(world)),
        objects: shown.objects.then(|| object_numbers(world)),
        sound: shown.sound.then(|| sound_numbers(world)),
        memory: shown.memory.then(|| memory_numbers(world)),
    };
    world.insert_resource(numbers);
}

fn draw_numbers(world: &mut World) -> DrawNumbers {
    let mut numbers = DrawNumbers::default();
    let mut seen = world.query::<(&ViewVisibility, &Mesh3d)>();
    let meshes = world.get_resource::<Assets<Mesh>>();
    for (visibility, mesh) in seen.iter(world) {
        if !visibility.get() {
            continue;
        }
        numbers.meshes += 1;
        let Some(mesh) = meshes.and_then(|m| m.get(&mesh.0)) else { continue };
        let vertices = mesh.count_vertices() as u64;
        numbers.vertices += vertices;
        if mesh.primitive_topology() == PrimitiveTopology::TriangleList {
            numbers.triangles += mesh.indices().map_or(vertices, |i| i.len() as u64) / 3;
        }
    }
    let sun = world.get_resource::<NosEnvironment>().is_some_and(|env| env.sun_intensity > 0.0);
    numbers.lights = count::<With<NosPointLight>>(world) + count::<With<NosSpotLight>>(world) + usize::from(sun);
    let mut shadows = 0;
    shadows += world.query::<&PointLight>().iter(world).filter(|l| l.shadows_enabled).count();
    shadows += world.query::<&SpotLight>().iter(world).filter(|l| l.shadows_enabled).count();
    shadows += world.query::<&DirectionalLight>().iter(world).filter(|l| l.shadows_enabled).count();
    numbers.shadowed_lights = shadows;
    numbers
}

fn count<F: bevy::ecs::query::QueryFilter>(world: &mut World) -> usize {
    world.query_filtered::<(), F>().iter(world).count()
}

fn object_numbers(world: &mut World) -> ObjectNumbers {
    let mut classes: std::collections::BTreeMap<String, usize> = Default::default();
    for data in world.query::<&ActorData>().iter(world) {
        *classes.entry(data.class.clone()).or_default() += 1;
    }
    let mut classes: Vec<(String, usize)> = classes.into_iter().collect();
    classes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ObjectNumbers {
        entities: world.entities().len(),
        level_objects: count::<With<LevelObject>>(world),
        with_class: classes.iter().map(|(_, n)| n).sum(),
        classes,
    }
}

fn sound_numbers(world: &mut World) -> SoundNumbers {
    let mut numbers = SoundNumbers::default();
    let mut heard: Vec<(String, f32)> = Vec::new();
    for voice in world.query::<&Voice>().iter(world) {
        numbers.playing += 1;
        if voice.is_heard() {
            heard.push((voice.sound().to_owned(), voice.heard.gain));
        }
    }
    numbers.heard = heard.len();
    heard.sort_by(|a, b| b.1.total_cmp(&a.1));
    heard.truncate(LISTED);
    numbers.loudest = heard;
    numbers
}

fn memory_numbers(world: &mut World) -> MemoryNumbers {
    let mut numbers = MemoryNumbers { program: program_memory(), ..default() };
    if let Some(device) = world.get_resource::<RenderDevice>() {
        numbers.graphics = device.wgpu_device().generate_allocator_report().map(|report| report.total_allocated_bytes);
    }
    if let Some(images) = world.get_resource::<Assets<Image>>() {
        numbers.textures = (images.len(), images.iter().map(|(_, image)| image_bytes(image)).sum());
    }
    if let Some(meshes) = world.get_resource::<Assets<Mesh>>() {
        numbers.meshes = (meshes.len(), meshes.iter().map(|(_, mesh)| mesh_bytes(mesh)).sum());
    }
    if let Some(sounds) = world.get_resource::<Assets<SoundFile>>() {
        numbers.sounds = (sounds.len(), sounds.iter().map(|(_, sound)| sound.bytes() as u64).sum());
    }
    numbers
}

/// A texture's bytes with its smaller copies (mipmaps), as the graphics card keeps it.
pub fn image_bytes(image: &Image) -> u64 {
    let texture = &image.texture_descriptor;
    let format = texture.format;
    let (block_width, block_height) = format.block_dimensions();
    let block = format.block_copy_size(None).unwrap_or(4) as u64;
    let layers = texture.size.depth_or_array_layers.max(1) as u64;
    (0..texture.mip_level_count.max(1))
        .map(|level| {
            let width = (texture.size.width >> level).max(1).div_ceil(block_width) as u64;
            let height = (texture.size.height >> level).max(1).div_ceil(block_height) as u64;
            width * height * block * layers
        })
        .sum()
}

/// A mesh's vertices' and indices' bytes.
pub fn mesh_bytes(mesh: &Mesh) -> u64 {
    let vertices = (mesh.count_vertices() * mesh.get_vertex_size() as usize) as u64;
    let indices = match mesh.indices() {
        Some(Indices::U16(i)) => i.len() as u64 * 2,
        Some(Indices::U32(i)) => i.len() as u64 * 4,
        None => 0,
    };
    vertices + indices
}

/// This program's memory in use and committed (Windows: `GetProcessMemoryInfo`).
#[cfg(windows)]
fn program_memory() -> Option<(u64, u64)> {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut counters = Counters { cb: std::mem::size_of::<Counters>() as u32, ..default() };
    // SAFETY: the counters are the size said, written by Windows only within it;
    // the current process's handle needn't be closed.
    let done = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    (done != 0).then_some((counters.working_set_size as u64, counters.pagefile_usage as u64))
}

#[cfg(not(windows))]
fn program_memory() -> Option<(u64, u64)> {
    None
}
