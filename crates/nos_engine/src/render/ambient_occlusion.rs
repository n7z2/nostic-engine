//! **Ambient occlusion**, lit per pixel only: corners, creases and places where
//! things touch get less of the light that comes from all around, as things
//! close by are in its way (Unreal: the Ambient Occlusion settings of a
//! post-process volume, `r.AmbientOcclusionLevels`).
//!
//! It darkens the ambient light and the light lamps bounce back from the room
//! ([`BOUNCED_LIGHT`](super::lighting::BOUNCED_LIGHT)), never a light's own
//! light: that has its shadows. A lamp's bounce is none in that lamp's shadow
//! already, and this multiplies what's left, so a corner isn't darkened twice.
//!
//! How strong it is and how far it reaches are the picture's settings
//! ([`picture`](super::picture): Effect Volumes, a camera's own
//! from game code), how it's drawn the player's choice
//! ([`ScreenSettings::ambient_occlusion_quality`](crate::settings::ScreenSettings)).
//! `update_pictures` puts an [`AmbientOcclusion`] on each camera that has some;
//! without it the camera is drawn as it was before there was any.
//!
//! Such a camera first draws the depth of its solid surfaces and which way
//! their triangles face (Bevy's prepasses, with `nos_cutout_shadow.wgsl`), then
//! `ambient_occlusion.wgsl` works out from those how much light arrives at each
//! pixel, then surfaces are drawn, reading it (`nos_vertex_lit.wgsl`).
//! See-through surfaces aren't in the depth: they neither darken nor are
//! darkened.
//!
//! It's our own, not Bevy's `ScreenSpaceAmbientOcclusion`: that one has no
//! radius to set and leaves a grain that only its temporal anti-aliasing
//! smooths, which our sharp pixels don't have, and which the colour levels then
//! show. But its place is used: only Bevy can give a surface's shader a picture
//! of the view, and it gives that component's. So cameras get the component
//! (Bevy then makes the picture and sets the shader's switch), and Bevy's
//! drawing step is taken out and ours put in its place. Recheck on upgrading
//! Bevy.
//!
//! A surface drawn for the first time is in that depth some frames before it's
//! in the picture: its small pipeline for the depth compiles faster than the big
//! one for the picture. Nothing behind it would then be drawn either, a hole
//! down to the background. So while any pipeline is still compiling the depth is
//! cleared again before the picture is drawn ([`ClearDepthNode`]).

use bevy::{
    asset::{load_internal_asset, weak_handle},
    core_pipeline::{
        core_3d::graph::{Core3d, Node3d},
        prepass::{DepthPrepass, NormalPrepass, ViewPrepassTextures},
    },
    ecs::query::QueryItem,
    pbr::{graph::NodePbr, ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionResources},
    prelude::*,
    render::{
        camera::ExtractedCamera,
        render_graph::{NodeRunError, RenderGraph, RenderGraphApp, RenderGraphContext, RenderLabel, ViewNode, ViewNodeRunner},
        render_resource::{
            binding_types::{texture_2d, texture_depth_2d, texture_storage_2d, uniform_buffer, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice},
        sync_world::RenderEntity,
        texture::TextureCache,
        view::{ViewDepthTexture, ViewUniform, ViewUniformOffset, ViewUniforms},
        Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
};

use super::picture::{EffectQuality, Picture};

const SHADER: Handle<Shader> = weak_handle!("6a1f0d52-93c7-4be8-8f2e-b5c0d7e4a913");

/// On a camera lit per pixel: how its ambient occlusion is drawn this frame.
/// Not there when there's none.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AmbientOcclusion {
    pub intensity: f32,
    /// Metres.
    pub radius: f32,
    pub quality: EffectQuality,
}

impl AmbientOcclusion {
    /// As the picture's settings and the player say; none when there's nothing
    /// to see of it.
    pub(super) fn of(picture: &Picture, quality: EffectQuality) -> Option<Self> {
        let (intensity, radius) = (picture.ambient_occlusion, picture.occlusion_radius);
        (quality.is_on() && intensity > 0.0).then_some(Self { intensity, radius, quality })
    }
}

/// What a camera has besides [`AmbientOcclusion`] while it has it, put on and
/// taken off with it: Bevy's switch, and the prepasses that switch needs.
pub(super) type DrawnWith = (AmbientOcclusion, ScreenSpaceAmbientOcclusion, DepthPrepass, NormalPrepass);

/// How much a quality looks around: from every how many pixels, along how many
/// lines, how many steps each way along one.
fn effort(quality: EffectQuality) -> [u32; 3] {
    match quality {
        EffectQuality::Off | EffectQuality::Low => [2, 2, 4],
        EffectQuality::Medium => [1, 2, 4],
        EffectQuality::High => [1, 4, 6],
    }
}

pub struct AmbientOcclusionPlugin;

impl Plugin for AmbientOcclusionPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "ambient_occlusion.wgsl", Shader::from_wgsl);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .add_systems(ExtractSchedule, extract)
            .add_systems(Render, prepare.in_set(RenderSet::PrepareBindGroups))
            .add_render_graph_node::<ViewNodeRunner<ClearDepthNode>>(Core3d, ClearDepthLabel)
            .add_render_graph_edges(Core3d, (Node3d::EndPrepasses, ClearDepthLabel, Node3d::StartMainPass));
    }

    /// After Bevy's own plugins have finished, so its step is there to replace;
    /// it isn't on a graphics card that can't do it, and then there's none of
    /// ours either (surfaces read a white picture).
    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        let mut graph = render_app.world_mut().resource_mut::<RenderGraph>();
        let Some(steps) = graph.get_sub_graph_mut(Core3d) else { return };
        if steps.remove_node(NodePbr::ScreenSpaceAmbientOcclusion).is_err() {
            return;
        }
        render_app
            .init_resource::<Pipelines>()
            .add_render_graph_node::<ViewNodeRunner<OcclusionNode>>(Core3d, OcclusionLabel)
            .add_render_graph_edges(Core3d, (Node3d::EndPrepasses, OcclusionLabel, Node3d::StartMainPass));
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// `Occlusion` in `ambient_occlusion.wgsl`, as its bytes.
fn shader_numbers(drawn: &AmbientOcclusion) -> Vec<u8> {
    let [every, lines, steps] = effort(drawn.quality);
    let numbers = [drawn.radius.to_bits(), drawn.intensity.to_bits(), every, lines, steps, 0, 0, 0];
    numbers.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[derive(Component)]
struct Extracted(AmbientOcclusion);

fn extract(mut commands: Commands, cameras: Extract<Query<(RenderEntity, Option<&AmbientOcclusion>), With<Camera3d>>>) {
    for (view, drawn) in &cameras {
        let Ok(mut view) = commands.get_entity(view) else { continue };
        match drawn {
            Some(drawn) => drop(view.insert(Extracted(*drawn))),
            None => drop(view.remove::<(Extracted, Prepared)>()),
        }
    }
}

#[derive(Component)]
struct Prepared {
    /// For [`Pipelines::find`] and [`Pipelines::smooth_out`], and how many 8 by
    /// 8 blocks of pixels each works on.
    find: (BindGroup, UVec2),
    smooth_out: (BindGroup, UVec2),
}

#[allow(clippy::type_complexity)]
fn prepare(
    mut commands: Commands,
    views: Query<(Entity, &Extracted, &ExtractedCamera, &ViewPrepassTextures, &ScreenSpaceAmbientOcclusionResources)>,
    pipelines: Option<Res<Pipelines>>,
    uniforms: Res<ViewUniforms>,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    let (Some(pipelines), Some(view_uniform)) = (pipelines, uniforms.uniforms.binding()) else { return };
    for (entity, Extracted(drawn), camera, seen, shown) in &views {
        let (Some(size), Some(depth), Some(normals)) = (camera.physical_viewport_size, seen.depth_view(), seen.normal_view()) else { continue };
        let [every, ..] = effort(drawn.quality);
        let found_size = size.map(|side| side.div_ceil(every));
        let found = textures.get(
            &device,
            TextureDescriptor {
                label: Some("ambient_occlusion_found"),
                size: Extent3d { width: found_size.x, height: found_size.y, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: FOUND_FORMAT,
                usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        );
        let numbers = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("ambient_occlusion_settings"),
            contents: &shader_numbers(drawn),
            usage: BufferUsages::UNIFORM,
        });
        let arrives = &shown.screen_space_ambient_occlusion_texture.default_view;
        let find = device.create_bind_group(
            "ambient_occlusion_find",
            &pipelines.find_layout,
            &BindGroupEntries::with_indices((
                (0, view_uniform.clone()),
                (1, numbers.as_entire_binding()),
                (2, depth),
                (3, normals),
                (4, &found.default_view),
            )),
        );
        let smooth_out = device.create_bind_group(
            "ambient_occlusion_smooth_out",
            &pipelines.smooth_out_layout,
            &BindGroupEntries::with_indices((
                (0, view_uniform.clone()),
                (1, numbers.as_entire_binding()),
                (2, depth),
                (3, normals),
                (5, &found.default_view),
                (6, arrives),
            )),
        );
        let blocks = |size: UVec2| size.map(|side| side.div_ceil(8));
        commands.entity(entity).insert(Prepared { find: (find, blocks(found_size)), smooth_out: (smooth_out, blocks(size)) });
    }
}

const FOUND_FORMAT: TextureFormat = TextureFormat::Rg32Float;

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct OcclusionLabel;

#[derive(Default)]
struct OcclusionNode;

impl ViewNode for OcclusionNode {
    type ViewQuery = (&'static Prepared, &'static ViewUniformOffset);

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (prepared, view): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let (pipelines, cache) = (world.resource::<Pipelines>(), world.resource::<PipelineCache>());
        // Until they're ready the picture is all 0, which surfaces take for none.
        let (Some(find), Some(smooth_out)) = (cache.get_compute_pipeline(pipelines.find), cache.get_compute_pipeline(pipelines.smooth_out)) else {
            return Ok(());
        };
        for (pipeline, (bind_group, blocks)) in [(find, &prepared.find), (smooth_out, &prepared.smooth_out)] {
            let mut pass = render_context
                .command_encoder()
                .begin_compute_pass(&ComputePassDescriptor { label: Some("ambient_occlusion_pass"), timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[view.offset]);
            pass.dispatch_workgroups(blocks.x, blocks.y, 1);
        }
        Ok(())
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct ClearDepthLabel;

/// Clears the depth the picture is drawn over while any pipeline is still
/// compiling (a surface new to the view, or the view's own settings changed:
/// tone mapping, fog, the view mode). Surfaces are then drawn as without ambient
/// occlusion, one not ready yet only missing, with what's behind it there.
///
/// Which surface waits isn't looked for: the depth only saves drawing pixels
/// that end up hidden, so doing without it for some frames costs a little time
/// and nothing else, and nearly always there's nothing to look through.
/// Occlusion itself reads a copy made before.
#[derive(Default)]
struct ClearDepthNode;

impl ViewNode for ClearDepthNode {
    type ViewQuery = (&'static ViewDepthTexture, &'static DepthPrepass);

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (depth, _): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        if world.resource::<PipelineCache>().waiting_pipelines().next().is_none() {
            return Ok(());
        }
        // Beginning the pass is what clears it; 0 is furthest away.
        render_context.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("clear_depth_pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: depth.view(),
                depth_ops: Some(Operations { load: LoadOp::Clear(0.0), store: StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        Ok(())
    }
}

#[derive(Resource)]
struct Pipelines {
    find_layout: BindGroupLayout,
    smooth_out_layout: BindGroupLayout,
    find: CachedComputePipelineId,
    smooth_out: CachedComputePipelineId,
}

impl FromWorld for Pipelines {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let numbers = texture_2d(TextureSampleType::Float { filterable: false });
        let find_layout = device.create_bind_group_layout(
            "ambient_occlusion_find_layout",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::COMPUTE,
                (
                    (0, uniform_buffer::<ViewUniform>(true)),
                    (1, uniform_buffer_sized(false, None)),
                    (2, texture_depth_2d()),
                    (3, numbers),
                    (4, texture_storage_2d(FOUND_FORMAT, StorageTextureAccess::WriteOnly)),
                ),
            ),
        );
        let smooth_out_layout = device.create_bind_group_layout(
            "ambient_occlusion_smooth_out_layout",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::COMPUTE,
                (
                    (0, uniform_buffer::<ViewUniform>(true)),
                    (1, uniform_buffer_sized(false, None)),
                    (2, texture_depth_2d()),
                    (3, numbers),
                    (5, numbers),
                    // Bevy's own for it.
                    (6, texture_storage_2d(TextureFormat::R16Float, StorageTextureAccess::WriteOnly)),
                ),
            ),
        );
        let cache = world.resource::<PipelineCache>();
        let pipeline = |layout: &BindGroupLayout, entry_point: &'static str| {
            cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("ambient_occlusion_{entry_point}").into()),
                layout: vec![layout.clone()],
                push_constant_ranges: vec![],
                shader: SHADER,
                shader_defs: vec![],
                entry_point: entry_point.into(),
                zero_initialize_workgroup_memory: false,
            })
        };
        let (find, smooth_out) = (pipeline(&find_layout, "find"), pipeline(&smooth_out_layout, "smooth_out"));
        Self { find_layout, smooth_out_layout, find, smooth_out }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_only_when_there_is_something_to_see() {
        let picture = Picture { ambient_occlusion: 1.5, occlusion_radius: 0.8, ..default() };
        let drawn = AmbientOcclusion { intensity: 1.5, radius: 0.8, quality: EffectQuality::Low };
        assert_eq!(AmbientOcclusion::of(&picture, EffectQuality::Low), Some(drawn));
        assert_eq!(AmbientOcclusion::of(&picture, EffectQuality::Off), None);
        assert_eq!(AmbientOcclusion::of(&Picture { ambient_occlusion: 0.0, ..picture }, EffectQuality::High), None);
    }

    #[test]
    fn a_better_quality_looks_around_more() {
        let samples = |quality| {
            let [every, lines, steps] = effort(quality);
            lines * steps * 4 / (every * every)
        };
        assert!(samples(EffectQuality::Low) < samples(EffectQuality::Medium));
        assert!(samples(EffectQuality::Medium) < samples(EffectQuality::High));
    }

    /// The shader's numbers are this file's, and it reads and writes what
    /// Bevy's picture for it is.
    #[test]
    fn the_shader_reads_the_same_numbers() {
        let shader = include_str!("ambient_occlusion.wgsl");
        let fields: Vec<&str> = shader.split("struct Occlusion {").nth(1).unwrap().split('}').next().unwrap()
            .lines().filter_map(|l| l.trim().strip_suffix(',')).filter(|l| !l.starts_with("//")).collect();
        let numbers = ["every: u32", "lines: u32", "steps: u32", "unused_a: u32", "unused_b: u32", "unused_c: u32"];
        assert_eq!(fields[..2], ["radius: f32", "intensity: f32"]);
        assert_eq!(fields[2..], numbers);
        let drawn = AmbientOcclusion { intensity: 1.5, radius: 0.8, quality: EffectQuality::High };
        let bytes = shader_numbers(&drawn);
        assert_eq!(bytes.len(), 32);
        let at = |i: usize| <[u8; 4]>::try_from(&bytes[i * 4..i * 4 + 4]).unwrap();
        assert_eq!((f32::from_le_bytes(at(0)), f32::from_le_bytes(at(1))), (0.8, 1.5));
        assert_eq!([at(2), at(3), at(4)].map(u32::from_le_bytes), effort(EffectQuality::High));
        assert!(shader.contains("var found_out: texture_storage_2d<rg32float, write>") && FOUND_FORMAT == TextureFormat::Rg32Float);
        for step in ["fn find(", "fn smooth_out("] {
            assert!(shader.contains(step), "{step}");
        }
    }

    /// Surfaces take a 0 for "not drawn yet", so it's never written, and leave
    /// see-through ones, which aren't in that picture, alone.
    #[test]
    fn surfaces_know_what_is_not_there() {
        let surface = include_str!("nos_vertex_lit.wgsl");
        assert!(surface.contains("select(arrives, 1.0, arrives <= 0.0)"));
        assert!(include_str!("ambient_occlusion.wgsl").contains("occlusion.intensity), LEAST)"));
        assert!(surface.contains("(material.flags & FLAG_SEE_THROUGH) == 0u"));
        assert!(surface.contains(&format!("const FLAG_SEE_THROUGH: u32 = {}u;", super::super::FLAG_SEE_THROUGH)));
        assert!(include_str!("nos_cutout_shadow.wgsl").contains("out.normal = vec4<f32>(facing"), "the triangles' own normals");
    }
}
