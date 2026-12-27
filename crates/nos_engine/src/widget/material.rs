//! Widget materials: an Image widget whose picture is a material file of the kind Widget
//! (`widgets.set_image(image, "UI/Static.material.ron")`) is drawn with that material's
//! blocks ([`crate::material::graph::Compiled::widget_source`]): a colour and how solid it
//! is at each point of the widget, moving with time, times the widget's colour. Made again
//! as the file (or a parent or group of it) changes. Unreal: a UMG Image's brush set to a
//! material of the User Interface domain (`UImage::SetBrushFromMaterial`).

use bevy::{
    asset::{AssetId, LoadState},
    platform::collections::HashMap,
    prelude::*,
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderRef},
    ui::{UiMaterial, UiMaterialKey, UiMaterialPlugin},
};

use crate::{
    material::{MaterialAsset, MaterialFiles, MaterialKind},
    render::NosGraphValues,
};

/// Draws Image widgets showing a widget material's file.
pub(crate) struct WidgetMaterialPlugin;

impl Plugin for WidgetMaterialPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiMaterialPlugin::<WidgetMaterial>::default())
            .add_systems(
            PostUpdate,
            show_material_images.run_if(resource_exists::<Assets<MaterialAsset>>).after(super::build::show_widgets).before(bevy::ui::UiSystem::Prepare),
        );
    }
}

/// On an Image widget's part showing a material's file: which, and the widget's colour.
#[derive(Component, Clone, Debug)]
pub(crate) struct MaterialImage {
    pub(crate) path: String,
    /// sRGB, times what the material makes.
    pub(crate) tint: [f32; 4],
    /// Its file, while it's shown.
    file: Option<Handle<MaterialAsset>>,
    /// The shader key it was last made with, and why it can't be drawn (said once).
    made: Option<u64>,
    said: Option<String>,
}

impl MaterialImage {
    pub(crate) fn new(path: &str, tint: [f32; 4]) -> Self {
        Self { path: path.to_owned(), tint, file: None, made: None, said: None }
    }
}

/// What draws a widget material: its blocks' values, its textures (the first with its
/// sampler) and the widget's colour, as [`crate::material::graph::Compiled::widget_source`]
/// binds them.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(WidgetMaterialKey)]
pub(crate) struct WidgetMaterial {
    #[uniform(0)]
    values: NosGraphValues,
    #[texture(1)]
    #[sampler(2)]
    texture: Option<Handle<Image>>,
    #[texture(3)]
    second: Option<Handle<Image>>,
    #[texture(4)]
    third: Option<Handle<Image>>,
    /// Linear.
    #[uniform(5)]
    tint: Vec4,
    /// Its blocks' shader ([`widget_shader`]).
    key: u64,
}

/// Which shader a [`WidgetMaterial`] is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WidgetMaterialKey(u64);

impl From<&WidgetMaterial> for WidgetMaterialKey {
    fn from(material: &WidgetMaterial) -> Self {
        Self(material.key)
    }
}

impl UiMaterial for WidgetMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Default
    }

    /// With its blocks' own shader.
    fn specialize(descriptor: &mut RenderPipelineDescriptor, key: UiMaterialKey<Self>) {
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader = widget_shader(key.bind_group_data.0);
        }
    }
}

/// The handle of the shader for a widget material's blocks of `key`.
fn widget_shader(key: u64) -> Handle<Shader> {
    // (Ours alone: random, then the key.)
    Handle::Weak(AssetId::Uuid { uuid: bevy::asset::uuid::Uuid::from_u64_pair(0x6e6f_735f_7769_6467, key) })
}

/// Gives each Image widget showing a material's file its material, as the file is read and
/// again as it (or a parent or group of it) changes; one that isn't a widget material's,
/// or has a mistake in its blocks, shows nothing and says why once.
#[allow(clippy::too_many_arguments)]
fn show_material_images(
    mut commands: Commands,
    mut images: Query<(Entity, Mut<MaterialImage>, Option<&MaterialNode<WidgetMaterial>>)>,
    mut events: EventReader<AssetEvent<MaterialAsset>>,
    files_read: Option<Res<Assets<MaterialAsset>>>,
    files: Option<ResMut<MaterialFiles>>,
    server: Res<AssetServer>,
    mut materials: ResMut<Assets<WidgetMaterial>>,
    mut shaders: ResMut<Assets<Shader>>,
    mut made_shaders: Local<HashMap<u64, ()>>,
) {
    let changed = events.read().count() > 0;
    let (Some(files_read), Some(mut files)) = (files_read, files) else { return };
    for (entity, mut image, node) in &mut images {
        let path = image.path.clone();
        let file = image.file.get_or_insert_with(|| server.load(path)).clone();
        let waiting = image.made.is_none() && image.said.is_none();
        if !changed && !waiting && !image.is_added() {
            continue;
        }
        let Some(read) = files_read.get(&file) else {
            if matches!(server.get_load_state(&file), Some(LoadState::Failed(_))) && image.said.is_none() {
                warn!("Image widget: {} can't be read", image.path);
                image.said = Some("can't be read".into());
            }
            continue;
        };
        let Some((resolved, _)) = files.resolve(read, &image.path, &files_read, &server) else { continue };
        let material = resolved.material;
        let compiled = match material.kind {
            MaterialKind::Widget => material.compiled_graph().ok_or_else(|| "it has no blocks: it's made from them (Use Blocks in the Material tab)".to_owned()),
            other => Err(format!("it's a {} material, not a widget's", other.name().to_lowercase())),
        };
        let compiled = compiled.and_then(|compiled| match compiled.is_usable() {
            true => Ok(compiled),
            false => Err(format!("its blocks have a mistake ({})", compiled.trouble.iter().chain(compiled.mistakes.values().flatten()).next().cloned().unwrap_or_default())),
        });
        let compiled = match compiled {
            Ok(compiled) => compiled,
            Err(why) => {
                if image.said.as_ref() != Some(&why) {
                    warn!("Image widget showing {}: {why}; it shows nothing", image.path);
                    image.said = Some(why);
                }
                image.made = None;
                if node.is_some() {
                    commands.entity(entity).remove::<MaterialNode<WidgetMaterial>>();
                }
                continue;
            }
        };
        if made_shaders.insert(compiled.key, ()).is_none() {
            let name = format!("nos_engine/widget_material_{:016x}.wgsl", compiled.key);
            shaders.insert(widget_shader(compiled.key).id(), Shader::from_wgsl(compiled.widget_source(), name));
        }
        let texture = |nth: usize| compiled.textures.get(nth).cloned().flatten().map(|path| server.load(path));
        let [r, g, b, a] = image.tint;
        let tint = Color::srgba(r, g, b, a).to_linear();
        let drawn = WidgetMaterial {
            values: NosGraphValues { values: compiled.values.map(Vec4::from_array) },
            texture: texture(0),
            second: texture(1),
            third: texture(2),
            tint: Vec4::new(tint.red, tint.green, tint.blue, tint.alpha),
            key: compiled.key,
        };
        match node.and_then(|node| materials.get_mut(&node.0)) {
            Some(there) => *there = drawn,
            None => drop(commands.entity(entity).insert(MaterialNode(materials.add(drawn)))),
        }
        (image.made, image.said) = (Some(compiled.key), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::graph::{BlockKind, MaterialGraph};

    #[test]
    fn an_image_showing_a_widget_material_is_drawn_from_its_blocks() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::asset_plugin(), bevy::render::sync_world::SyncWorldPlugin)).init_asset::<Shader>().init_asset::<Image>();
        crate::material::build(&mut app);
        app.add_plugins(WidgetMaterialPlugin);
        let path = "UI/Band.material.ron";
        let image = app.world_mut().spawn((Node::default(), MaterialImage::new(path, [1.0, 0.5, 0.5, 1.0]))).id();
        app.update();
        let file = app.world().get::<MaterialImage>(image).unwrap().file.clone().expect("its file asked for");
        let put = |app: &mut App, material: &MaterialAsset| {
            app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(file.id(), material.clone());
            (0..3).for_each(|_| app.update());
        };
        // A colour fading across it.
        let mut blocks = MaterialGraph::new_of(MaterialKind::Widget);
        let uv = blocks.add(BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        let across = blocks.add(BlockKind::Code { code: "return uv.x;".into(), inputs: vec!["uv".into()], gives: crate::material::graph::Width::Number }, [0.0; 2]);
        (blocks.join(uv, 0, across, 0), blocks.join(across, 0, 0, 1));
        let material = MaterialAsset { kind: MaterialKind::Widget, graph: Some(blocks), ..default() };
        put(&mut app, &material);
        let node = app.world().get::<MaterialNode<WidgetMaterial>>(image).expect("drawn with its material").0.clone();
        let drawn = app.world().resource::<Assets<WidgetMaterial>>().get(&node).unwrap().clone();
        let tint = Color::srgba(1.0, 0.5, 0.5, 1.0).to_linear();
        assert_eq!(drawn.tint, Vec4::new(tint.red, tint.green, tint.blue, tint.alpha), "times the widget's colour");
        let shader = app.world().resource::<Assets<Shader>>().get(&widget_shader(drawn.key)).expect("its shader made").source.as_str().to_owned();
        assert!(shader.contains("uv.x") && shader.contains("UiVertexOutput"), "{shader}");
        // Another kind, or a mistake: shows nothing, and says why.
        put(&mut app, &MaterialAsset { kind: MaterialKind::Surface, ..material.clone() });
        assert!(app.world().get::<MaterialNode<WidgetMaterial>>(image).is_none());
        assert!(app.world().get::<MaterialImage>(image).unwrap().said.as_deref().is_some_and(|why| why.contains("surface material")));
        put(&mut app, &material);
        assert!(app.world().get::<MaterialNode<WidgetMaterial>>(image).is_some(), "put right: drawn again");
    }
}
