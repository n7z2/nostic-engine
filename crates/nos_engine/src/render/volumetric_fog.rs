//! **Volumetric fog**, lit per pixel only: air that light shows up in. The sun
//! or moon makes shafts through a window, a spot light or flashlight a cone, a
//! lamp a glow around it, each cut by what's in its way, as its real-time
//! shadows are (Unreal: Exponential Height Fog's Volumetric Fog).
//!
//! How thick it is, how much light it passes on, which way and how far out it's
//! worked out are the picture's settings ([`picture`](super::picture): Level
//! Settings, Effect Volumes, a camera's own from game code); how finely, the
//! player's choice
//! ([`ScreenSettings::volumetric_fog_quality`](crate::settings::ScreenSettings)).
//! A level has none until its thickness is set above 0. `update_pictures` puts a
//! [`VolumetricFog`] on each camera that has some; without it the camera is
//! drawn as it was before there was any.
//!
//! Such a camera's view is cut into a block of cells ([`Grid`]), more of them
//! near the eye. Before surfaces are drawn:
//!
//! 1. `volumetric_fog.wgsl` works out the light in each cell from the lights,
//!    shadow maps and ambient light surfaces are lit by. Every light shows, as
//!    much as its Fog glow says ([`NosPointLight::fog_glow`],
//!    [`NosEnvironment::sun_fog_glow`](super::NosEnvironment::sun_fog_glow)), shadowed as it
//!    shadows surfaces: not at all when its shadows, or the project's, are off.
//!    Nor when its Shadows in fog are ([`NosPointLight::shadows_in_fog`]), which
//!    saves looking them up in every cell it reaches. A tube light's parts share
//!    its one shadow map. A Baked light whose light is baked
//!    ([`InLightmaps`](super::lighting::InLightmaps)) has no real-time light: its
//!    light comes from the level's light probes, with what bounces off the level,
//!    whatever its Fog glow (Unreal: a Static light's light in volumetric fog
//!    comes from the volumetric lightmap); a lamp whose own beam in fog matters is
//!    made a Both light.
//! 2. `add_up` (`volumetric_fog_sum.wgsl`) adds the cells up from the eye
//!    outwards: the light the fog up to there sends, and how much it hides.
//!
//! Then each surface (`nos_vertex_lit.wgsl`) reads what's between it and the
//! eye, see-through ones too, so glass, glows and particles are right in front
//! of fog and in it, without the depth of the view; and `behind` puts all of it
//! over the sky, or the background where nothing is. Bloom and tone mapping come
//! after, so fog glows and fits the screen as the rest does.
//!
//! **With the level's distance fog** (its Height Fog, the PS2's): that one
//! is a colour things fade to, this one air with light in it. Where both are, a
//! thing is hidden by whichever hides more of it there, not by both, and the
//! distance fog's colour fills in only what this one leaves, so fog isn't
//! counted twice. This one ends where that one hides everything, so far walls
//! and the sky behind them still look the same. It follows the time of day
//! through the lights: it has no colour of its own.
//!
//! It's our own, not Bevy's `VolumetricFog`: that one is drawn over the finished
//! picture by the depth of solid surfaces, so glass and particles in it come out
//! wrong; looks up lamps only where the fog starts, so most are missed or cut
//! off in blocks; knows nothing of our tube lights' shadows; and needs a jitter
//! that only temporal anti-aliasing smooths, which our sharp pixels don't have.
//!
//! A surface's shader can be given a picture of the view only through Bevy's own
//! (`view_transmission_texture`, meant for what's seen through glass that
//! blurs, which no [`NosMaterial`](super::NosMaterial) is), so the fog is put
//! there. A view that shows such glass (a `StandardMaterial`'s transmission)
//! keeps Bevy's, and has no fog: with the project's PS2 Materials off, any view
//! with glass made with Blender's Transmission. Models then aren't in the fog at
//! all, as only `nos_vertex_lit.wgsl` reads it. With it on, a model with
//! Transmission spawned during play can take the fog off for a frame, until its
//! material is converted. Recheck on upgrading Bevy.

use std::collections::HashMap;

use bevy::{
    asset::{load_internal_asset, weak_handle},
    core_pipeline::{
        core_3d::{
            graph::{Core3d, Node3d},
            prepare_core_3d_transmission_textures, Transmissive3d, ViewTransmissionTexture, CORE_3D_DEPTH_FORMAT,
        },
        fullscreen_vertex_shader::fullscreen_shader_vertex_state,
        prepass::ViewPrepassTextures,
    },
    ecs::query::QueryItem,
    pbr::{
        graph::NodePbr, ExtractedPointLight, GlobalClusterableObjectMeta, MeshPipeline, MeshPipelineViewLayoutKey, MeshPipelineViewLayouts,
        MeshViewBindGroup, ViewEnvironmentMapUniformOffset, ViewFogUniformOffset, ViewLightProbesUniformOffset,
        ViewLightsUniformOffset, ViewScreenSpaceReflectionsUniformOffset,
    },
    prelude::*,
    render::{
        camera::ExtractedCamera,
        render_graph::{NodeRunError, RenderGraphApp, RenderGraphContext, RenderLabel, ViewNode, ViewNodeRunner},
        render_phase::ViewSortedRenderPhases,
        render_resource::{
            binding_types::{
                sampler, storage_buffer_read_only_sized, texture_2d, texture_storage_2d, uniform_buffer_sized,
            },
            *,
        },
        renderer::{RenderContext, RenderDevice},
        sync_world::RenderEntity,
        texture::{CachedTexture, TextureCache},
        view::{ExtractedView, ViewDepthTexture, ViewTarget, ViewUniformOffset},
        Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
};

use super::{
    lighting::TubeLightPart,
    picture::{EffectQuality, Picture},
    NosPointLight, NosSpotLight,
};

const GRID_SHADER: Handle<Shader> = weak_handle!("c41e7a02-58d6-4b0f-9a3c-71f2d86b5e90");
const LIGHT_SHADER: Handle<Shader> = weak_handle!("0d9b63f5-2c18-4e7a-b6d4-e85a1c3f7024");
const SUM_SHADER: Handle<Shader> = weak_handle!("7f30c8d1-a94b-42e6-8c57-1b6e09d3fa48");

/// On a camera lit per pixel: the fog in its view this frame. Not there when
/// there's none.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct VolumetricFog {
    /// The share of light lost in a metre (extinction).
    pub density: f32,
    /// The share of the light it meets that it passes on, 0 to 1 (albedo).
    pub brightness: f32,
    /// -0.9 to 0.9: how much of that goes on the way it was going.
    pub scattering: f32,
    /// Times the sun's (or moon's) light ([`NosEnvironment::sun_fog_glow`](super::NosEnvironment::sun_fog_glow)).
    pub sun_glow: f32,
    /// Times the light probes' light, the baked light ([`Picture::fog_baked_light`]).
    pub baked_glow: f32,
    /// How far from the eye it's worked out, metres.
    pub reach: f32,
    pub quality: EffectQuality,
}

impl VolumetricFog {
    /// As the picture's settings and the player say, up to where the distance
    /// fog hides everything (`fog_end`, when it's drawn); none when there's
    /// nothing to see of it.
    pub(super) fn of(picture: &Picture, quality: EffectQuality, fog_end: Option<f32>, sun_glow: f32) -> Option<Self> {
        let density = picture.volumetric_fog;
        let reach = fog_end.map_or(picture.fog_distance, |end| end.min(picture.fog_distance)).max(1.0);
        (quality.is_on() && density > 0.0).then_some(Self {
            density,
            brightness: picture.fog_brightness,
            scattering: picture.fog_scattering,
            sun_glow,
            baked_glow: picture.fog_baked_light,
            reach,
            quality,
        })
    }
}

// ---------------------------------------------------------------------------
// The cells
// ---------------------------------------------------------------------------

/// How finely a quality cuts the view: lines of cells from top to bottom,
/// slices from the eye outwards, and how many places are looked at in a cell.
/// Unreal: `r.VolumetricFog.GridPixelSize`, `GridSizeZ`.
fn effort(quality: EffectQuality) -> [u32; 3] {
    match quality {
        EffectQuality::Off | EffectQuality::Low => [54, 48, 2],
        EffectQuality::Medium => [90, 64, 4],
        EffectQuality::High => [120, 80, 4],
    }
}

/// A view's block of cells, as its picture is laid out
/// (`volumetric_fog_grid.wgsl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    columns: u32,
    lines: u32,
    slices: u32,
    /// Slices' tiles beside each other in the picture.
    across: u32,
}

/// The most pixels across and down a picture can have on every graphics card
/// that runs the engine.
const MOST_PIXELS: u32 = 8192;

impl Grid {
    /// For a view `size` pixels big: cells as wide as they're high, never
    /// smaller than 4 pixels (a security camera's small picture).
    fn new(quality: EffectQuality, size: UVec2) -> Self {
        let [lines, slices, _] = effort(quality);
        let size = size.max(UVec2::ONE);
        let lines = lines.min(size.y.div_ceil(4));
        let columns = (lines as f32 * size.x as f32 / size.y as f32).ceil().clamp(1.0, 512.0) as u32;
        // About as wide as it's high.
        let across = ((slices * lines) as f32 / columns as f32).sqrt().ceil() as u32;
        let across = across.clamp(2, (MOST_PIXELS / columns).max(2));
        Self { columns, lines, slices, across }
    }

    /// The picture's size: a first row that says how it's laid out, then the
    /// tiles.
    fn picture_size(self) -> UVec2 {
        UVec2::new(self.columns * self.across, self.lines * self.slices.div_ceil(self.across) + 1)
    }
}

/// `Fog` in the shaders, as its bytes. `viewport`: left, top, width, height,
/// pixels.
fn shader_numbers(fog: &VolumetricFog, grid: Grid, viewport: Vec4) -> Vec<u8> {
    let [.., samples] = effort(fog.quality);
    let Grid { columns, lines, slices, across } = grid;
    let look = [fog.reach, fog.density, fog.brightness, fog.scattering].map(f32::to_bits);
    let numbers = [[columns, lines, slices, across], look, viewport.to_array().map(f32::to_bits), [samples, fog.sun_glow.to_bits(), fog.baked_glow.to_bits(), 0]];
    numbers.into_iter().flatten().flat_map(u32::to_le_bytes).collect()
}

// ---------------------------------------------------------------------------
// The lights
// ---------------------------------------------------------------------------

/// No light's shadow map.
const NO_SHADOW: u32 = u32::MAX;

/// Which light's shadow map shadows each of `lights` (each with its place in
/// Bevy's list): its own, or for a part of a tube light its tube's
/// ([`tube_shadow_key`](super::lighting::tube_shadow_key)), as
/// `tube_shadow_of` in `nos_vertex_lit.wgsl` finds it; [`NO_SHADOW`] for none.
fn shadow_casters<'a>(lights: impl Iterator<Item = (u32, &'a ExtractedPointLight)> + Clone) -> HashMap<u32, u32> {
    let gives_none = |light: &ExtractedPointLight| light.intensity == 0.0 || light.color.to_f32_array()[..3] == [0.0; 3];
    let tubes: HashMap<u32, u32> = lights
        .clone()
        .filter(|(_, light)| light.shadows_enabled && gives_none(light))
        .map(|(index, light)| (light.radius as u32, index))
        .collect();
    lights
        .map(|(index, light)| {
            let caster = if light.shadows_enabled {
                Some(index)
            } else if light.shadow_depth_bias <= -1.0 && light.spot_light_angles.is_none() {
                tubes.get(&(-light.shadow_depth_bias as u32)).copied()
            } else {
                None
            };
            (index, caster.unwrap_or(NO_SHADOW))
        })
        .collect()
}

/// How a real-time light shows in fog.
#[derive(Clone, Copy, Debug, PartialEq)]
struct InFog {
    /// Times its light ([`NosPointLight::fog_glow`]).
    glow: f32,
    /// Cut by its shadows, if it has any ([`NosPointLight::shadows_in_fog`]).
    shadowed: bool,
}

impl Default for InFog {
    fn default() -> Self {
        Self { glow: 1.0, shadowed: true }
    }
}

/// How each light shows in fog that doesn't as it is; worked out only while a
/// view has fog.
#[derive(Resource, Default)]
struct LightsInFog(HashMap<Entity, InFog>);

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

pub struct VolumetricFogPlugin;

impl Plugin for VolumetricFogPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, GRID_SHADER, "volumetric_fog_grid.wgsl", Shader::from_wgsl);
        load_internal_asset!(app, LIGHT_SHADER, "volumetric_fog.wgsl", Shader::from_wgsl);
        load_internal_asset!(app, SUM_SHADER, "volumetric_fog_sum.wgsl", Shader::from_wgsl);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<LightsInFog>()
            .init_resource::<SpecializedRenderPipelines<LightPipeline>>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                (
                    // After Bevy's, whose place it takes.
                    prepare.in_set(RenderSet::PrepareResources).after(prepare_core_3d_transmission_textures),
                    choose_pipeline.in_set(RenderSet::PrepareBindGroups),
                ),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<LightPipeline>()
            .init_resource::<SumPipelines>()
            .add_render_graph_node::<ViewNodeRunner<FogNode>>(Core3d, FogLabel)
            .add_render_graph_edges(Core3d, (NodePbr::LateShadowPass, FogLabel, Node3d::StartMainPass))
            .add_render_graph_node::<ViewNodeRunner<BehindNode>>(Core3d, BehindLabel)
            .add_render_graph_edges(Core3d, (Node3d::MainOpaquePass, BehindLabel, Node3d::MainTransmissivePass));
    }
}

#[derive(Component)]
struct Extracted(VolumetricFog);

/// A view's pictures of the fog and what its steps are given.
#[derive(Component)]
struct Prepared {
    grid: Grid,
    cells: CachedTexture,
    light: BindGroup,
    add_up: BindGroup,
    behind: BindGroup,
}

#[derive(Component)]
struct LightPipelineId(CachedRenderPipelineId);

/// The view's fog, and how each light shows in it.
#[allow(clippy::type_complexity)]
fn extract(
    mut commands: Commands,
    mut in_fog: ResMut<LightsInFog>,
    cameras: Extract<Query<(RenderEntity, Option<&VolumetricFog>), With<Camera3d>>>,
    views: Query<(), With<Extracted>>,
    lights: Extract<
        Query<
            (RenderEntity, Option<&NosPointLight>, Option<&NosSpotLight>, Option<&TubeLightPart>),
            Or<(With<PointLight>, With<SpotLight>)>,
        >,
    >,
    tubes: Extract<Query<&NosPointLight>>,
) {
    let mut any = false;
    for (view, fog) in &cameras {
        match fog {
            Some(fog) => {
                any = true;
                if let Ok(mut view) = commands.get_entity(view) {
                    view.insert(Extracted(*fog));
                }
            }
            // With the picture surfaces read it from.
            None if views.contains(view) => {
                commands.entity(view).remove::<(Extracted, Prepared, LightPipelineId, ViewTransmissionTexture)>();
            }
            None => {}
        }
    }
    in_fog.0.clear();
    if !any {
        return;
    }
    for (entity, point, spot, part) in &lights {
        let tube = part.and_then(|part| tubes.get(part.light).ok());
        let placed = point.or(tube).map(|l| InFog { glow: l.fog_glow, shadowed: l.shadows_in_fog });
        let look = placed.or(spot.map(|l| InFog { glow: l.fog_glow, shadowed: l.shadows_in_fog })).unwrap_or_default();
        if look != default() {
            in_fog.0.insert(entity, look);
        }
    }
}

const PICTURE_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

#[allow(clippy::too_many_arguments)]
fn prepare(
    mut commands: Commands,
    views: Query<(Entity, &Extracted, &ExtractedCamera, &ExtractedView)>,
    lights: Query<(Entity, &ExtractedPointLight)>,
    indices: Res<GlobalClusterableObjectMeta>,
    in_fog: Res<LightsInFog>,
    glass: Res<ViewSortedRenderPhases<Transmissive3d>>,
    (light_pipeline, sum): (Res<LightPipeline>, Res<SumPipelines>),
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    if views.is_empty() {
        return;
    }
    let lamps = device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("volumetric_fog_lamps"),
        contents: &lamp_numbers(&lights, &indices, &in_fog),
        usage: BufferUsages::STORAGE,
    });
    for (entity, Extracted(fog), camera, view) in &views {
        let sees_blurring_glass = glass.get(&view.retained_view_entity).is_some_and(|phase| !phase.items.is_empty());
        let Some(size) = camera.physical_viewport_size.filter(|_| view.hdr && !sees_blurring_glass) else {
            commands.entity(entity).remove::<Prepared>();
            // With glass it's Bevy's.
            if !sees_blurring_glass {
                commands.entity(entity).remove::<ViewTransmissionTexture>();
            }
            continue;
        };
        let grid = Grid::new(fog.quality, size);
        let picture_size = grid.picture_size();
        let mut picture = |label: &'static str, usage: TextureUsages| {
            let descriptor = TextureDescriptor {
                label: Some(label),
                size: Extent3d { width: picture_size.x, height: picture_size.y, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: PICTURE_FORMAT,
                usage: usage | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            textures.get(&device, descriptor)
        };
        let cells = picture("volumetric_fog_cells", TextureUsages::RENDER_ATTACHMENT);
        let summed = picture("volumetric_fog_summed", TextureUsages::STORAGE_BINDING);
        let numbers = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("volumetric_fog_settings"),
            contents: &shader_numbers(fog, grid, view.viewport.as_vec4()),
            usage: BufferUsages::UNIFORM,
        });
        let light = device.create_bind_group(
            "volumetric_fog_light",
            &light_pipeline.layout,
            &BindGroupEntries::sequential((numbers.as_entire_binding(), lamps.as_entire_binding())),
        );
        let add_up = device.create_bind_group(
            "volumetric_fog_add_up",
            &sum.add_up_layout,
            &BindGroupEntries::with_indices((
                (0, numbers.as_entire_binding()),
                (1, &cells.default_view),
                (2, &summed.default_view),
            )),
        );
        let behind = device.create_bind_group(
            "volumetric_fog_behind",
            &sum.behind_layout,
            &BindGroupEntries::with_indices((
                (0, numbers.as_entire_binding()),
                (3, &summed.default_view),
                (4, &sum.sampler),
            )),
        );
        // Where surfaces read it (the module's description says why there).
        let read_from = ViewTransmissionTexture {
            texture: summed.texture.clone(),
            view: summed.default_view.clone(),
            sampler: sum.sampler.clone(),
        };
        commands.entity(entity).insert((Prepared { grid, cells, light, add_up, behind }, read_from));
    }
}

/// `fog_lamps` in `volumetric_fog.wgsl`, as its bytes: each of Bevy's lights at
/// its place in their list. At least one, as a buffer can't be empty.
fn lamp_numbers(lights: &Query<(Entity, &ExtractedPointLight)>, indices: &GlobalClusterableObjectMeta, in_fog: &LightsInFog) -> Vec<u8> {
    let listed = indices.entity_to_index.iter().filter_map(|(entity, index)| lights.get(*entity).ok().map(|(_, l)| (*index as u32, l)));
    let casters = shadow_casters(listed);
    let count = indices.entity_to_index.values().max().map_or(1, |most| most + 1);
    let mut numbers = vec![[0f32.to_bits(), NO_SHADOW]; count];
    for (entity, index) in indices.entity_to_index.iter() {
        let look = in_fog.0.get(entity).copied().unwrap_or_default();
        let caster = casters.get(&(*index as u32)).copied().filter(|_| look.shadowed);
        numbers[*index] = [look.glow.to_bits(), caster.unwrap_or(NO_SHADOW)];
    }
    numbers.into_iter().flatten().flat_map(u32::to_le_bytes).collect()
}

#[allow(clippy::type_complexity)]
fn choose_pipeline(
    mut commands: Commands,
    views: Query<(Entity, &Msaa, Option<&ViewPrepassTextures>), (With<Prepared>, With<ExtractedView>)>,
    pipeline: Res<LightPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<LightPipeline>>,
    cache: Res<PipelineCache>,
) {
    for (view, msaa, seen_before) in &views {
        // As Bevy chooses the layout of what the view gives its shaders.
        let key = MeshPipelineViewLayoutKey::from(*msaa) | MeshPipelineViewLayoutKey::from(seen_before);
        commands.entity(view).insert(LightPipelineId(pipelines.specialize(&cache, &pipeline, key)));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct FogLabel;

/// Lights the cells and adds them up, before surfaces are drawn.
#[derive(Default)]
struct FogNode;

impl ViewNode for FogNode {
    type ViewQuery = (
        &'static Prepared,
        &'static LightPipelineId,
        &'static MeshViewBindGroup,
        // In the order of the view's bindings that have one.
        &'static ViewUniformOffset,
        &'static ViewLightsUniformOffset,
        &'static ViewFogUniformOffset,
        &'static ViewLightProbesUniformOffset,
        &'static ViewScreenSpaceReflectionsUniformOffset,
        &'static ViewEnvironmentMapUniformOffset,
    );

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (prepared, light, view_bindings, view, lights, fog, probes, reflections, environment): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let (cache, sum) = (world.resource::<PipelineCache>(), world.resource::<SumPipelines>());
        // Until both are ready the picture isn't marked as the fog's, and
        // surfaces take it for none.
        let (Some(light), Some(add_up)) = (cache.get_render_pipeline(light.0), cache.get_compute_pipeline(sum.add_up)) else {
            return Ok(());
        };
        let mut pass = render_context.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("volumetric_fog_light_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &prepared.cells.default_view,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let offsets = [view.offset, lights.offset, fog.offset, **probes, **reflections, **environment];
        pass.set_render_pipeline(light);
        pass.set_bind_group(0, &view_bindings.value, &offsets);
        pass.set_bind_group(1, &prepared.light, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);

        let mut pass = render_context
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor { label: Some("volumetric_fog_add_up_pass"), timestamp_writes: None });
        pass.set_pipeline(add_up);
        pass.set_bind_group(0, &prepared.add_up, &[]);
        pass.dispatch_workgroups(prepared.grid.columns.div_ceil(8), prepared.grid.lines.div_ceil(8), 1);
        Ok(())
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct BehindLabel;

/// Fog over the sky or background, once solid surfaces are drawn and before
/// see-through ones.
#[derive(Default)]
struct BehindNode;

impl ViewNode for BehindNode {
    type ViewQuery = (&'static Prepared, &'static ExtractedCamera, &'static ViewTarget, &'static ViewDepthTexture, &'static Msaa);

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (prepared, camera, target, depth, msaa): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let pipeline = world.resource::<SumPipelines>().behind;
        let Some(behind) = world.resource::<PipelineCache>().get_render_pipeline(pipeline) else { return Ok(()) };
        // Every camera of the engine draws without it; one that doesn't has no
        // fog over its sky.
        if !target.is_hdr() || msaa.samples() > 1 {
            return Ok(());
        }
        let mut pass = render_context.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("volumetric_fog_behind_pass"),
            color_attachments: &[Some(target.get_color_attachment())],
            depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if let Some(viewport) = camera.viewport.as_ref() {
            pass.set_camera_viewport(viewport);
        }
        pass.set_render_pipeline(behind);
        pass.set_bind_group(0, &prepared.behind, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}

/// Lights the cells; one for each layout of what a view gives its shaders.
#[derive(Resource)]
struct LightPipeline {
    view_layouts: MeshPipelineViewLayouts,
    layout: BindGroupLayout,
    /// Whether the view's light probes are a list of textures, as Bevy's
    /// surfaces have them (`MULTIPLE_LIGHT_PROBES_IN_ARRAY`).
    probes_in_array: bool,
}

impl FromWorld for LightPipeline {
    fn from_world(world: &mut World) -> Self {
        let layout = world.resource::<RenderDevice>().create_bind_group_layout(
            "volumetric_fog_light_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (uniform_buffer_sized(false, None), storage_buffer_read_only_sized(false, None)),
            ),
        );
        let probes_in_array = world.get_resource::<MeshPipeline>().is_some_and(|mesh| mesh.binding_arrays_are_usable);
        Self { view_layouts: world.resource::<MeshPipelineViewLayouts>().clone(), layout, probes_in_array }
    }
}

impl SpecializedRenderPipeline for LightPipeline {
    type Key = MeshPipelineViewLayoutKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        // Shadow maps read once at each place: a cell's places already blur them.
        let mut shader_defs: Vec<ShaderDefVal> = vec!["SHADOW_FILTER_METHOD_HARDWARE_2X2".into()];
        if key.contains(MeshPipelineViewLayoutKey::MULTISAMPLED) {
            shader_defs.push("MULTISAMPLED".into());
        }
        // The level's light probes, as Bevy's own shaders read them (its
        // `IRRADIANCE_VOLUMES_ARE_USABLE`: everywhere but the web).
        if !cfg!(target_arch = "wasm32") {
            shader_defs.push("IRRADIANCE_VOLUMES_ARE_USABLE".into());
            if self.probes_in_array {
                shader_defs.push("MULTIPLE_LIGHT_PROBES_IN_ARRAY".into());
            }
        }
        RenderPipelineDescriptor {
            label: Some("volumetric_fog_light_pipeline".into()),
            layout: vec![self.view_layouts.get_view_layout(key).clone(), self.layout.clone()],
            vertex: fullscreen_shader_vertex_state(),
            fragment: Some(FragmentState {
                shader: LIGHT_SHADER,
                shader_defs,
                entry_point: "light_fog".into(),
                targets: vec![Some(PICTURE_FORMAT.into())],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            push_constant_ranges: vec![],
            zero_initialize_workgroup_memory: false,
        }
    }
}

#[derive(Resource)]
struct SumPipelines {
    add_up_layout: BindGroupLayout,
    behind_layout: BindGroupLayout,
    sampler: Sampler,
    add_up: CachedComputePipelineId,
    behind: CachedRenderPipelineId,
}

impl FromWorld for SumPipelines {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let add_up_layout = device.create_bind_group_layout(
            "volumetric_fog_add_up_layout",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::COMPUTE,
                (
                    (0, uniform_buffer_sized(false, None)),
                    (1, texture_2d(TextureSampleType::Float { filterable: false })),
                    (2, texture_storage_2d(PICTURE_FORMAT, StorageTextureAccess::WriteOnly)),
                ),
            ),
        );
        let behind_layout = device.create_bind_group_layout(
            "volumetric_fog_behind_layout",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::FRAGMENT,
                (
                    (0, uniform_buffer_sized(false, None)),
                    (3, texture_2d(TextureSampleType::Float { filterable: true })),
                    (4, sampler(SamplerBindingType::Filtering)),
                ),
            ),
        );
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("volumetric_fog_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        });
        let cache = world.resource::<PipelineCache>();
        let add_up = cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("volumetric_fog_add_up_pipeline".into()),
            layout: vec![add_up_layout.clone()],
            push_constant_ranges: vec![],
            shader: SUM_SHADER,
            shader_defs: vec![],
            entry_point: "add_up".into(),
            zero_initialize_workgroup_memory: false,
        });
        let over = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add };
        let kept = BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
        let behind = cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("volumetric_fog_behind_pipeline".into()),
            layout: vec![behind_layout.clone()],
            vertex: fullscreen_shader_vertex_state(),
            fragment: Some(FragmentState {
                shader: SUM_SHADER,
                shader_defs: vec![],
                entry_point: "behind".into(),
                targets: vec![Some(ColorTargetState {
                    format: ViewTarget::TEXTURE_FORMAT_HDR,
                    blend: Some(BlendState { color: over, alpha: kept }),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            // Only as far away as nothing is (the sky is drawn there too).
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: CompareFunction::Equal,
                stencil: default(),
                bias: default(),
            }),
            multisample: MultisampleState::default(),
            push_constant_ranges: vec![],
            zero_initialize_workgroup_memory: false,
        });
        Self { add_up_layout, behind_layout, sampler, add_up, behind }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As in `volumetric_fog_grid.wgsl`.
    const SLICE_GROWTH: f32 = 4.0;

    fn slice_start(grid: Grid, reach: f32, slice: f32) -> f32 {
        reach * ((SLICE_GROWTH * slice / grid.slices as f32).exp() - 1.0) / (SLICE_GROWTH.exp() - 1.0)
    }

    #[test]
    fn there_when_there_is_something_to_see() {
        let picture = Picture { volumetric_fog: 0.05, fog_distance: 40.0, fog_scattering: -0.3, fog_brightness: 0.7, ..default() };
        let fog = VolumetricFog::of(&picture, EffectQuality::Low, None, 3.0).unwrap();
        let wanted = VolumetricFog { density: 0.05, brightness: 0.7, scattering: -0.3, sun_glow: 3.0, baked_glow: 1.0, reach: 40.0, quality: EffectQuality::Low };
        assert_eq!(fog, wanted);
        let less = Picture { fog_baked_light: 0.25, ..picture };
        assert_eq!(VolumetricFog::of(&less, EffectQuality::Low, None, 3.0).unwrap().baked_glow, 0.25, "its baked light");
        assert!(VolumetricFog::of(&picture, EffectQuality::Off, None, 1.0).is_none());
        assert!(VolumetricFog::of(&Picture::default(), EffectQuality::High, None, 1.0).is_none(), "clear air unless set");
        // The distance fog hides the rest.
        let reach = |end| VolumetricFog::of(&picture, EffectQuality::Low, Some(end), 1.0).unwrap().reach;
        assert_eq!((reach(22.0), reach(90.0), reach(0.0)), (22.0, 40.0, 1.0));
    }

    #[test]
    fn every_views_cells_fit_their_picture() {
        let views = [(1920, 1080), (3840, 2160), (192, 144), (33, 24), (7680, 700), (500, 2000), (1, 1), (0, 0)];
        for quality in [EffectQuality::Low, EffectQuality::Medium, EffectQuality::High] {
            for (width, height) in views {
                let grid = Grid::new(quality, UVec2::new(width, height));
                let size = grid.picture_size();
                assert!(size.max_element() <= MOST_PIXELS && size.x >= 2, "{width} x {height}: {grid:?} {size}");
                assert!(grid.columns >= 1 && grid.lines >= 1);
                // The last tile is inside it, under the first row.
                let row = (grid.slices - 1) / grid.across;
                assert!(1 + (row + 1) * grid.lines <= size.y);
                // Written in half floats, whole numbers to 2048.
                assert!([grid.columns, grid.lines, grid.slices, grid.across].iter().all(|n| *n <= 2048), "{grid:?}");
            }
        }
        let cells = |quality| {
            let grid = Grid::new(quality, UVec2::new(1920, 1080));
            assert!((grid.columns as f32 / grid.lines as f32 - 16.0 / 9.0).abs() < 0.05, "square: {grid:?}");
            grid.columns * grid.lines * grid.slices
        };
        assert!(cells(EffectQuality::Low) < cells(EffectQuality::Medium));
        assert!(cells(EffectQuality::Medium) < cells(EffectQuality::High));
        assert_eq!(Grid::new(EffectQuality::High, UVec2::new(192, 144)).lines, 36, "no finer than a small picture shows");
    }

    /// The numbers each shader reads are this file's.
    #[test]
    fn the_shaders_read_the_same_numbers() {
        let fields = |shader: &str| -> Vec<String> {
            shader.split("struct Fog {").nth(1).unwrap().split('}').next().unwrap()
                .lines().filter_map(|l| l.trim().strip_suffix(',')).filter(|l| !l.starts_with("//")).map(str::to_owned).collect()
        };
        let light = include_str!("volumetric_fog.wgsl");
        let wanted = [
            "columns: u32", "lines: u32", "slices: u32", "across: u32", "reach: f32", "density: f32", "brightness: f32",
            "scattering: f32", "viewport: vec4<f32>", "samples: u32", "sun_glow: f32", "baked_glow: f32", "unused: u32",
        ];
        assert_eq!(fields(light), wanted);
        assert_eq!(fields(include_str!("volumetric_fog_sum.wgsl")), wanted);
        let fog = VolumetricFog { density: 0.05, brightness: 0.7, scattering: -0.3, sun_glow: 2.5, baked_glow: 0.5, reach: 40.0, quality: EffectQuality::Medium };
        let grid = Grid { columns: 7, lines: 5, slices: 64, across: 9 };
        let bytes = shader_numbers(&fog, grid, Vec4::new(1.0, 2.0, 3.0, 4.0));
        assert_eq!(bytes.len(), 64);
        let at = |i: usize| <[u8; 4]>::try_from(&bytes[i * 4..i * 4 + 4]).unwrap();
        assert_eq!([0, 1, 2, 3].map(|i| u32::from_le_bytes(at(i))), [7, 5, 64, 9]);
        assert_eq!([4, 5, 6, 7, 8, 9, 10, 11].map(|i| f32::from_le_bytes(at(i))), [40.0, 0.05, 0.7, -0.3, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!((u32::from_le_bytes(at(12)), f32::from_le_bytes(at(13)), f32::from_le_bytes(at(14))), (4, 2.5, 0.5));

        assert!(light.contains("const NO_SHADOW: u32 = 0xffffffffu;") && NO_SHADOW == 0xffff_ffff);
        assert!(light.contains(&format!("const AMBIENT_SHARE: f32 = {};", super::super::lighting::AMBIENT_SHARE)));
        for quality in EffectQuality::ALL {
            assert!(effort(quality)[2] <= 4, "MOST_SAMPLES");
        }
        assert!(include_str!("volumetric_fog_grid.wgsl").contains("const SLICE_GROWTH: f32 = 4.0;"));
        // A surface reads it only lit per pixel.
        let surface = include_str!("nos_vertex_lit.wgsl");
        let per_pixel = surface.split("#ifdef PER_PIXEL").skip(1).map(|part| part.split("#endif").next().unwrap());
        assert!(per_pixel.clone().any(|part| part.contains("let in_front = volumetric_fog(in);")));
    }

    /// Nearer cells are finer, and none so deep that a lamp is lost in it.
    #[test]
    fn slices_get_deeper_away_from_the_eye() {
        let grid = Grid::new(EffectQuality::Medium, UVec2::new(1920, 1080));
        let deep = |slice: f32| slice_start(grid, 60.0, slice + 1.0) - slice_start(grid, 60.0, slice);
        assert!(deep(0.0) < 0.1, "{}", deep(0.0));
        assert!(deep(0.0) < deep(30.0) && deep(30.0) < deep(63.0) && deep(63.0) < 4.0);
        assert!((slice_start(grid, 60.0, 64.0) - 60.0).abs() < 1e-3);
    }

    #[test]
    fn each_light_is_shadowed_as_on_surfaces() {
        let light = |color: LinearRgba, shadows: bool, radius: f32, bias: f32| ExtractedPointLight {
            color,
            intensity: 100.0,
            range: 5.0,
            radius,
            transform: default(),
            shadows_enabled: shadows,
            shadow_depth_bias: bias,
            shadow_normal_bias: 0.0,
            shadow_map_near_z: 0.1,
            spot_light_angles: None,
            volumetric: false,
            soft_shadows_enabled: false,
            affects_lightmapped_mesh_diffuse: false,
        };
        let (white, black) = (LinearRgba::WHITE, LinearRgba::BLACK);
        let lights = [
            (0, light(white, true, 0.0, 0.02)),  // a bulb
            (1, light(white, false, 0.0, 0.02)), // one without shadows
            (2, light(white, false, 0.0, -7.0)), // a tube's parts
            (3, light(white, false, 0.0, -7.0)),
            (5, light(black, true, 7.0, 0.02)), // that tube's shadows
            (6, light(white, false, 0.0, -9.0)), // a tube's whose shadows are off
        ];
        let casters = shadow_casters(lights.iter().map(|(index, light)| (*index, light)));
        let of = |index: u32| casters[&index];
        assert_eq!((of(0), of(1)), (0, NO_SHADOW));
        assert_eq!((of(2), of(3), of(5)), (5, 5, 5));
        assert_eq!(of(6), NO_SHADOW);
    }
}
