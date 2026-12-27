//! The **level's light as every surface sees it** this frame: the sun, the light
//! from all around, the fog, and per vertex the dynamic lights and the
//! flashlight. Unreal: the view's uniform buffer, which every material reads.
//!
//! It changes as the sun or moon moves, as a light flickers or the flashlight
//! turns, often every frame, and it's the same for every [`NosMaterial`]: so it's
//! one small buffer every material has ([`LEVEL_LIGHT_BUFFER`]), written straight
//! to the graphics card each frame ([`LevelLight`], gathered by
//! [`super::sync_material_uniforms`]). In each material's own uniform it changed
//! every material every frame, and Bevy then prepared every material and sent
//! every mesh using one again (roadmap item 47). A material lit by a light of its
//! own ([`super::OwnLight`]) has that light in its own uniform instead.

use bevy::{
    asset::weak_handle,
    prelude::*,
    render::{
        render_asset::RenderAssets,
        render_resource::{encase, BufferUsages},
        renderer::RenderQueue,
        storage::{GpuShaderStorageBuffer, ShaderStorageBuffer},
        Extract, Render, RenderApp, RenderSet,
    },
};

use super::NosLevelLight;
#[cfg(doc)]
use super::NosMaterial;

/// What the shaders read of the level's light, shared by every [`NosMaterial`]
/// (`level_light` in `nos_vertex_lit.wgsl`). Never changed as an asset: materials
/// would keep the old buffer.
pub(super) const LEVEL_LIGHT_BUFFER: Handle<ShaderStorageBuffer> = weak_handle!("3f6b0d52-9a1e-4c7b-b8e4-6d2c91a05f17");

/// The level's light this frame, as every surface sees it ([`NosLevelLight`]):
/// gathered by the engine each frame, read by tools and tests; changing it by hand
/// lasts until the next frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct LevelLight(pub NosLevelLight);

pub(super) struct LevelLightPlugin;

impl Plugin for LevelLightPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LevelLight>();
        if let Some(mut buffers) = app.world_mut().get_resource_mut::<Assets<ShaderStorageBuffer>>() {
            let mut buffer = ShaderStorageBuffer::new(&bytes_of(&NosLevelLight::default()), default());
            // Written to every frame.
            buffer.buffer_description.usage |= BufferUsages::COPY_DST;
            buffers.insert(&LEVEL_LIGHT_BUFFER, buffer);
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<Extracted>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(Render, write.in_set(RenderSet::PrepareResources));
    }
}

/// The buffer's bytes, laid out as WGSL's storage buffers are.
pub(super) fn bytes_of(light: &NosLevelLight) -> Vec<u8> {
    let mut buffer = encase::StorageBuffer::new(Vec::new());
    buffer.write(light).expect("a fixed size");
    buffer.into_inner()
}

/// The bytes to write this frame: every frame (a few hundred), so a buffer prepared
/// again never shows the defaults until the light next changes.
#[derive(Resource, Default)]
struct Extracted(Vec<u8>);

fn extract(light: Extract<Res<LevelLight>>, mut extracted: ResMut<Extracted>) {
    extracted.0 = bytes_of(&light.0);
}

fn write(extracted: Res<Extracted>, buffers: Res<RenderAssets<GpuShaderStorageBuffer>>, queue: Res<RenderQueue>) {
    if let Some(buffer) = buffers.get(&LEVEL_LIGHT_BUFFER) {
        queue.write_buffer(&buffer.buffer, 0, &extracted.0);
    }
}
