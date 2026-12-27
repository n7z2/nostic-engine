//! Screen effects: a game's own shader run over a camera's whole picture, with
//! named settings, like Unreal's post-process materials on a camera
//! (`UCameraComponent::AddOrUpdateBlendable`, a `UMaterialInstanceDynamic`'s
//! scalar parameters). Game code puts them on with `screen.add_effect`.
//!
//! The shader is a `.wgsl` file in the game's `assets/`. It imports what the
//! engine gives (`nos::screen_effect`: the picture so far, a sampler, the
//! picture's size and the time), declares its settings as a `struct Settings`
//! at binding 3 and has a `fragment` entry point:
//!
//! ```wgsl
//! #import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
//! #import nos::screen_effect::screen_colour
//!
//! struct Settings {
//!     /// 0 keeps the colour, 1 is black and white.
//!     grey: f32, // = 1.0
//! }
//! @group(0) @binding(3) var<uniform> settings: Settings;
//!
//! @fragment
//! fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
//!     let c = screen_colour(in.uv).rgb;
//!     let y = dot(c, vec3(0.299, 0.587, 0.114));
//!     return vec4(mix(c, vec3(y), settings.grey), 1.0);
//! }
//! ```
//!
//! Settings are `f32` (`screen.set_effect_value`) or `vec2<f32>` to
//! `vec4<f32>` (`screen.set_effect_vector`); the numbers after `// =` are
//! their defaults (0 without one), the `///` lines above them say what they
//! do. A `vec3` or `vec4` marked `// colour` (`// colour = 1, 0.8, 0.6`) is a
//! colour: written and set as a colour picker shows it (sRGB, as `Colour`
//! everywhere in the engine), given to the shader as linear light like the
//! picture it reads (alpha as it is), and picked with a swatch in Details. Effects run after tonemapping and
//! before widgets are drawn (as in Unreal, post-process materials don't touch
//! UMG), in the order they were added, after those of the Post Process
//! Volumes the camera is in (`post_process_volume`).
//!
//! Each shader is checked before it's drawn, as the renderer will compile it
//! ([`check_effect_shader`]). In the editor a file changed on disk is checked
//! and drawn again at once (hot reload); one with a mistake isn't drawn, the
//! last version that worked stays on screen and [`EffectShaders::problem`]
//! says what's wrong, as Unreal keeps the last compiled material.
//!
//! An effect can also be a screen effect material (a `.material.ron` of the kind Screen
//! Effect, made from blocks in the Material tab): its blocks are turned into such a shader
//! ([`crate::material::graph::Compiled::screen_effect_source`]), made again as the material
//! (or a parent or group of it) changes, its parameters its settings by their names in
//! lower case with `_` between words (`edge_colour` for "Edge Colour"; either is taken).
//! Unreal: a post-process material made in the Material Editor.

use std::collections::{HashMap, HashSet};

use bevy::{
    asset::{load_internal_asset, weak_handle},
    core_pipeline::{
        core_3d::graph::{Core3d, Node3d},
        fullscreen_vertex_shader::fullscreen_shader_vertex_state,
    },
    ecs::query::QueryItem,
    prelude::*,
    render::{
        render_graph::{
            NodeRunError, RenderGraphApp, RenderGraphContext, RenderLabel, ViewNode, ViewNodeRunner,
        },
        render_resource::{
            binding_types::{sampler, texture_2d, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice},
        sync_world::RenderEntity,
        view::ViewTarget,
        Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
};

use serde::{Deserialize, Serialize};

use super::post_process_volume::FinalScreenEffects;
use crate::{
    level::{LevelObject, ObjectKind},
    material::{graph::setting_name, is_material_file, MaterialAsset, MaterialFiles, MaterialKind},
};

/// `nos::screen_effect`, which a game's effect imports.
const IMPORT_SHADER: Handle<Shader> = weak_handle!("6f1c2d4e-8a3b-4c5d-9e7f-0a1b2c3d4e5f");
/// The same module under the engine's old name, `ps2::screen_effect`, so a
/// game's effect written before the engine was renamed still compiles.
const OLD_NAME_IMPORT_SHADER: Handle<Shader> = weak_handle!("8b3e4f60-ac5d-4e7f-9091-2c3d4e5f6071");
/// The picture as it is, under an effect mixed in by a weight below 1.
const COPY_SHADER: Handle<Shader> = weak_handle!("7a2d3e5f-9b4c-4d6e-8f80-1b2c3d4e5f60");

pub struct ScreenEffectPlugin;

impl Plugin for ScreenEffectPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, IMPORT_SHADER, "screen_effect.wgsl", Shader::from_wgsl);
        load_internal_asset!(app, COPY_SHADER, "screen_effect_copy.wgsl", Shader::from_wgsl);
        let old_name = include_str!("screen_effect.wgsl").replace("nos::screen_effect", "ps2::screen_effect");
        let old_name = Shader::from_wgsl(old_name, "nos_engine/render/screen_effect.wgsl (old name)");
        app.world_mut().resource_mut::<Assets<Shader>>().insert(OLD_NAME_IMPORT_SHADER.id(), old_name);
        app.init_resource::<EffectShaders>()
            .add_systems(
                PostUpdate,
                (
                    load_effect_shaders,
                    // (Where materials are read.)
                    make_material_shaders.run_if(resource_exists::<Assets<MaterialAsset>>),
                    check_effect_shaders,
                )
                    .chain(),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<SpecializedRenderPipelines<ScreenEffectPipeline>>()
            .add_systems(ExtractSchedule, extract_screen_effects)
            .add_systems(Render, prepare_screen_effects.in_set(RenderSet::PrepareResources))
            .add_render_graph_node::<ViewNodeRunner<ScreenEffectNode>>(Core3d, ScreenEffectLabel)
            .add_render_graph_edges(Core3d, (Node3d::Tonemapping, ScreenEffectLabel, Node3d::EndMainPassPostProcessing));
    }

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.init_resource::<ScreenEffectPipeline>();
        }
    }
}

// --- On a camera ---

/// One shader over a camera's picture: an element of a camera's Post Process
/// Materials, set in Details and saved in the level, or put on from code.
/// Unreal: `FWeightedBlendable`, with its material instance's parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenEffect {
    /// The shader's file under the game's `assets/`, such as `"Shaders/Grey.wgsl"`;
    /// "" for none yet (nothing is drawn).
    pub shader: String,
    /// 0 to 1: how much of the effect's picture is mixed over the picture
    /// before it (0 is off). Unreal: a blendable's weight.
    pub weight: f32,
    /// Settings of one number set (in Details or from code), by name; the
    /// others keep the shader's defaults. Unreal: `ScalarParameterValues`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<(String, f32)>,
    /// Vector and colour settings set, by name: x, y, z, w (or r, g, b, a),
    /// as many used as the setting has. Unreal: `VectorParameterValues`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vectors: Vec<(String, [f32; 4])>,
}

impl Default for ScreenEffect {
    /// No shader yet, at full weight (Unreal's new blendable's 1).
    fn default() -> Self {
        Self { shader: String::new(), weight: 1.0, values: Vec::new(), vectors: Vec::new() }
    }
}

/// Whether `set`, a setting's name as it was set, is `name`: the same, or the same in
/// lower case with `_` between words (a material's parameter "Edge Colour" is its
/// setting `edge_colour`).
fn same_setting(set: &str, name: &str) -> bool {
    set == name || setting_name(set) == setting_name(name)
}

/// Where `name` is in `set`: by its own name first, then as [`same_setting`].
fn find_setting<T>(set: &[(String, T)], name: &str) -> Option<usize> {
    set.iter().position(|(n, _)| n == name).or_else(|| set.iter().position(|(n, _)| same_setting(n, name)))
}

impl ScreenEffect {
    /// The value set from code for `name`, if one was.
    pub fn value(&self, name: &str) -> Option<f32> {
        find_setting(&self.values, name).map(|at| self.values[at].1)
    }

    /// Sets `name` to `value`.
    pub fn set_value(&mut self, name: &str, value: f32) {
        match find_setting(&self.values, name) {
            Some(at) => self.values[at].1 = value,
            None => self.values.push((name.to_owned(), value)),
        }
    }

    /// `name` back to the shader's default: its value no longer set.
    pub fn reset_value(&mut self, name: &str) {
        self.values.retain(|(n, _)| !same_setting(n, name));
    }

    /// The vector or colour set for `name`, if one was.
    pub fn vector(&self, name: &str) -> Option<[f32; 4]> {
        find_setting(&self.vectors, name).map(|at| self.vectors[at].1)
    }

    /// Sets the vector or colour `name` to `value`.
    pub fn set_vector(&mut self, name: &str, value: [f32; 4]) {
        match find_setting(&self.vectors, name) {
            Some(at) => self.vectors[at].1 = value,
            None => self.vectors.push((name.to_owned(), value)),
        }
    }

    /// The vector or colour `name` back to the shader's default.
    pub fn reset_vector(&mut self, name: &str) {
        self.vectors.retain(|(n, _)| !same_setting(n, name));
    }

    /// No settings set: every one at the shader's default.
    pub fn clear_settings(&mut self) {
        self.values.clear();
        self.vectors.clear();
    }
}

/// On a camera (or a Camera placed in the level): the effects over its
/// picture, run in this order. Unreal: a camera's `PostProcessSettings.WeightedBlendables`.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ScreenEffects(pub Vec<ScreenEffect>);

impl ScreenEffects {
    /// The effect of `shader`, if it's on.
    pub fn get(&self, shader: &str) -> Option<&ScreenEffect> {
        self.0.iter().find(|e| e.shader == shader)
    }

    /// The effect of `shader`, if it's on, to change it.
    pub fn get_mut(&mut self, shader: &str) -> Option<&mut ScreenEffect> {
        self.0.iter_mut().find(|e| e.shader == shader)
    }

    /// Puts `shader` on after the others with `weight` (0 to 1), or only
    /// changes its weight if it's on already.
    pub fn add_or_update(&mut self, shader: &str, weight: f32) {
        let weight = if weight.is_nan() { 0.0 } else { weight.clamp(0.0, 1.0) };
        match self.get_mut(shader) {
            Some(effect) => effect.weight = weight,
            None => self.0.push(ScreenEffect { shader: shader.to_owned(), weight, ..default() }),
        }
    }

    /// Takes `shader` off; false if it wasn't on.
    pub fn remove(&mut self, shader: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|e| e.shader != shader);
        self.0.len() != before
    }
}

/// Effects game code put on; taken off when play stops.
#[derive(Component)]
pub(crate) struct ScreenEffectsFromPlay;

/// Whether `camera` can have effects: a 3D camera (effects are drawn in the
/// 3D pipeline; 2D and screen cameras have none), or a Camera placed in the
/// level (its picture's lens gets them).
pub(super) fn can_have_effects(world: &World, camera: Entity) -> bool {
    world.get::<Camera3d>(camera).is_some()
        || world.get::<LevelObject>(camera).is_some_and(|o| matches!(o.0, ObjectKind::Camera(_)))
}

/// Changes `camera`'s effects with `change`, storing them only if they changed.
fn change_effects<R>(world: &mut World, camera: Entity, change: impl FnOnce(&mut ScreenEffects) -> R) -> R {
    let before = world.get::<ScreenEffects>(camera).cloned().unwrap_or_default();
    let mut effects = before.clone();
    let result = change(&mut effects);
    if effects != before {
        world.entity_mut(camera).insert((effects, ScreenEffectsFromPlay));
    }
    result
}

/// See `ScreenGroup::add_effect`.
pub(crate) fn add_effect(world: &mut World, camera: Entity, shader: &str, weight: f32) -> bool {
    if shader.trim().is_empty() || world.get_entity(camera).is_err() || !can_have_effects(world, camera) {
        return false;
    }
    change_effects(world, camera, |effects| effects.add_or_update(shader, weight));
    true
}

/// See `ScreenGroup::remove_effect`.
pub(crate) fn remove_effect(world: &mut World, camera: Entity, shader: &str) -> bool {
    if world.get::<ScreenEffects>(camera).is_none_or(|e| e.get(shader).is_none()) {
        return false;
    }
    change_effects(world, camera, |effects| effects.remove(shader))
}

/// See `ScreenGroup::set_effect_value`.
pub(crate) fn set_effect_value(world: &mut World, camera: Entity, shader: &str, name: &str, value: f32) -> bool {
    if world.get::<ScreenEffects>(camera).is_none_or(|e| e.get(shader).is_none()) {
        return false;
    }
    let known = world.get_resource::<EffectShaders>().and_then(|s| s.settings(shader));
    if let Some(settings) = known {
        if settings.get(name).is_none_or(|s| s.numbers != 1) {
            warn!("Screen effect {shader} has no setting \"{name}\" of one number (f32) in its Settings");
            return false;
        }
    }
    change_effects(world, camera, |effects| {
        if let Some(effect) = effects.get_mut(shader) {
            effect.set_value(name, value);
        }
    });
    true
}

/// See `ScreenGroup::effect_value`.
pub(crate) fn effect_value(world: &World, camera: Entity, shader: &str, name: &str) -> f32 {
    let Some(effect) = world.get::<ScreenEffects>(camera).and_then(|e| e.get(shader)) else { return 0.0 };
    effect.value(name).unwrap_or_else(|| {
        let settings = world.get_resource::<EffectShaders>().and_then(|s| s.settings(shader));
        settings.and_then(|s| s.get(name)).filter(|s| s.numbers == 1).map_or(0.0, |s| s.default[0])
    })
}

/// See `ScreenGroup::set_effect_vector`.
pub(crate) fn set_effect_vector(world: &mut World, camera: Entity, shader: &str, name: &str, value: Vec4) -> bool {
    if world.get::<ScreenEffects>(camera).is_none_or(|e| e.get(shader).is_none()) {
        return false;
    }
    let known = world.get_resource::<EffectShaders>().and_then(|s| s.settings(shader));
    let mut value = value.to_array();
    if let Some(settings) = known {
        let Some(setting) = settings.get(name).filter(|s| s.numbers > 1) else {
            warn!("Screen effect {shader} has no vector or colour setting \"{name}\" (vec2<f32> to vec4<f32>) in its Settings");
            return false;
        };
        // Only the numbers it has.
        value[setting.numbers as usize..].fill(0.0);
    }
    change_effects(world, camera, |effects| {
        if let Some(effect) = effects.get_mut(shader) {
            effect.set_vector(name, value);
        }
    });
    true
}

/// See `ScreenGroup::effect_vector`.
pub(crate) fn effect_vector(world: &World, camera: Entity, shader: &str, name: &str) -> Vec4 {
    let Some(effect) = world.get::<ScreenEffects>(camera).and_then(|e| e.get(shader)) else { return Vec4::ZERO };
    let setting = world.get_resource::<EffectShaders>().and_then(|s| s.settings(shader)).and_then(|s| s.get(name));
    match (effect.vector(name), setting) {
        (_, Some(setting)) if setting.numbers == 1 => Vec4::ZERO,
        (Some(value), _) => Vec4::from_array(value),
        (None, Some(setting)) => Vec4::from_array(setting.default),
        (None, None) => Vec4::ZERO,
    }
}

// --- A shader's settings ---

/// One setting of an effect's shader: a field of its `Settings` struct.
/// Unreal: a material's scalar or vector parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectSetting {
    pub name: String,
    /// How many numbers: 1 for `f32`, 2 to 4 for `vec2<f32>` to `vec4<f32>`.
    pub numbers: u32,
    /// Bytes from the start of `Settings`, as WGSL lays it out.
    pub offset: u32,
    /// From `// = ...` after it; 0 where none is given.
    pub default: [f32; 4],
    /// Marked `// colour` (a `vec3` or `vec4` only): its numbers are a colour
    /// as a picker shows it (sRGB), given to the shader as linear light.
    pub colour: bool,
    /// The `///` lines above it.
    pub tooltip: String,
}

/// The settings a shader's `Settings` struct has, and its size in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectSettings {
    pub settings: Vec<EffectSetting>,
    /// A multiple of 16, at least 16.
    pub size: u32,
}

impl EffectSettings {
    /// The setting called `name`, if the shader has one (a material's parameter's name is
    /// taken too: [`same_setting`]).
    pub fn get(&self, name: &str) -> Option<&EffectSetting> {
        self.settings.iter().find(|s| s.name == name).or_else(|| self.settings.iter().find(|s| same_setting(&s.name, name)))
    }

    /// The bytes of the `Settings` uniform: the defaults, with the effect's
    /// `values` (one number) and `vectors` (more) where they're set, colours
    /// made linear. Names it doesn't have, or of the other kind, are left out.
    pub fn pack(&self, effect: &ScreenEffect) -> Vec<u8> {
        let mut bytes = vec![0u8; self.size as usize];
        for setting in &self.settings {
            let mut numbers = setting.default;
            if setting.numbers == 1 {
                if let Some(v) = effect.value(&setting.name) {
                    numbers[0] = v;
                }
            } else if let Some(v) = effect.vector(&setting.name) {
                numbers = v;
            }
            if setting.colour {
                for n in &mut numbers[..3] {
                    *n = bevy::color::Srgba::gamma_function(*n);
                }
            }
            for (i, n) in numbers.iter().take(setting.numbers as usize).enumerate() {
                let at = (setting.offset as usize) + i * 4;
                bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
        }
        bytes
    }
}

/// Reads the `struct Settings { ... }` of an effect's WGSL `source`: its
/// fields' names, where each sits, their defaults and descriptions. A shader
/// without one has no settings. An error says what it can't read.
pub fn read_settings(source: &str) -> Result<EffectSettings, String> {
    let Some(body) = settings_body(source) else {
        return Ok(EffectSettings { settings: Vec::new(), size: 16 });
    };
    let mut settings: Vec<EffectSetting> = Vec::new();
    let (mut end, mut align) = (0u32, 16u32);
    let mut doc = String::new();
    for line in body.lines() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("///") {
            if !doc.is_empty() {
                doc.push(' ');
            }
            doc.push_str(text.trim());
            continue;
        }
        let (code, comment) = match line.find("//") {
            Some(at) => (&line[..at], Some(&line[at + 2..])),
            None => (line, None),
        };
        // `// colour`, `// colour = 1, 0.5, 0`: a colour (the word alone or before `=`).
        let comment = comment.map(str::trim);
        let after_colour = comment.and_then(|c| c.strip_prefix("colour").or_else(|| c.strip_prefix("color")));
        let after_colour = after_colour.map(str::trim_start).filter(|rest| rest.is_empty() || rest.starts_with('='));
        let colour = after_colour.is_some();
        let default = match after_colour.or(comment).and_then(|c| c.strip_prefix('=')) {
            Some(numbers) => read_numbers(numbers)?,
            None => [0.0; 4],
        };
        for field in code.split(',').map(str::trim).filter(|f| !f.is_empty()) {
            if field.starts_with('@') {
                return Err(format!("\"{field}\": attributes (@align, @size) aren't read in Settings"));
            }
            let Some((name, kind)) = field.split_once(':') else {
                return Err(format!("\"{field}\" isn't \"name: type\""));
            };
            let name = name.trim();
            let (numbers, size, field_align) = match kind.split_whitespace().collect::<String>().as_str() {
                "f32" => (1, 4, 4),
                "vec2<f32>" | "vec2f" => (2, 8, 8),
                "vec3<f32>" | "vec3f" => (3, 12, 16),
                "vec4<f32>" | "vec4f" => (4, 16, 16),
                other => return Err(format!("{name}: {other} isn't f32 or vec2<f32> to vec4<f32>")),
            };
            if settings.iter().any(|s| s.name == name) {
                return Err(format!("{name} is there twice"));
            }
            if colour && numbers < 3 {
                return Err(format!("{name}: // colour is for vec3<f32> or vec4<f32>"));
            }
            let offset = end.div_ceil(field_align) * field_align;
            end = offset + size;
            align = align.max(field_align);
            settings.push(EffectSetting { name: name.to_owned(), numbers, offset, default, colour, tooltip: doc.clone() });
        }
        doc.clear();
    }
    Ok(EffectSettings { settings, size: end.div_ceil(align).max(1) * align })
}

/// What's between the braces of `struct Settings`, if there is one.
fn settings_body(source: &str) -> Option<&str> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    for (at, _) in source.match_indices("struct") {
        if source[..at].chars().next_back().is_some_and(ident) {
            continue;
        }
        let rest = &source[at + "struct".len()..];
        let name_at = rest.len() - rest.trim_start().len();
        if name_at == 0 {
            continue;
        }
        let rest = &rest[name_at..];
        let name_end = rest.find(|c: char| !ident(c)).unwrap_or(rest.len());
        if &rest[..name_end] != "Settings" {
            continue;
        }
        let Some(body) = rest[name_end..].trim_start().strip_prefix('{') else { continue };
        return body.find('}').map(|end| &body[..end]);
    }
    None
}

/// Up to four numbers, separated by commas (the rest of the comment after the
/// last one is skipped).
fn read_numbers(text: &str) -> Result<[f32; 4], String> {
    let mut numbers = [0.0; 4];
    for (i, part) in text.split(',').take(4).enumerate() {
        let word = part.split_whitespace().next().unwrap_or("");
        numbers[i] = word.trim_end_matches('f').parse().map_err(|_| format!("\"{}\" after // = isn't a number", word))?;
    }
    Ok(numbers)
}

// --- Checking a shader ---

/// Whether `shader`, a screen effect's file, can be drawn, checked as the
/// renderer will compile it (with the modules it imports, from `shaders`):
/// it must compile, have a `@fragment fn fragment` that reads at most
/// `@location(0)` (the picture's uv, `vec2<f32>`) and gives a `vec4<f32>` colour
/// at `@location(0)`, and use only what the engine binds: `@group(0)`,
/// `@binding(0)` the picture (`texture_2d<f32>`), `1` its sampler, `2`
/// `screen_info`, `3` its `Settings`. Gives its settings; `Ok(None)` while a
/// file it imports by path isn't loaded yet; an error (one line, with the line
/// number where there is one) says what's wrong.
/// Unreal: compiling a material, its errors in the Material Editor's Stats.
pub fn check_effect_shader(shader: &Shader, shaders: &Assets<Shader>) -> Result<Option<EffectSettings>, String> {
    use naga_oil::compose::{Composer, NagaModuleDescriptor, ShaderDefValue};
    let Source::Wgsl(source) = &shader.source else { return Err("only WGSL shaders can be screen effects".into()) };
    let settings = read_settings(source)?;
    // Lenient about what the graphics card can do: the renderer still checks that.
    let mut composer = Composer::default().with_capabilities(naga::valid::Capabilities::all());
    let modules: HashMap<&ShaderImport, &Shader> = shaders.iter().map(|(_, s)| (s.import_path(), s)).collect();
    for import in shader.imports() {
        match add_import(&mut composer, &modules, import) {
            Ok(()) => {}
            Err(None) => return Ok(None),
            Err(Some(problem)) => return Err(problem),
        }
    }
    let defs = shader.shader_defs.iter().map(|def| match def {
        ShaderDefVal::Bool(k, v) => (k.clone(), ShaderDefValue::Bool(*v)),
        ShaderDefVal::Int(k, v) => (k.clone(), ShaderDefValue::Int(*v)),
        ShaderDefVal::UInt(k, v) => (k.clone(), ShaderDefValue::UInt(*v)),
    });
    let module = composer
        .make_naga_module(NagaModuleDescriptor { shader_defs: defs.collect(), ..shader.into() })
        .map_err(|e| short_error(&e.emit_to_string(&composer)))?;
    check_entry_point(&module)?;
    check_bindings(&module, &settings)?;
    Ok(Some(settings))
}

/// `file` (`id`) and the shaders it imports, and what those import: what
/// [`check_effect_shader`] reads of it, each with its [`source_hash`].
fn shaders_read(id: AssetId<Shader>, file: &Shader, shaders: &Assets<Shader>) -> HashMap<AssetId<Shader>, u64> {
    let modules: HashMap<&ShaderImport, AssetId<Shader>> = shaders.iter().map(|(id, s)| (s.import_path(), id)).collect();
    let mut read = HashMap::new();
    if let Some(hash) = source_hash(Some(file)) {
        read.insert(id, hash);
    }
    let mut imports: Vec<&ShaderImport> = file.imports().collect();
    while let Some(import) = imports.pop() {
        let Some(&id) = modules.get(import) else { continue };
        let Some(shader) = shaders.get(id).filter(|_| !read.contains_key(&id)) else { continue };
        read.extend(source_hash(Some(shader)).map(|hash| (id, hash)));
        imports.extend(shader.imports());
    }
    read
}

/// What a shader is, as far as checking it goes: its source, its module's
/// name and its definitions. `None` for none.
fn source_hash(shader: Option<&Shader>) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let shader = shader?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    shader.source.as_str().hash(&mut hasher);
    format!("{:?} {:?}", shader.import_path(), shader.shader_defs).hash(&mut hasher);
    Some(hasher.finish())
}

/// Adds the module `import` names, after those it imports itself. `None`: a
/// file imported by path isn't loaded yet (it will be: wait).
fn add_import(
    composer: &mut naga_oil::compose::Composer,
    modules: &HashMap<&ShaderImport, &Shader>,
    import: &ShaderImport,
) -> Result<(), Option<String>> {
    if composer.contains_module(&import.module_name()) {
        return Ok(());
    }
    let Some(shader) = modules.get(import) else {
        return match import {
            ShaderImport::AssetPath(_) => Err(None),
            ShaderImport::Custom(name) => Err(Some(format!("#import {name}: there's no such shader module"))),
        };
    };
    for inner in shader.imports() {
        add_import(composer, modules, inner)?;
    }
    composer
        .add_composable_module(naga_oil::compose::ComposableModuleDescriptor::from(*shader))
        .map(|_| ())
        .map_err(|e| Some(format!("in #import {}: {}", import.module_name(), short_error(&e.emit_to_string(composer)))))
}

/// The `fragment` entry point, its inputs and its colour, as the full-screen
/// vertex shader and the picture it draws on need them.
fn check_entry_point(module: &naga::Module) -> Result<(), String> {
    use naga::{Binding, ShaderStage, TypeInner};
    let Some(entry) = module.entry_points.iter().find(|e| e.name == "fragment" && e.stage == ShaderStage::Fragment) else {
        return Err("there's no @fragment fn fragment".into());
    };
    let is = |ty: naga::Handle<naga::Type>, size: naga::VectorSize| {
        matches!(module.types[ty].inner, TypeInner::Vector { size: s, scalar } if s == size && scalar == naga::Scalar::F32)
    };
    // Each value with a binding, inside a struct or not.
    let bound = |ty: naga::Handle<naga::Type>, binding: Option<&Binding>| -> Vec<(naga::Handle<naga::Type>, Binding)> {
        match (binding, &module.types[ty].inner) {
            (Some(b), _) => vec![(ty, b.clone())],
            (None, TypeInner::Struct { members, .. }) => {
                members.iter().filter_map(|m| m.binding.clone().map(|b| (m.ty, b))).collect()
            }
            _ => Vec::new(),
        }
    };
    let inputs = entry.function.arguments.iter().flat_map(|a| bound(a.ty, a.binding.as_ref()));
    for (ty, binding) in inputs {
        if let Binding::Location { location, .. } = binding {
            if location != 0 || !is(ty, naga::VectorSize::Bi) {
                return Err(format!(
                    "fragment reads @location({location}); only @location(0), the uv (vec2<f32>), comes from the \
                     full-screen vertex shader (FullscreenVertexOutput)"
                ));
            }
        }
    }
    let outputs = entry.function.result.iter().flat_map(|r| bound(r.ty, r.binding.as_ref()));
    let colour = outputs.into_iter().find(|(_, b)| matches!(b, Binding::Location { location: 0, .. }));
    match colour {
        Some((ty, _)) if is(ty, naga::VectorSize::Quad) => Ok(()),
        Some(_) => Err("fragment's colour at @location(0) must be a vec4<f32>".into()),
        None => Err("fragment gives no colour at @location(0)".into()),
    }
}

/// Only what the engine binds, as it binds it.
fn check_bindings(module: &naga::Module, settings: &EffectSettings) -> Result<(), String> {
    use naga::{AddressSpace, ImageClass, ImageDimension, ScalarKind, TypeInner};
    for (_, global) in module.global_variables.iter() {
        let name = global.name.as_deref().unwrap_or("a variable");
        if global.space == AddressSpace::PushConstant {
            return Err(format!("{name}: var<push_constant> isn't given to screen effects (put it in Settings)"));
        }
        let Some(at) = &global.binding else { continue };
        let inner = &module.types[global.ty].inner;
        let uniform_size = || (global.space == AddressSpace::Uniform).then(|| inner.size(module.to_ctx()));
        let fits = match (at.group, at.binding) {
            (0, 0) => matches!(
                inner,
                TypeInner::Image { dim: ImageDimension::D2, arrayed: false, class: ImageClass::Sampled { kind: ScalarKind::Float, multi: false } }
            ),
            (0, 1) => matches!(inner, TypeInner::Sampler { comparison: false }),
            (0, 2) => uniform_size().is_some_and(|size| size <= 16),
            (0, 3) => match uniform_size() {
                Some(size) if size > settings.size => {
                    return Err(format!("{name} at @binding(3) is {size} bytes, more than its struct Settings ({})", settings.size))
                }
                size => size.is_some(),
            },
            _ => false,
        };
        if !fits {
            return Err(format!(
                "{name} at @group({}) @binding({}) isn't what the engine gives there: @group(0) only, @binding(0) the \
                 picture (texture_2d<f32>), 1 its sampler, 2 screen_info, 3 var<uniform> Settings",
                at.group, at.binding
            ));
        }
    }
    Ok(())
}

/// A compiler's message on one line: what's wrong, where (its line) and its notes.
fn short_error(full: &str) -> String {
    // Colour codes out, if the message has them.
    let mut plain = String::with_capacity(full.len());
    let mut chars = full.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            plain.push(c);
        }
    }
    let mut lines = plain.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut message = lines.next().unwrap_or("it can't be compiled").trim_start_matches("error:").trim().to_owned();
    for line in lines {
        if let Some(place) = line.strip_prefix("┌─") {
            // "path:line:column"
            let mut parts = place.trim().rsplitn(3, ':');
            if let (Some(_), Some(line)) = (parts.next(), parts.next()) {
                message = format!("line {line}: {message}");
            }
        } else if let Some(note) = line.strip_prefix("= ").filter(|note| !message.contains(note)) {
            message = format!("{message} ({note})");
        }
    }
    message
}

// --- Shaders by file ---

/// Effects' shaders by file: loaded once, checked, and checked again when the
/// file changes (hot reload in the editor).
#[derive(Resource, Default)]
pub struct EffectShaders {
    shaders: HashMap<String, EffectShader>,
}

struct EffectShader {
    /// The file, as loaded (again when it changes).
    file: Handle<Shader>,
    /// What's drawn: the last version of the file that passed the check.
    drawn: Option<Handle<Shader>>,
    /// The drawn version's settings.
    settings: Option<EffectSettings>,
    /// Why the file as it is now isn't drawn.
    problem: Option<String>,
    /// Checked since it was loaded or last changed.
    checked: bool,
    /// The shaders its last check read (its file and what it imports, by
    /// name or path, and what those import), each with its source's hash
    /// ([`source_hash`]): loaded again as it was, it isn't checked again.
    reads: HashMap<AssetId<Shader>, u64>,
    /// How many times it was checked, for tests.
    checks: u32,
    /// A screen effect material's file, whose blocks `file` is made from
    /// ([`make_material_shaders`]).
    material: Option<Handle<MaterialAsset>>,
    /// Why a screen effect material can't be made into a shader now (it's of another kind,
    /// has no blocks or a mistake in them): said in place of a shader's problem.
    material_problem: Option<String>,
}

impl EffectShaders {
    /// The settings of `shader` as it's drawn, once a version of it passed
    /// the check (the last one that did while the file has a mistake).
    pub fn settings(&self, shader: &str) -> Option<&EffectSettings> {
        self.shaders.get(shader)?.settings.as_ref()
    }

    /// Why `shader`'s file as it is now isn't drawn, if it isn't: it can't be
    /// read or compiled, or doesn't fit (see [`check_effect_shader`]). The
    /// last version that worked is still drawn ([`Self::settings`] has it), or
    /// nothing if none did.
    pub fn problem(&self, shader: &str) -> Option<&str> {
        self.shaders.get(shader)?.problem.as_deref()
    }
}

fn load_effect_shaders(
    effects: Query<&ScreenEffects, Changed<ScreenEffects>>,
    volumes: Query<&LevelObject, Changed<LevelObject>>,
    server: Res<AssetServer>,
    assets: Res<Assets<Shader>>,
    mut shaders: ResMut<EffectShaders>,
) {
    // A Post Process Volume's too, also while no view is in it (for Details).
    let in_volumes = volumes.iter().flat_map(|object| match &object.0 {
        ObjectKind::PostProcessVolume(volume) => &volume.effects[..],
        _ => &[],
    });
    // An element of Post Process Materials with no shader chosen yet has none to load.
    for effect in effects.iter().flat_map(|e| &e.0).chain(in_volumes).filter(|e| !e.shader.trim().is_empty()) {
        if !shaders.shaders.contains_key(&effect.shader) {
            // A material's: a shader of its own, made from its blocks once they're read.
            let (file, material) = match is_material_file(&effect.shader) {
                true => (assets.reserve_handle(), Some(server.load(&effect.shader))),
                false => (server.load(&effect.shader), None),
            };
            let shader = EffectShader { file, drawn: None, settings: None, problem: None, checked: false, reads: HashMap::new(), checks: 0, material, material_problem: None };
            shaders.shaders.insert(effect.shader.clone(), shader);
        }
    }
}

/// Makes each screen effect material's shader from its blocks as it's read, and again as
/// it (or one of its parents or groups) changes: put in as its `file`, which is then
/// checked as a `.wgsl` file is ([`check_effect_shaders`]). One of another kind, with no
/// blocks or a mistake in them has a problem said instead, and the last that worked stays.
fn make_material_shaders(
    mut events: EventReader<AssetEvent<MaterialAsset>>,
    files_read: Option<Res<Assets<MaterialAsset>>>,
    files: Option<ResMut<MaterialFiles>>,
    server: Res<AssetServer>,
    mut assets: ResMut<Assets<Shader>>,
    mut shaders: ResMut<EffectShaders>,
    mut made: Local<HashMap<String, String>>,
) {
    let changed = events.read().count() > 0;
    let (Some(files_read), Some(mut files)) = (files_read, files) else { return };
    for (path, effect) in &mut shaders.shaders {
        let Some(material) = &effect.material else { continue };
        if !changed && made.contains_key(path) {
            continue;
        }
        let Some(file) = files_read.get(material) else {
            if matches!(server.get_load_state(material), Some(bevy::asset::LoadState::Failed(_))) {
                effect.material_problem = Some(format!("{path} can't be read"));
            }
            continue;
        };
        // (While a parent or group is read: wait for it.)
        let Some((resolved, _)) = files.resolve(file, path, &files_read, &server) else { continue };
        let material = resolved.material;
        let problem = match (material.kind, material.compiled_graph()) {
            (MaterialKind::ScreenEffect, Some(compiled)) if compiled.is_usable() => {
                let source = compiled.screen_effect_source();
                if made.get(path) != Some(&source) {
                    assets.insert(effect.file.id(), Shader::from_wgsl(source.clone(), format!("{path} (its blocks)")));
                    made.insert(path.clone(), source);
                }
                None
            }
            (MaterialKind::ScreenEffect, Some(compiled)) => {
                let first = compiled.trouble.iter().chain(compiled.mistakes.values().flatten()).next().cloned().unwrap_or_default();
                Some(format!("its blocks have a mistake ({first})"))
            }
            (MaterialKind::ScreenEffect, None) => Some("it has no blocks: it's made from them (Use Blocks in the Material tab)".to_owned()),
            (kind, _) => Some(format!("it's a {} material, not a screen effect's", kind.name().to_lowercase())),
        };
        made.entry(path.clone()).or_default();
        if problem.is_none() && effect.material_problem.is_some() {
            // Fixed: checked again, even as it was.
            effect.checked = false;
        }
        effect.material_problem = problem;
    }
}

/// Checks each effect's shader file once it's loaded, and again when a shader
/// it reads changes (its file, or one it imports); one that didn't pass, when
/// any shader is loaded or changes (what it lacked may have come). One that
/// passes becomes what's drawn; the renderer compiles it again only when its
/// source is new. Bevy's own shaders, loaded in the first frames, don't make
/// those that passed be checked again (each check compiles the shader).
pub(super) fn check_effect_shaders(
    mut events: EventReader<AssetEvent<Shader>>,
    mut assets: ResMut<Assets<Shader>>,
    mut shaders: ResMut<EffectShaders>,
) {
    let ours: HashSet<AssetId<Shader>> = shaders.shaders.values().filter_map(|s| s.drawn.as_ref().map(Handle::id)).collect();
    let changed: HashSet<AssetId<Shader>> = events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => {
                (!ours.contains(id)).then_some(*id)
            }
            _ => None,
        })
        .collect();
    for (path, effect) in &mut shaders.shaders {
        let passed = effect.problem.is_none() && effect.settings.is_some();
        let again = if passed {
            let read_changed = |(id, was): (&AssetId<Shader>, &u64)| changed.contains(id) && source_hash(assets.get(*id)) != Some(*was);
            effect.reads.iter().any(read_changed)
        } else {
            !changed.is_empty()
        };
        if let Some(problem) = &effect.material_problem {
            if effect.problem.as_ref() != Some(problem) {
                let kept = if effect.drawn.is_some() { "the last version that worked is drawn" } else { "it isn't drawn" };
                warn!("Screen effect {path}: {problem}; {kept}");
                effect.problem = Some(problem.clone());
            }
            continue;
        }
        if effect.checked && !again {
            continue;
        }
        let Some(file) = assets.get(&effect.file).cloned() else { continue };
        effect.checks += 1;
        match check_effect_shader(&file, &assets) {
            // Waits for a file it imports.
            Ok(None) => continue,
            Ok(Some(settings)) => {
                effect.reads = shaders_read(effect.file.id(), &file, &assets);
                match &effect.drawn {
                    None => effect.drawn = Some(assets.add(file)),
                    Some(drawn) => {
                        if assets.get(drawn).is_none_or(|d| d.source.as_str() != file.source.as_str()) {
                            assets.insert(drawn.id(), file);
                            info!("Screen effect {path} changed: compiled again");
                        }
                    }
                }
                effect.settings = Some(settings);
                effect.problem = None;
            }
            Err(problem) => {
                if effect.problem.as_ref() != Some(&problem) {
                    let kept = if effect.drawn.is_some() { "the last version that worked is drawn" } else { "it isn't drawn" };
                    warn!("Screen effect {path}: {problem}; {kept}");
                }
                effect.problem = Some(problem);
            }
        }
        effect.checked = true;
    }
}

// --- Drawing ---

/// On a view in the render world: its effects this frame.
#[derive(Component)]
struct ExtractedScreenEffects {
    time: f32,
    delta: f32,
    effects: Vec<ExtractedEffect>,
}

struct ExtractedEffect {
    shader: Handle<Shader>,
    weight: f32,
    settings: Vec<u8>,
}

fn extract_screen_effects(
    mut commands: Commands,
    cameras: Extract<Query<(RenderEntity, Option<&FinalScreenEffects>), With<Camera>>>,
    shaders: Extract<Res<EffectShaders>>,
    time: Extract<Res<Time>>,
) {
    for (view, effects) in &cameras {
        let effects: Vec<ExtractedEffect> = effects
            .into_iter()
            .flat_map(|e| &e.0)
            .filter(|e| e.weight > 0.0)
            .filter_map(|e| {
                let shader = shaders.shaders.get(&e.shader)?;
                let (drawn, settings) = (shader.drawn.as_ref()?, shader.settings.as_ref()?);
                Some(ExtractedEffect { shader: drawn.clone(), weight: e.weight, settings: settings.pack(e) })
            })
            .collect();
        let Ok(mut view) = commands.get_entity(view) else { continue };
        if effects.is_empty() {
            view.remove::<(ExtractedScreenEffects, PreparedScreenEffects)>();
        } else {
            view.insert(ExtractedScreenEffects { time: time.elapsed_secs_wrapped(), delta: time.delta_secs(), effects });
        }
    }
}

/// An effect ready to draw.
struct PreparedEffect {
    pipeline: CachedRenderPipelineId,
    /// Drawn first, when the weight is below 1.
    copy: Option<CachedRenderPipelineId>,
    weight: f32,
    info: Buffer,
    settings: Buffer,
}

#[derive(Component)]
struct PreparedScreenEffects(Vec<PreparedEffect>);

fn prepare_screen_effects(
    mut commands: Commands,
    views: Query<(Entity, &ViewTarget, &ExtractedScreenEffects)>,
    pipeline: Res<ScreenEffectPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<ScreenEffectPipeline>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
) {
    for (view, target, extracted) in &views {
        let format = target.main_texture_format();
        let size = target.main_texture().size();
        let numbers = [size.width as f32, size.height as f32, extracted.time, extracted.delta];
        let info = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("screen_effect_info"),
            contents: &numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>(),
            usage: BufferUsages::UNIFORM,
        });
        let prepared = extracted
            .effects
            .iter()
            .map(|effect| {
                let blend = effect.weight < 1.0;
                let key = EffectKey { shader: effect.shader.clone(), format, blend };
                let copy = blend.then(|| {
                    let key = EffectKey { shader: COPY_SHADER, format, blend: false };
                    pipelines.specialize(&cache, &pipeline, key)
                });
                PreparedEffect {
                    pipeline: pipelines.specialize(&cache, &pipeline, key),
                    copy,
                    weight: effect.weight,
                    info: info.clone(),
                    settings: device.create_buffer_with_data(&BufferInitDescriptor {
                        label: Some("screen_effect_settings"),
                        contents: &effect.settings,
                        usage: BufferUsages::UNIFORM,
                    }),
                }
            })
            .collect();
        commands.entity(view).insert(PreparedScreenEffects(prepared));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
pub(super) struct ScreenEffectLabel;

#[derive(Default)]
struct ScreenEffectNode;

impl ViewNode for ScreenEffectNode {
    type ViewQuery = (&'static ViewTarget, &'static PreparedScreenEffects);

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (target, prepared): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let pipeline = world.resource::<ScreenEffectPipeline>();
        let cache = world.resource::<PipelineCache>();
        for effect in &prepared.0 {
            // One that isn't ready (or didn't compile) is left out this frame.
            let Some(draw) = cache.get_render_pipeline(effect.pipeline) else { continue };
            let copy = match effect.copy {
                Some(id) => match cache.get_render_pipeline(id) {
                    Some(copy) => Some(copy),
                    None => continue,
                },
                None => None,
            };
            let post = target.post_process_write();
            let bind_group = render_context.render_device().create_bind_group(
                "screen_effect_bind_group",
                &pipeline.layout,
                &BindGroupEntries::sequential((
                    post.source,
                    &pipeline.sampler,
                    effect.info.as_entire_binding(),
                    effect.settings.as_entire_binding(),
                )),
            );
            let mut pass = render_context.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("screen_effect_pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &bind_group, &[]);
            if let Some(copy) = copy {
                pass.set_render_pipeline(copy);
                pass.draw(0..3, 0..1);
                pass.set_blend_constant(LinearRgba::gray(effect.weight));
            }
            pass.set_render_pipeline(draw);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }
}

/// Which pipeline an effect needs.
#[derive(Clone, PartialEq, Eq, Hash)]
struct EffectKey {
    shader: Handle<Shader>,
    format: TextureFormat,
    /// Mixed over what's drawn by the weight (the blend constant).
    blend: bool,
}

#[derive(Resource)]
struct ScreenEffectPipeline {
    layout: BindGroupLayout,
    sampler: Sampler,
}

impl FromWorld for ScreenEffectPipeline {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let layout = device.create_bind_group_layout(
            "screen_effect_bind_group_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                    uniform_buffer_sized(false, None),
                    uniform_buffer_sized(false, None),
                ),
            ),
        );
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        });
        Self { layout, sampler }
    }
}

impl SpecializedRenderPipeline for ScreenEffectPipeline {
    type Key = EffectKey;

    fn specialize(&self, key: EffectKey) -> RenderPipelineDescriptor {
        let mix = BlendComponent {
            src_factor: BlendFactor::Constant,
            dst_factor: BlendFactor::OneMinusConstant,
            operation: BlendOperation::Add,
        };
        RenderPipelineDescriptor {
            label: Some("screen_effect_pipeline".into()),
            layout: vec![self.layout.clone()],
            vertex: fullscreen_shader_vertex_state(),
            fragment: Some(FragmentState {
                shader: key.shader,
                shader_defs: vec![],
                entry_point: "fragment".into(),
                targets: vec![Some(ColorTargetState {
                    format: key.format,
                    blend: key.blend.then_some(BlendState { color: mix, alpha: mix }),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            push_constant_ranges: vec![],
            zero_initialize_workgroup_memory: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADER: &str = "
        #import nos::screen_effect::screen_colour
        // struct Settings in a comment before isn't it: it has no braces next.
        struct Other { a: f32 }
        struct Settings {
            /// Snow.
            /// Over the whole picture.
            noise: f32, // = 0.25 grain
            tint: vec3<f32>, // = 1, 0.5, 0
            wobble: f32,
            amount: f32, edge: vec2f, // = 0.5
        }
        @group(0) @binding(3) var<uniform> settings: Settings;
    ";

    #[test]
    fn settings_are_read_from_the_shader() {
        let read = read_settings(SHADER).unwrap();
        let names: Vec<_> = read.settings.iter().map(|s| (s.name.as_str(), s.numbers, s.offset)).collect();
        // As WGSL lays out a uniform: a vec3 starts on 16 bytes, a vec2 on 8.
        assert_eq!(names, [("noise", 1, 0), ("tint", 3, 16), ("wobble", 1, 28), ("amount", 1, 32), ("edge", 2, 40)]);
        assert_eq!(read.size, 48, "rounded up to 16");
        let noise = read.get("noise").unwrap();
        assert_eq!(noise.default, [0.25, 0.0, 0.0, 0.0]);
        assert_eq!(noise.tooltip, "Snow. Over the whole picture.");
        assert_eq!(read.get("tint").unwrap().default, [1.0, 0.5, 0.0, 0.0]);
        assert_eq!(read.get("wobble").unwrap().default, [0.0; 4], "none given");
        assert_eq!(read.get("wobble").unwrap().tooltip, "", "a comment is for one field");
        assert_eq!(read.get("edge").unwrap().default[0], 0.5, "the line's default is its last field's");

        let none = read_settings("@fragment fn fragment() {}").unwrap();
        assert!(none.settings.is_empty() && none.size == 16, "no Settings, still 16 bytes to bind");
        let one = read_settings("struct Settings { a: f32 }").unwrap();
        assert_eq!(one.size, 16);

        assert!(read_settings("struct Settings { a: i32, }").unwrap_err().contains("isn't f32"));
        assert!(read_settings("struct Settings { @align(16) a: f32, }").is_err());
        assert!(read_settings("struct Settings { a: f32, a: f32 }").unwrap_err().contains("twice"));
        assert!(read_settings("struct Settings {\n a: f32, // = lots\n}").unwrap_err().contains("isn't a number"));
        assert!(!read.get("tint").unwrap().colour, "a vector unless marked");
    }

    #[test]
    fn colours_are_marked_in_the_shader() {
        let read = read_settings(
            "struct Settings {
                edge: vec3<f32>, // colour = 1, 0.5, 0
                glow: vec4f, // color
                fog: vec3<f32>, // colour of the fog, not a mark
                spot: vec4<f32>, // colour=0.2, 0.2, 0.2, 1
            }",
        )
        .unwrap();
        let marked: Vec<_> = read.settings.iter().map(|s| (s.name.as_str(), s.colour, s.default)).collect();
        assert_eq!(
            marked,
            [
                ("edge", true, [1.0, 0.5, 0.0, 0.0]),
                ("glow", true, [0.0; 4]),
                ("fog", false, [0.0; 4]),
                ("spot", true, [0.2, 0.2, 0.2, 1.0]),
            ]
        );
        let wrong = read_settings("struct Settings { a: vec2<f32>, // colour\n}").unwrap_err();
        assert!(wrong.contains("vec3<f32> or vec4<f32>"), "{wrong}");
        assert!(read_settings("struct Settings { a: f32, // colour = 1\n}").is_err());
    }

    #[test]
    fn values_are_packed_where_the_shader_reads_them() {
        let read = read_settings(SHADER).unwrap();
        let values = vec![("wobble".into(), 2.0), ("tint".into(), 9.0), ("nothing".into(), 1.0)];
        let mut effect = ScreenEffect { values, ..default() };
        let bytes = read.pack(&effect);
        let at = |bytes: &[u8], offset: usize| f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        assert_eq!(bytes.len(), 48);
        assert_eq!(at(&bytes, 0), 0.25, "a default");
        assert_eq!((at(&bytes, 16), at(&bytes, 20), at(&bytes, 24)), (1.0, 0.5, 0.0), "a vector keeps its default");
        assert_eq!(at(&bytes, 28), 2.0, "set from code");
        assert_eq!((at(&bytes, 40), at(&bytes, 44)), (0.5, 0.0));

        effect.set_vector("edge", [0.1, 0.2, 7.0, 7.0]);
        effect.set_vector("noise", [5.0; 4]);
        let bytes = read.pack(&effect);
        assert_eq!((at(&bytes, 40), at(&bytes, 44)), (0.1, 0.2), "a vec2's two numbers");
        assert_eq!(at(&bytes, 0), 0.25, "one number isn't set as a vector");

        // A colour: as a picker shows it, the shader gets it as linear light.
        let colours = read_settings("struct Settings {\n a: f32,\n tint: vec4<f32>, // colour = 0.5, 1, 0, 0.5\n}").unwrap();
        let bytes = colours.pack(&ScreenEffect::default());
        assert!((at(&bytes, 16) - 0.214).abs() < 1e-3, "sRGB 0.5 is about 0.214 linear: {}", at(&bytes, 16));
        assert_eq!((at(&bytes, 20), at(&bytes, 24), at(&bytes, 28)), (1.0, 0.0, 0.5), "alpha as it is");
    }

    #[test]
    fn effects_are_added_once_and_taken_off() {
        let mut effects = ScreenEffects::default();
        effects.add_or_update("a.wgsl", 1.0);
        effects.add_or_update("b.wgsl", 3.0);
        effects.add_or_update("a.wgsl", 0.5);
        let order: Vec<_> = effects.0.iter().map(|e| (e.shader.as_str(), e.weight)).collect();
        assert_eq!(order, [("a.wgsl", 0.5), ("b.wgsl", 1.0)], "kept in place, weights 0 to 1");
        effects.add_or_update("c.wgsl", f32::NAN);
        assert_eq!(effects.get("c.wgsl").unwrap().weight, 0.0);
        let a = effects.get_mut("a.wgsl").unwrap();
        a.set_value("noise", 0.1);
        a.set_value("noise", 0.2);
        assert_eq!(a.values, [("noise".to_owned(), 0.2)]);
        assert!(effects.remove("a.wgsl"));
        assert!(!effects.remove("a.wgsl"));
        assert_eq!(effects.0.len(), 2);
    }

    #[test]
    fn effects_shaders_are_checked_once_loaded_and_again_when_changed() {
        let mut app = crate::testing::screen_effect_app();
        let camera = app.world_mut().spawn(Camera3d::default()).id();
        assert!(add_effect(app.world_mut(), camera, "Shaders/Test.wgsl", 1.0));
        app.update();
        let file = app.world().resource::<EffectShaders>().shaders["Shaders/Test.wgsl"].file.clone();
        assert!(app.world().resource::<EffectShaders>().settings("Shaders/Test.wgsl").is_none(), "not loaded yet");
        // Set before it's loaded: kept.
        assert!(set_effect_value(app.world_mut(), camera, "Shaders/Test.wgsl", "noise", 0.7));

        // Loaded (here put in by hand: there's no file). Its event is sent at
        // the end of the frame, and read on the next.
        let first = effect_source("noise: f32, // = 0.3\n speed: f32, // = 2", "return screen_colour(in.uv) * settings.noise;");
        load(&mut app, &file, &first);
        assert_eq!(names(&app).unwrap(), ["noise", "speed"]);
        assert_eq!(drawn_source(&app).as_deref(), Some(first.as_str()), "drawn as it is");
        assert_eq!(effect_value(app.world(), camera, "Shaders/Test.wgsl", "noise"), 0.7, "as set");
        assert_eq!(effect_value(app.world(), camera, "Shaders/Test.wgsl", "speed"), 2.0, "the shader's default");
        assert!(!set_effect_value(app.world_mut(), camera, "Shaders/Test.wgsl", "nothing", 1.0), "not one of its settings");
        assert!(!set_effect_vector(app.world_mut(), camera, "Shaders/Test.wgsl", "noise", Vec4::ONE), "one number, not a vector");
        assert_eq!(effect_vector(app.world(), camera, "Shaders/Test.wgsl", "noise"), Vec4::ZERO);

        // The file changed (hot reload): compiled again, its new settings read.
        let second = effect_source(
            "grain: f32,\n centre: vec2<f32>, // = 0.5, 0.5\n tint: vec3<f32>, // colour = 1, 1, 1",
            "return screen_colour(in.uv) + settings.grain;",
        );
        load(&mut app, &file, &second);
        assert_eq!(names(&app).unwrap(), ["grain", "centre", "tint"]);
        assert_eq!(effect_vector(app.world(), camera, "Shaders/Test.wgsl", "centre"), Vec4::new(0.5, 0.5, 0.0, 0.0), "its default");
        assert!(set_effect_vector(app.world_mut(), camera, "Shaders/Test.wgsl", "centre", Vec4::new(0.2, 0.8, 3.0, 4.0)));
        assert_eq!(effect_vector(app.world(), camera, "Shaders/Test.wgsl", "centre"), Vec4::new(0.2, 0.8, 0.0, 0.0), "a vec2 keeps two");
        assert!(set_effect_vector(app.world_mut(), camera, "Shaders/Test.wgsl", "tint", Vec4::new(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(effect_vector(app.world(), camera, "Shaders/Test.wgsl", "tint"), Vec4::new(1.0, 0.0, 0.0, 0.0), "as set, a vec3");
        assert!(!set_effect_vector(app.world_mut(), camera, "Shaders/Test.wgsl", "grain", Vec4::ONE));
        assert_eq!(effect_value(app.world(), camera, "Shaders/Test.wgsl", "centre"), 0.0, "not one number");
        assert_eq!(drawn_source(&app).as_deref(), Some(second.as_str()));

        // Saved with a mistake: what's wrong is said, the last one that worked stays.
        let broken = effect_source("grain: f32,", "return screen_colour(in.uv) + settings.grain\n}\n");
        load(&mut app, &file, &broken);
        let problem = app.world().resource::<EffectShaders>().problem("Shaders/Test.wgsl").map(str::to_owned);
        assert!(problem.as_deref().is_some_and(|p| p.starts_with("line 1")), "{problem:?}");
        assert_eq!(names(&app).unwrap(), ["grain", "centre", "tint"], "the drawn one's settings");
        assert_eq!(drawn_source(&app).as_deref(), Some(second.as_str()));

        // Fixed. Loaded again as it is: not checked again. A shader it
        // imports changed: checked again, not compiled again when it's the
        // same. Another shader loaded: not checked again (Bevy's own, loaded in
        // the first frames, would each time).
        load(&mut app, &file, &second);
        assert_eq!(app.world().resource::<EffectShaders>().problem("Shaders/Test.wgsl"), None, "fixed");
        let checks = |app: &App| app.world().resource::<EffectShaders>().shaders["Shaders/Test.wgsl"].checks;
        let before = checks(&app);
        load(&mut app, &file, &second);
        assert_eq!(checks(&app), before, "the same file again");
        app.world_mut().resource_mut::<Events<AssetEvent<Shader>>>().clear();
        let mut module = app.world().resource::<Assets<Shader>>().get(&IMPORT_SHADER).unwrap().clone();
        module.source = Source::Wgsl(format!("{}\n// changed\n", module.source.as_str()).into());
        app.world_mut().resource_mut::<Assets<Shader>>().insert(IMPORT_SHADER.id(), module);
        let drawn = app.world().resource::<EffectShaders>().shaders["Shaders/Test.wgsl"].drawn.as_ref().unwrap().id();
        let mut reader = app.world_mut().resource_mut::<Events<AssetEvent<Shader>>>().get_cursor();
        for _ in 0..3 {
            app.update();
            let events = app.world().resource::<Events<AssetEvent<Shader>>>();
            let again = reader.read(events).any(|e| *e == AssetEvent::Modified { id: drawn });
            assert!(!again, "the renderer isn't given the same shader again");
        }
        assert_eq!(checks(&app), before + 1, "what it imports changed");
        app.world_mut().resource_mut::<Assets<Shader>>().add(Shader::from_wgsl("", "Other.wgsl"));
        (0..3).for_each(|_| app.update());
        assert_eq!(checks(&app), before + 1, "a shader it doesn't read");
        // With a mistake, any shader that comes may be what it lacks.
        load(&mut app, &file, &broken);
        let before = checks(&app);
        app.world_mut().resource_mut::<Assets<Shader>>().add(Shader::from_wgsl("", "Another.wgsl"));
        (0..3).for_each(|_| app.update());
        assert_eq!(checks(&app), before + 1, "checked again");
    }

    /// A screen effect's source as a game writes one: `settings` are the
    /// fields of its `Settings`, `body` its fragment's.
    fn effect_source(settings: &str, body: &str) -> String {
        format!(
            "#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput\n\
             #import nos::screen_effect::screen_colour\n\
             struct Settings {{\n {settings}\n}}\n\
             @group(0) @binding(3) var<uniform> settings: Settings;\n\
             @fragment\n\
             fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {{\n {body}\n}}\n"
        )
    }

    /// `source` loaded as `file` (a change if it was loaded), then read.
    fn load(app: &mut App, file: &Handle<Shader>, source: &str) {
        let shader = Shader::from_wgsl(source.to_owned(), "Shaders/Test.wgsl");
        app.world_mut().resource_mut::<Assets<Shader>>().insert(file.id(), shader);
        app.update();
        app.update();
    }

    fn names(app: &App) -> Option<Vec<String>> {
        let shaders = app.world().resource::<EffectShaders>();
        shaders.settings("Shaders/Test.wgsl").map(|s| s.settings.iter().map(|s| s.name.clone()).collect())
    }

    /// What the renderer is given to draw for Shaders/Test.wgsl.
    fn drawn_source(app: &App) -> Option<String> {
        let drawn = app.world().resource::<EffectShaders>().shaders["Shaders/Test.wgsl"].drawn.clone()?;
        Some(app.world().resource::<Assets<Shader>>().get(&drawn)?.source.as_str().to_owned())
    }

    #[test]
    fn a_shader_is_checked_as_the_renderer_will_compile_it() {
        let app = crate::testing::screen_effect_app();
        let check = |source: &str| {
            let shader = Shader::from_wgsl(source.to_owned(), "Shaders/Test.wgsl");
            check_effect_shader(&shader, app.world().resource::<Assets<Shader>>())
        };
        let colour = "return screen_colour(in.uv) * settings.amount;";
        let good = check(&effect_source("amount: f32, // = 0.5", colour)).unwrap().expect("ready");
        assert_eq!(good.get("amount").unwrap().default[0], 0.5);
        let problem = |source: &str| check(source).expect_err(source);

        // Settings that can't be read, or a mistake, with its line.
        assert!(problem(&effect_source("amount: i32,", colour)).contains("isn't f32"));
        let typo = problem(&effect_source("amount: f32,", "return screen_colour(in.uv) * settings.amout;"));
        assert!(typo.starts_with("line 9: ") && typo.contains("amout"), "{typo}");
        assert!(problem("struct Settings { a: f32 }").contains("no @fragment fn fragment"));
        let renamed = effect_source("amount: f32,", colour).replace("fn fragment", "fn main");
        assert!(problem(&renamed).contains("no @fragment fn fragment"));

        // What the full-screen vertex shader gives and the picture takes.
        let reads = effect_source("amount: f32,", colour).replace("in: FullscreenVertexOutput", "@location(1) x: vec2<f32>, in: FullscreenVertexOutput");
        assert!(problem(&reads).contains("@location(1)"));
        let vec3 = effect_source("amount: f32,", "return screen_colour(in.uv).rgb;").replace("-> @location(0) vec4<f32>", "-> @location(0) vec3<f32>");
        assert!(problem(&vec3).contains("vec4<f32>"));

        // Only what the engine binds.
        let extra = format!("@group(0) @binding(4) var other: texture_2d<f32>;\n{}", effect_source("amount: f32,", "return textureLoad(other, vec2(0), 0) * settings.amount;"));
        assert!(problem(&extra).contains("@binding(4)"));
        let group = effect_source("amount: f32,", colour).replace("@group(0) @binding(3)", "@group(1) @binding(3)");
        assert!(problem(&group).contains("@group(1)"));
        let big = effect_source("amount: f32,", "return screen_colour(in.uv) * big[3].x;")
            .replace("@group(0) @binding(3) var<uniform> settings: Settings;", "@group(0) @binding(3) var<uniform> big: array<vec4<f32>, 4>;");
        assert!(problem(&big).contains("64 bytes, more than its struct Settings (16)"), "{}", problem(&big));
        let push = format!("var<push_constant> extra: vec4<f32>;\n{}", effect_source("amount: f32,", "return screen_colour(in.uv) * extra;"));
        assert!(problem(&push).contains("push_constant"), "{}", problem(&push));

        // Imports (those used): one that doesn't exist; a file not loaded yet is waited for.
        let unknown = format!("#import my_game::tools::blur\n{}", effect_source("amount: f32,", "return blur(screen_colour(in.uv));"));
        assert!(problem(&unknown).contains("my_game::tools"), "{}", problem(&unknown));
        let by_path = format!("#import \"Shaders/common.wgsl\"::blur\n{}", effect_source("amount: f32,", "return blur(screen_colour(in.uv));"));
        assert_eq!(check(&by_path), Ok(None));
    }

    #[test]
    fn effects_importing_the_engines_old_module_name_still_compile() {
        let app = crate::testing::screen_effect_app();
        let source = effect_source("amount: f32,", "return screen_colour(in.uv) * settings.amount;");
        let old = Shader::from_wgsl(source.replace("nos::screen_effect", "ps2::screen_effect"), "Shaders/Old.wgsl");
        let settings = check_effect_shader(&old, app.world().resource::<Assets<Shader>>());
        assert!(settings.as_ref().is_ok_and(|s| s.as_ref().is_some_and(|s| s.get("amount").is_some())), "{settings:?}");
    }

    #[test]
    fn short_errors_keep_the_line_and_notes() {
        let full = "\u{1b}[1;31merror\u{1b}[0m: expected ';', found '}'\n  ┌─ Shaders/Test.wgsl:12:5\n   │\n12 │     return c\n   │             ^ expected ';'\n   │\n   = Function [1] 'fragment' is invalid\n";
        assert_eq!(short_error(full), "line 12: expected ';', found '}' (Function [1] 'fragment' is invalid)");
        assert_eq!(short_error(""), "it can't be compiled");
        let same = "error: expected `;`, found \"}\"\n  ┌─ a.wgsl:19:1\n   = expected `;`, found \"}\"\n";
        assert_eq!(short_error(same), "line 19: expected `;`, found \"}\"", "a note that says it again is left out");
    }

    #[test]
    fn an_effect_is_saved_with_only_what_is_set() {
        let new = ScreenEffect::default();
        assert_eq!((new.shader.as_str(), new.weight), ("", 1.0), "a new element: no shader, full weight");
        let mut tape = ScreenEffect { shader: "Shaders/Tape.wgsl".into(), weight: 0.5, ..default() };
        assert_eq!(ron::to_string(&tape).unwrap(), r#"(shader:"Shaders/Tape.wgsl",weight:0.5)"#);
        tape.set_value("noise", 0.2);
        tape.set_value("colour", 0.0);
        tape.reset_value("colour");
        let saved = ron::to_string(&tape).unwrap();
        assert_eq!(saved, r#"(shader:"Shaders/Tape.wgsl",weight:0.5,values:[("noise",0.2)])"#);
        assert_eq!(ron::from_str::<ScreenEffect>(&saved).unwrap(), tape);
        tape.set_vector("tint", [1.0, 0.5, 0.0, 0.0]);
        tape.set_vector("centre", [0.0; 4]);
        tape.reset_vector("centre");
        let saved = ron::to_string(&tape).unwrap();
        assert_eq!(saved, r#"(shader:"Shaders/Tape.wgsl",weight:0.5,values:[("noise",0.2)],vectors:[("tint",(1.0,0.5,0.0,0.0))])"#);
        assert_eq!(ron::from_str::<ScreenEffect>(&saved).unwrap(), tape);
        tape.clear_settings();
        assert!(tape.values.is_empty() && tape.vectors.is_empty());
        let short: ScreenEffect = ron::from_str(r#"(shader: "Shaders/Tape.wgsl")"#).unwrap();
        assert_eq!(short.weight, 1.0, "what isn't written is the default");
    }

    #[test]
    fn a_shader_not_chosen_is_not_loaded_and_one_that_cant_be_read_says_why() {
        let mut app = crate::testing::screen_effect_app();
        let effects = ScreenEffects(vec![ScreenEffect::default(), ScreenEffect { shader: "Shaders/Test.wgsl".into(), ..default() }]);
        app.world_mut().spawn((Camera3d::default(), effects));
        app.update();
        let loaded: Vec<String> = app.world().resource::<EffectShaders>().shaders.keys().cloned().collect();
        assert_eq!(loaded, ["Shaders/Test.wgsl"], "an element without a shader loads nothing");
        assert_eq!(app.world().resource::<EffectShaders>().problem("Shaders/Test.wgsl"), None, "not loaded yet");
        let file = app.world().resource::<EffectShaders>().shaders["Shaders/Test.wgsl"].file.clone();
        load(&mut app, &file, "struct Settings { a: i32 }");
        let shaders = app.world().resource::<EffectShaders>();
        assert!(shaders.problem("Shaders/Test.wgsl").unwrap().contains("isn't f32"));
        assert!(shaders.settings("Shaders/Test.wgsl").is_none(), "none worked: nothing drawn");
        assert_eq!(drawn_source(&app), None);
    }

    #[test]
    fn a_screen_effect_material_is_drawn_from_its_blocks_with_its_parameters_as_settings() {
        use crate::material::graph::{BlockKind, MaterialGraph};
        let mut app = crate::testing::screen_effect_app();
        crate::material::build(&mut app);
        let path = "Materials/Grey.material.ron";
        let camera = app.world_mut().spawn(Camera3d::default()).id();
        assert!(add_effect(app.world_mut(), camera, path, 1.0));
        app.update();
        let handle = app.world().resource::<EffectShaders>().shaders[path].material.clone().expect("a material's file read");
        // The picture so far, mixed to a colour by a parameter.
        let mut blocks = MaterialGraph::new_of(MaterialKind::ScreenEffect);
        let screen = blocks.blocks.iter().find(|b| b.kind == BlockKind::ScreenColour).unwrap().id;
        let grey = blocks.add(BlockKind::Colour { value: [0.5, 0.5, 0.5, 1.0] }, [0.0; 2]);
        let amount = blocks.add(BlockKind::Number { value: 1.0 }, [0.0; 2]);
        blocks.block_mut(amount).unwrap().parameter = Some("Grey Amount".into());
        let mix = blocks.add(BlockKind::Mix, [0.0; 2]);
        (blocks.join(screen, 0, mix, 0), blocks.join(grey, 0, mix, 1), blocks.join(amount, 0, mix, 2), blocks.join(mix, 0, 0, 0));
        let material = MaterialAsset { kind: MaterialKind::ScreenEffect, graph: Some(blocks), ..default() };
        let put = |app: &mut App, material: &MaterialAsset| {
            app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(handle.id(), material.clone());
            (0..3).for_each(|_| app.update());
        };
        put(&mut app, &material);
        let shaders = app.world().resource::<EffectShaders>();
        assert_eq!(shaders.problem(path), None);
        assert_eq!(shaders.settings(path).map(|s| s.settings.iter().map(|s| s.name.clone()).collect::<Vec<_>>()), Some(vec!["grey_amount".to_owned()]));
        let drawn = |app: &App| app.world().resource::<EffectShaders>().shaders[path].drawn.clone().and_then(|d| Some(app.world().resource::<Assets<Shader>>().get(&d)?.source.as_str().to_owned()));
        assert!(drawn(&app).is_some_and(|source| source.contains("screen_colour(")));
        // Set by the parameter's name or the setting's.
        assert!(set_effect_value(app.world_mut(), camera, path, "Grey Amount", 0.25));
        assert_eq!(effect_value(app.world(), camera, path, "grey_amount"), 0.25);
        assert_eq!(app.world().get::<ScreenEffects>(camera).unwrap().get(path).unwrap().values.len(), 1);
        assert!(set_effect_value(app.world_mut(), camera, path, "grey_amount", 0.5));
        assert_eq!(app.world().get::<ScreenEffects>(camera).unwrap().get(path).unwrap().values, [("Grey Amount".to_owned(), 0.5)], "one value, set again");
        // Changed (the Material tab, a file saved): made again.
        let mut changed = material.clone();
        let graph = changed.graph.as_mut().unwrap();
        graph.block_mut(grey).unwrap().parameter = Some("Tint".into());
        put(&mut app, &changed);
        let names = app.world().resource::<EffectShaders>().settings(path).map(|s| s.settings.len());
        assert_eq!(names, Some(2), "Tint a setting too");
        // A mistake, or another kind: said, the last that worked stays drawn.
        let mut wrong = changed.clone();
        let graph = wrong.graph.as_mut().unwrap();
        let vertex = graph.add(BlockKind::VertexColour, [0.0; 2]);
        graph.join(vertex, 0, mix, 1);
        put(&mut app, &wrong);
        let problem = app.world().resource::<EffectShaders>().problem(path).map(str::to_owned);
        assert!(problem.as_deref().is_some_and(|p| p.contains("mistake") && p.contains("screen effect")), "{problem:?}");
        assert!(drawn(&app).is_some_and(|source| source.contains("Tint")));
        put(&mut app, &MaterialAsset { kind: MaterialKind::Surface, ..changed.clone() });
        assert!(app.world().resource::<EffectShaders>().problem(path).is_some_and(|p| p.contains("surface material")));
        put(&mut app, &changed);
        assert_eq!(app.world().resource::<EffectShaders>().problem(path), None, "fixed: as it was");
    }

    #[test]
    fn only_cameras_get_effects() {
        use crate::cctv::SecurityCamera;
        let mut world = World::new();
        let view = world.spawn(Camera3d::default()).id();
        let flat = world.spawn(Camera2d).id();
        let placed = world.spawn(LevelObject(ObjectKind::Camera(SecurityCamera::default()))).id();
        let other = world.spawn(LevelObject(ObjectKind::Empty)).id();
        let gone = world.spawn_empty().id();
        world.despawn(gone);
        assert!(add_effect(&mut world, view, "a.wgsl", 1.0));
        assert!(add_effect(&mut world, placed, "a.wgsl", 1.0));
        assert!(!add_effect(&mut world, other, "a.wgsl", 1.0), "not a camera");
        assert!(!add_effect(&mut world, flat, "a.wgsl", 1.0), "a 2D camera has no 3D picture to change");
        assert!(!add_effect(&mut world, gone, "a.wgsl", 1.0));
        assert!(!add_effect(&mut world, view, " ", 1.0), "no file");
        assert!(world.get::<ScreenEffectsFromPlay>(view).is_some());

        assert!(set_effect_value(&mut world, view, "a.wgsl", "noise", 0.5));
        assert!(!set_effect_value(&mut world, view, "b.wgsl", "noise", 0.5), "not on it");
        assert_eq!(effect_value(&world, view, "a.wgsl", "noise"), 0.5);
        assert_eq!(effect_value(&world, view, "a.wgsl", "unknown"), 0.0, "not loaded: 0");
        assert_eq!(effect_value(&world, other, "a.wgsl", "noise"), 0.0);
        assert!(set_effect_vector(&mut world, view, "a.wgsl", "tint", Vec4::new(1.0, 0.5, 0.0, 1.0)), "kept until it's loaded");
        assert_eq!(effect_vector(&world, view, "a.wgsl", "tint"), Vec4::new(1.0, 0.5, 0.0, 1.0));
        assert_eq!(effect_vector(&world, view, "a.wgsl", "unknown"), Vec4::ZERO);
        assert!(!set_effect_vector(&mut world, view, "b.wgsl", "tint", Vec4::ONE), "not on it");
        assert!(remove_effect(&mut world, view, "a.wgsl"));
        assert!(!remove_effect(&mut world, view, "a.wgsl"));
        assert!(!remove_effect(&mut world, other, "a.wgsl"));
        assert_eq!(world.get::<ScreenEffects>(view), Some(&ScreenEffects::default()));
    }
}
