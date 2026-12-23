//! Loading models: Bevy's glTF loader, with what Blender's files have and it
//! leaves out, and models whose file changes while the editor runs.

mod listed_copies;
mod placed;

pub(crate) use listed_copies::text_of_model;

use bevy::{
    asset::{
        io::{Reader, SliceReader},
        AssetLoader, LoadContext,
    },
    gltf::{
        Gltf, GltfError, GltfExtras, GltfLoader, GltfLoaderSettings, GltfMaterialExtras, GltfMaterialName, GltfMesh,
        GltfMeshExtras, GltfNode, GltfPrimitive, GltfSceneExtras, GltfSkin,
    },
    image::CompressedImageFormats,
    platform::collections::HashSet,
    prelude::*,
    render::renderer::RenderDevice,
};

use crate::{
    anim::{AnimatedModel, AnimationLibrary},
    bake::{BakeCountdown, StaticGeometry},
    import::{self, reimport::{HearAnswers, Reimports}, ImportSettings, ModelImports},
    render::texture_layers::SECOND_COLORS,
};

/// In the place of Bevy's `GltfPlugin`, doing what it does (recheck on upgrade),
/// with [`ModelLoader`] as the loader. Added beside it, Bevy would warn of two
/// loaders for the same files every time.
pub struct ModelLoaderPlugin;

impl Plugin for ModelLoaderPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<GltfExtras>()
            .register_type::<GltfSceneExtras>()
            .register_type::<GltfMeshExtras>()
            .register_type::<GltfMaterialExtras>()
            .register_type::<GltfMaterialName>()
            .init_asset::<Gltf>()
            .init_asset::<GltfNode>()
            .init_asset::<GltfPrimitive>()
            .init_asset::<GltfMesh>()
            .init_asset::<GltfSkin>()
            .init_resource::<ModelImports>()
            .preregister_asset_loader::<ModelLoader>(&["gltf", "glb"]);
    }

    fn finish(&self, app: &mut App) {
        let supported_compressed_formats = match app.world().get_resource::<RenderDevice>() {
            Some(device) => CompressedImageFormats::from_features(device.features()),
            None => CompressedImageFormats::NONE,
        };
        // The glTF crate gives its name without the `_`; with it too, in case it stops.
        let names = [SECOND_COLORS_NAME, &SECOND_COLORS_NAME[1..]];
        let custom_vertex_attributes = names.map(|name| (name.into(), SECOND_COLORS)).into_iter().collect();
        let imports = app.world_mut().get_resource_or_init::<ModelImports>().clone();
        app.register_asset_loader(ModelLoader(GltfLoader { supported_compressed_formats, custom_vertex_attributes }, imports));
    }
}

/// The name Bevy's loader finds a model's second Colour Attribute by (it reads
/// others than glTF's own only with a `_` in front): as long as `COLOR_1`.
const SECOND_COLORS_NAME: &str = "_COLOR1";

/// Bevy's glTF loader, also reading a model's second Colour Attribute
/// ([`SECOND_COLORS`]), where Blender's exporter puts the painted one unless the
/// material's nodes use it, and copies written as a list ([`listed_copies`]); with
/// the file's import settings ([`crate::import`]): its size and which way is up here,
/// the others where they're needed, from [`ModelImports`].
struct ModelLoader(GltfLoader, ModelImports);

impl AssetLoader for ModelLoader {
    type Asset = Gltf;
    type Settings = GltfLoaderSettings;
    type Error = GltfError;

    async fn load(&self, reader: &mut dyn Reader, settings: &Self::Settings, context: &mut LoadContext<'_>) -> Result<Gltf, GltfError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        name_second_colors(&mut bytes);
        let bytes = listed_copies::written_out(bytes, context).await;
        let model = match import::while_loading(context).await {
            Some(ImportSettings::Model(model)) => model,
            _ => default(),
        };
        if !model.points.is_empty() {
            let file = context.path().to_string_lossy().replace('\\', "/");
            let trouble = import::trouble_with(&model.points, &placed::names_of_parts(&bytes));
            for (point, trouble) in model.points.iter().zip(trouble).filter_map(|(point, trouble)| Some((point, trouble?))) {
                let said = trouble.said(point);
                match trouble {
                    import::PointTrouble::OverFiles => info!("{file}: {said}"),
                    _ => warn!("{file}: {said}"),
                }
            }
        }
        if !model.events.is_empty() {
            let file = context.path().to_string_lossy().replace('\\', "/");
            let trouble = import::trouble_with_events(&model.events, &placed::clips_of(&bytes));
            for (event, trouble) in model.events.iter().zip(trouble) {
                trouble.into_iter().for_each(|trouble| warn!("{file}: {}", trouble.said(event)));
            }
        }
        let bytes = placed::placed(bytes, &model);
        // Before its textures and meshes are there to ask for them.
        self.1.remember(context.asset_path(), &model);
        self.0.load(&mut SliceReader::new(&bytes), settings, context).await
    }

    fn extensions(&self) -> &[&str] {
        self.0.extensions()
    }
}

/// Renames `COLOR_1` in a model's file (`.glb`, or `.gltf` text) so that Bevy
/// reads it. The same length, so nothing moves.
fn name_second_colors(file: &mut [u8]) {
    // A .glb: 12 bytes of header, then its text's length, 4 bytes, the text.
    let text = if file.starts_with(b"glTF") {
        let length = file.get(12..16).map_or(0, |l| u32::from_le_bytes([l[0], l[1], l[2], l[3]]) as usize);
        file.get_mut(20..).and_then(|rest| rest.get_mut(..length))
    } else {
        Some(file)
    };
    let Some(text) = text else { return };
    const KEY: &[u8] = b"\"COLOR_1\"";
    let mut at = 0;
    while let Some(found) = text[at..].windows(KEY.len()).position(|w| w == KEY) {
        let start = at + found;
        at = start + KEY.len();
        // An attribute's number, not a thing named so.
        let mut after = text[at..].iter().filter(|c| !c.is_ascii_whitespace());
        if after.next() == Some(&b':') && after.next().is_some_and(u8::is_ascii_digit) {
            text[start + 1..at - 1].copy_from_slice(SECOND_COLORS_NAME.as_bytes());
        }
    }
}

pub struct ModelsPlugin;

impl Plugin for ModelsPlugin {
    fn build(&self, app: &mut App) {
        // (Before it's known to be read.)
        app.add_systems(Update, build_changed_models.before(HearAnswers));
    }
}

/// A model's file changed (exported again from Blender, in the editor): what's
/// placed of it is built anew, as a whole, and its light is baked again.
/// Bevy only changes its meshes where they are, so copies (baked ones) would
/// stay old and new parts wouldn't come. An animated one goes on with the clip it
/// plays, where it is in it. Not one that was only read once more as something asked for
/// it in another way (its clips, in a tool): that changed nothing.
#[allow(clippy::type_complexity)]
fn build_changed_models(
    mut commands: Commands,
    mut events: EventReader<AssetEvent<Scene>>,
    mut models: Query<(Entity, &mut SceneRoot, Has<StaticGeometry>, Has<AnimatedModel>, Option<&AnimationLibrary>)>,
    players: Query<&AnimationPlayer>,
    bake: Option<ResMut<BakeCountdown>>,
    server: Res<AssetServer>,
    reimports: Option<Res<Reimports>>,
) {
    if !server.watching_for_changes() {
        events.clear();
        return;
    }
    let is_new = |id: &AssetId<Scene>| reimports.as_ref().is_none_or(|files| files.was_read_again(&server, id.untyped()));
    let changed: HashSet<AssetId<Scene>> =
        events.read().filter_map(|e| if let AssetEvent::Modified { id } = e { Some(*id).filter(is_new) } else { None }).collect();
    if changed.is_empty() {
        return;
    }
    let mut any_static = false;
    for (entity, mut model, is_static, animated, library) in &mut models {
        if changed.contains(&model.0.id()) {
            any_static |= is_static;
            if let Some(library) = library.filter(|_| animated) {
                // Its clips are found anew too, among what the file has now, and it's
                // built as they are (`anim::instantiate_animated_models`).
                if let Some(going_on) = library.playing(&players) {
                    commands.entity(entity).insert(going_on);
                }
                commands.entity(entity).remove::<AnimationLibrary>();
            } else {
                // Bevy builds a scene again when its component changes.
                model.set_changed();
            }
        }
    }
    if let Some(mut bake) = bake.filter(|_| any_static) {
        bake.0 = Some(20);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        render::{
            mesh::{MeshPlugin, VertexAttributeValues},
            view::VisibilityPlugin,
        },
        scene::ScenePlugin,
    };

    #[test]
    fn only_the_attribute_is_renamed() {
        let text = r#"{"attributes":{"COLOR_0":3,"COLOR_1" : 4},"name":"COLOR_1","extras":{"COLOR_1":"red"}}"#;
        let renamed = r#"{"attributes":{"COLOR_0":3,"_COLOR1" : 4},"name":"COLOR_1","extras":{"COLOR_1":"red"}}"#;
        let mut gltf = text.as_bytes().to_vec();
        name_second_colors(&mut gltf);
        assert_eq!(gltf, renamed.as_bytes());

        let glb = |text: &str, length: u32| {
            let pixels = b"\"COLOR_1\":4";
            [b"glTF\x02\0\0\0\0\0\0\0", &length.to_le_bytes()[..], b"JSON", text.as_bytes(), pixels].concat()
        };
        let length = text.len() as u32;
        let mut file = glb(text, length);
        name_second_colors(&mut file);
        assert_eq!(file, glb(renamed, length), "only its text, not its data");
        for mut broken in [glb(text, u32::MAX), b"glTF".to_vec(), vec![]] {
            let before = broken.clone();
            name_second_colors(&mut broken);
            assert_eq!(broken, before, "left to Bevy's loader to refuse");
        }
    }

    /// A triangle with a white and a red Colour Attribute, as Blender writes one
    /// that's painted but not used by its material: its text and its data.
    fn painted_triangle() -> (String, Vec<u8>) {
        let floats = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|v| v.to_le_bytes());
        let white = [255u8; 12];
        let red = [65535u16, 0, 0, 65535].repeat(3).into_iter().flat_map(|v| v.to_le_bytes());
        let bytes: Vec<u8> = floats.chain(white).chain(red).collect();
        let text = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"COLOR_0":1,"COLOR_1":2}}}}]}}],
            "buffers":[{{"byteLength":{},"uri":"ground.bin"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":12}},{{"buffer":0,"byteOffset":48,"byteLength":24}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
            {{"bufferView":1,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"}},
            {{"bufferView":2,"componentType":5123,"normalized":true,"count":3,"type":"VEC4"}}]}}"#,
            bytes.len()
        );
        (text, bytes)
    }

    /// With that triangle placed, its files in `folder`.
    fn app_with_a_model(folder: &std::path::Path, watched: bool) -> (App, Entity) {
        std::fs::create_dir_all(folder).unwrap();
        let (text, bytes) = painted_triangle();
        std::fs::write(folder.join("ground.gltf"), text).unwrap();
        std::fs::write(folder.join("ground.bin"), bytes).unwrap();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(watched), ..default() },
            TransformPlugin,
            ScenePlugin,
            MeshPlugin,
            VisibilityPlugin,
            ModelLoaderPlugin,
            ModelsPlugin,
        ))
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<bevy::render::primitives::Aabb>()
        .register_type::<Mesh3d>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>()
        .register_type::<MeshMaterial3d<StandardMaterial>>()
        .init_resource::<BakeCountdown>();
        app.finish();
        let server = app.world().resource::<AssetServer>().clone();
        let scene = server.load::<Scene>("ground.gltf#Scene0");
        let root = app.world_mut().spawn((SceneRoot(scene), StaticGeometry)).id();
        (app, root)
    }

    /// The part of the model there is, once it's another than `not`.
    fn part(app: &mut App, not: Option<Entity>) -> Entity {
        for _ in 0..400 {
            app.update();
            let found = app.world_mut().query_filtered::<Entity, With<Mesh3d>>().iter(app.world()).find(|e| Some(*e) != not);
            if let Some(found) = found {
                return found;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the model isn't there");
    }

    #[test]
    fn a_second_colour_attribute_is_loaded_and_a_changed_file_builds_the_model_anew() {
        let folder = std::env::temp_dir().join(format!("nos_models_{}", std::process::id()));
        let (mut app, root) = app_with_a_model(&folder, true);
        let first = part(&mut app, None);
        let mesh = app.world().get::<Mesh3d>(first).unwrap().0.clone();
        let mesh = app.world().resource::<Assets<Mesh>>().get(&mesh).unwrap();
        let Some(VertexAttributeValues::Unorm16x4(second)) = mesh.attribute(SECOND_COLORS) else { panic!("not read") };
        assert_eq!(second[2], [65535, 0, 0, 65535]);
        assert_eq!(app.world().resource::<BakeCountdown>().0, None);

        app.world().resource::<AssetServer>().reload("ground.gltf");
        part(&mut app, Some(first));
        app.update();
        let parts: Vec<Entity> = app.world_mut().query_filtered::<Entity, With<Mesh3d>>().iter(app.world()).collect();
        assert!(parts.len() == 1 && parts[0] != first, "one model, not the old one: {parts:?}");
        assert!(app.world().get_entity(root).is_ok());
        assert_eq!(app.world().resource::<BakeCountdown>().0, Some(20), "its light is baked again");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A model whose file has a part named as collision (`UCX_`, as Blender names it from
    /// its object) has that part taken out of what's drawn as it's placed; the other stays.
    #[test]
    fn a_part_named_as_collision_is_not_drawn() {
        use crate::{import::ModelCollision, physics::{CollisionPart, SolidAsParts}};
        let folder = std::env::temp_dir().join(format!("nos_models_collision_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let floats: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let text = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],
            "nodes":[{{"name":"Seat","mesh":0}},{{"name":"UCX_Seat","mesh":1}}],
            "meshes":[{{"name":"Seat","primitives":[{{"attributes":{{"POSITION":0}}}}]}},{{"name":"Cube.001","primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "buffers":[{{"byteLength":{},"uri":"seat.bin"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,1]}}]}}"#,
            floats.len()
        );
        std::fs::write(folder.join("seat.gltf"), text).unwrap();
        std::fs::write(folder.join("seat.bin"), floats).unwrap();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin { file_path: folder.to_string_lossy().into_owned(), ..default() },
            TransformPlugin,
            ScenePlugin,
            MeshPlugin,
            VisibilityPlugin,
            ModelLoaderPlugin,
            ModelsPlugin,
        ))
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<bevy::render::primitives::Aabb>()
        .register_type::<Mesh3d>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>()
        .register_type::<MeshMaterial3d<StandardMaterial>>()
        .init_resource::<BakeCountdown>()
        .add_observer(crate::physics::on_scene_ready);
        app.finish();
        let scene = app.world().resource::<AssetServer>().load::<Scene>("seat.gltf#Scene0");
        let root = app.world_mut().spawn(SceneRoot(scene)).id();
        let seat = part(&mut app, None);
        app.update();
        let world = app.world_mut();
        let drawn: Vec<Entity> = world.query_filtered::<Entity, With<Mesh3d>>().iter(world).collect();
        let parts: Vec<CollisionPart> = world.query::<&CollisionPart>().iter(world).cloned().collect();
        assert_eq!(drawn, [seat]);
        assert_eq!(parts.iter().map(|part| part.shape).collect::<Vec<_>>(), [ModelCollision::Hull]);
        assert!(world.get::<SolidAsParts>(root).is_some());
        let _ = std::fs::remove_dir_all(folder);
    }

    /// In a game, where files aren't watched, a file that's read again leaves
    /// what's placed alone.
    #[test]
    fn without_watching_files_nothing_is_built_anew() {
        let folder = std::env::temp_dir().join(format!("nos_models_game_{}", std::process::id()));
        let (mut app, _) = app_with_a_model(&folder, false);
        let server = app.world().resource::<AssetServer>().clone();
        // The whole file too: without watching, only what's in use itself is read again.
        let _file = server.load::<Gltf>("ground.gltf");
        let first = part(&mut app, None);
        let mut reader = app.world().resource::<Events<AssetEvent<Scene>>>().get_cursor_current();
        server.reload("ground.gltf");
        let read_again = (0..400).any(|_| {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(5));
            let events = app.world().resource::<Events<AssetEvent<Scene>>>();
            reader.read(events).any(|e| matches!(e, AssetEvent::Modified { .. }))
        });
        assert!(read_again);
        (0..3).for_each(|_| app.update());
        assert!(app.world().get_entity(first).is_ok(), "the same one");
        assert_eq!(app.world().resource::<BakeCountdown>().0, None);
        let _ = std::fs::remove_dir_all(folder);
    }
}
