use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFilterMode, ImageLoader, ImageSampler},
    prelude::*,
    render::{
        mesh::{MeshPlugin, VertexAttributeValues},
        render_resource::{Extent3d, TextureDimension},
        view::VisibilityPlugin,
    },
    scene::ScenePlugin,
    state::app::StatesPlugin,
};

use super::{reimport::*, *};
use crate::{
    actor::ActorContext,
    level::{LevelObject, ObjectKind},
    models::{ModelLoaderPlugin, ModelsPlugin},
    render::{mipmap, NosRenderSettings},
    EngineMode,
};

#[test]
fn only_what_differs_is_written_and_nothing_means_no_file() {
    let folder = Folder::new("settings");
    let sofa = folder.0.join("Sofa.GLB");
    let mut model = ModelImport { scale: 0.01, ..default() };
    let save = |settings: ImportSettings| settings.save(&sofa).unwrap();
    save(ImportSettings::Model(model.clone()));
    assert_eq!(std::fs::read_to_string(settings_file(&sofa)).unwrap().split_whitespace().collect::<String>(), "(scale:0.01,)");
    model.textures.largest = 256;
    model.collision = ModelCollision::Hull;
    model.up_axis = UpAxis::Z;
    model.points = vec![ModelPoint { name: "Muzzle".into(), on: "Hand.R".into(), at: [0.0, 0.25, 0.0], turn: [0.0, 0.0, 90.0] }];
    model.events = vec![ClipEvent { name: "step".into(), clip: "Walk".into(), at: 0.25 }, ClipEvent { name: "start".into(), clip: "Walk".into(), at: 0.0 }];
    save(ImportSettings::Model(model.clone()));
    assert_eq!(ImportSettings::load(&sofa), Ok(ImportSettings::Model(model)), "read as written");
    assert!(sofa.with_file_name("Sofa.GLB.import.ron").is_file());
    save(ImportSettings::Model(default()));
    assert!(!settings_file(&sofa).exists(), "all as usual: no file");
    save(ImportSettings::Model(default()));
    assert_eq!(ImportSettings::load(&sofa), Ok(ImportSettings::Model(default())));
}

/// A sound's loop region, kept in its settings file and read again when that changes.
#[test]
fn a_sounds_loop_region_is_kept_and_read_again() {
    use crate::sound::{SoundFile, SoundLoader};
    let folder = Folder::new("sound_loop");
    let hum = folder.0.join("hum.wav");
    let region = |start, end| Some(LoopRegion { start, end });
    let settings = SoundImport { loop_region: region(0.25, 0.75), ..default() };
    ImportSettings::Sound(settings.clone()).save(&hum).unwrap();
    assert_eq!(std::fs::read_to_string(settings_file(&hum)).unwrap().split_whitespace().collect::<String>(), "(loop_region:Some((start:0.25,end:0.75,)),)");
    assert_eq!(ImportSettings::load(&hum), Ok(ImportSettings::Sound(settings)));
    // Half a second of a quiet tone: 22050 samples of one channel, 16 bits.
    let samples = vec![0u8; 44_100];
    let mut file = b"RIFF".to_vec();
    file.extend((36 + samples.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    file.extend(44_100u32.to_le_bytes());
    file.extend(88_200u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    std::fs::write(&hum, file).unwrap();
    let mut app = folder.app_with(|app: &mut App| {
        app.init_asset::<SoundFile>().register_asset_loader(SoundLoader);
    });
    let sound = server(&app).load::<SoundFile>("hum.wav");
    let read = |app: &mut App, why: &str, wanted: Option<LoopRegion>| until(app, why, |app| app.world().resource::<Assets<SoundFile>>().get(&sound).filter(|file| file.loop_region() == wanted).map(drop));
    read(&mut app, "not read with its region, cut at its end", region(0.25, 0.5));
    look_around(&mut app);
    folder.settings("hum.wav", "(loop_region: Some((start: 0.1, end: 0.2)))");
    read(&mut app, "its settings weren't read again", region(0.1, 0.2));
    look_around(&mut app);
    std::fs::remove_file(settings_file(&hum)).unwrap();
    read(&mut app, "without settings: all of it loops", None);
}

#[test]
fn what_cant_be_read_is_said() {
    let read = |asset: &str, text: &str| ImportSettings::from_text(asset, text);
    assert_eq!(read("a.png", "()"), Ok(ImportSettings::Texture(default())));
    assert!(read("a.png", "(\n  filterr: Smooth)").unwrap_err().contains("line 2"), "a typo isn't passed over");
    for scale in ["0.0", "-1.0", "NaN", "inf"] {
        assert!(read("a.glb", &format!("(scale: {scale})")).is_err(), "{scale}");
    }
    for points in ["(name: \"\")", "(on: \"Hand\")", "(name: \"a\", at: (NaN, 0, 0))", "(name: \"a\", where: 1)"] {
        assert!(read("a.glb", &format!("(points: [{points}])")).is_err(), "{points}");
    }
    for events in ["(name: \" \")", "(clip: \"Walk\")", "(name: \"a\", at: -0.1)", "(name: \"a\", at: NaN)", "(name: \"a\", frame: 1)"] {
        assert!(read("a.glb", &format!("(events: [{events}])")).is_err(), "{events}");
    }
    // As written before there were points, and before there were events.
    let before = ModelImport { scale: 0.01, collision: ModelCollision::Hull, ..default() };
    assert_eq!(read("a.glb", "(\n    scale: 0.01,\n    collision: Hull,\n)"), Ok(ImportSettings::Model(before)));
    // Every older choice reads as it did; the round ones are new.
    for (text, collision) in [("Triangles", ModelCollision::Triangles), ("Box", ModelCollision::Box), ("None", ModelCollision::None), ("Sphere", ModelCollision::Sphere), ("Capsule", ModelCollision::Capsule)] {
        let model = ModelImport { collision, ..default() };
        assert_eq!(read("a.glb", &format!("(collision: {text})")), Ok(ImportSettings::Model(model)), "{text}");
    }
    assert_eq!([ModelCollision::Triangles, ModelCollision::None].map(ModelCollision::is_simple), [false; 2]);
    let before = ModelImport { points: vec![ModelPoint { name: "Grip".into(), on: "Hand".into(), ..default() }], ..default() };
    assert_eq!(read("a.glb", "(\n    points: [(\n        name: \"Grip\",\n        on: \"Hand\",\n    )],\n)"), Ok(ImportSettings::Model(before)));
    for region in ["(start: 0.5, end: 0.5)", "(start: -1.0, end: 2.0)", "(start: 0.0, end: inf)", "(start: 1.0)"] {
        assert!(read("a.wav", &format!("(loop_region: Some({region}))")).is_err(), "{region}");
    }
    assert!(read("a.level.ron", "()").is_err());
    let kinds = ["a.png", "B.JPG", "c.gltf", "d.ogg", "e.wgsl", "f.data.ron", "g"].map(|name| ImportSettings::usual(name).is_some());
    assert_eq!(kinds, [true, true, true, true, false, false, false]);
    assert_eq!(asset_of_settings("Models/sofa.glb.import.ron"), Some("Models/sofa.glb"));
    assert_eq!([".import.ron", "sofa.glb", "é.ron"].map(asset_of_settings), [None; 3]);
}

#[test]
fn a_gltf_says_what_files_it_is_made_of() {
    let folder = Folder::new("gltf_files");
    let of = |uris: [&str; 3]| {
        let [data, one, two] = uris;
        let text = format!(r#"{{"buffers": [{{"uri": "{data}"}}], "images": [{{"uri": "{one}"}}, {{"uri": "{two}"}}, {{"bufferView": 0}}]}}"#);
        std::fs::write(folder.0.join("sofa.gltf"), text).unwrap();
        files_of_gltf(&folder.0.join("sofa.gltf"))
    };
    let named = |files: &[&str]| Ok(files.iter().map(|f| f.to_string()).collect::<Vec<_>>());
    assert_eq!(of(["sofa.bin", "Textures/red%20cloth.png", "Textures/red%20cloth.png"]), named(&["sofa.bin", "Textures/red cloth.png"]));
    assert_eq!(of(["data:application/octet-stream;base64,AAAA", "100%.png", "%C3%A9.png"]), named(&["100%.png", "é.png"]));
    for outside in ["../wood.png", "%2e%2e/wood.png", "C:/wood.png", "/wood.png", "https://a.example/wood.png", "a%5C..%5Cwood.png", ""] {
        assert!(of(["sofa.bin", outside, "a.png"]).is_err(), "{outside}");
    }
    std::fs::write(folder.0.join("broken.gltf"), "{").unwrap();
    assert!(files_of_gltf(&folder.0.join("broken.gltf")).is_err());
}

/// What a `.gltf` or a `.glb` names, wherever it is (Export Game follows these): only its
/// buffers' and pictures' files, not its materials' or nodes' names.
#[test]
fn a_model_names_its_buffers_and_pictures_only() {
    let json = r#"{"materials": [{"name": "wood.png"}], "buffers": [{"uri": "bed.bin"}],
        "images": [{"uri": "..\/Shared/wood%20dark.png"}, {"uri": "data:image/png;base64,AAAA"}, {"bufferView": 0}]}"#;
    let named = ["bed.bin".to_string(), "../Shared/wood dark.png".into()];
    assert_eq!(files_a_model_names("Bed.gltf", json.as_bytes()), Ok(named.to_vec()));
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(0u32.to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json.as_bytes());
    assert_eq!(files_a_model_names("Bed.GLB", &glb), Ok(named.to_vec()));
    assert!(files_a_model_names("bed.glb", b"not one").is_err() && files_a_model_names("bed.glb", &glb[..24]).is_err());
    assert!(files_a_model_names("bed.gltf", b"{").is_err());
}

/// A folder of files for one test, gone after it.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nos_import_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn picture(&self, name: &str, size: u32, red: u8) {
        let size = Extent3d { width: size, height: size, depth_or_array_layers: 1 };
        let format = TextureFormat::Rgba8UnormSrgb;
        let picture = Image::new_fill(size, TextureDimension::D2, &[red, 0, 0, 255], format, RenderAssetUsages::default());
        picture.try_into_dynamic().unwrap().into_rgb8().save(self.0.join(name)).unwrap();
    }

    /// A triangle `high`, with its corner on a named point.
    fn model(&self, name: &str, high: f32) {
        let corners = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, high, 0.5];
        let bytes: Vec<u8> = corners.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(self.0.join(name).with_extension("bin"), &bytes).unwrap();
        let data = std::path::Path::new(name).with_extension("bin");
        let text = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"Grip","mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "buffers":[{{"byteLength":{},"uri":{:?}}}],"bufferViews":[{{"buffer":0,"byteLength":{}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,{high},0.5]}}]}}"#,
            bytes.len(),
            data.to_string_lossy(),
            bytes.len()
        );
        std::fs::write(self.0.join(name), text).unwrap();
    }

    /// Settings of a file, as a person or the editor writes them.
    fn settings(&self, name: &str, text: &str) {
        std::fs::write(settings_file(&self.0.join(name)), text).unwrap();
    }

    /// An app that reads its files, and watches them as the editor does.
    fn app(&self) -> App {
        self.app_with(|_: &mut App| {})
    }

    fn app_with<M>(&self, more: impl bevy::app::Plugins<M>) -> App {
        use bevy::asset::io::AssetSourceBuilder;
        let mut app = App::new();
        // Bevy's own watcher (there when built together with the editor) leaves these
        // files alone, as in the editor.
        let folder = self.0.to_string_lossy();
        app.register_asset_source(AssetSourceId::Default, AssetSourceBuilder::platform_default(&folder, None).with_watcher(|_| None));
        let files = AssetPlugin { file_path: self.0.to_string_lossy().into_owned(), watch_for_changes_override: Some(true), ..default() };
        app.add_plugins((MinimalPlugins, files, TransformPlugin, StatesPlugin, ScenePlugin, MeshPlugin, VisibilityPlugin))
            .insert_state(EngineMode::Editing)
            .insert_resource(Reimports::of_folder(self.0.clone()))
            .add_plugins((ModelLoaderPlugin, ModelsPlugin, ImportPlugin))
            .register_type::<Visibility>()
            .register_type::<InheritedVisibility>()
            .register_type::<ViewVisibility>()
            .register_type::<bevy::render::primitives::Aabb>()
            .register_type::<Mesh3d>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .register_type::<MeshMaterial3d<StandardMaterial>>()
            .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
            .init_resource::<NosRenderSettings>();
        mipmap::prepare_for_tests(&mut app);
        app.add_plugins(more);
        app.finish();
        app
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn server(app: &App) -> AssetServer {
    app.world().resource::<AssetServer>().clone()
}

/// Frames go on until `there` gives something, at most ten seconds.
fn until<T>(app: &mut App, why: &str, mut there: impl FnMut(&mut App) -> Option<T>) -> T {
    for _ in 0..2000 {
        app.update();
        if let Some(found) = there(app) {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{why}");
}

/// What was said of files so far, and no more of it after.
fn said(app: &mut App) -> Vec<FileReimported> {
    app.world_mut().resource_mut::<Events<FileReimported>>().drain().collect()
}

fn until_said(app: &mut App, outcome: fn(&Reimported) -> bool, why: &str) -> FileReimported {
    until(app, why, |app| said(app).into_iter().find(|said| outcome(&said.outcome)))
}

/// Long enough for the files to have been looked at twice.
fn look_around(app: &mut App) {
    for _ in 0..260 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn prepared(app: &mut App, picture: &Handle<Image>) -> Image {
    until(app, "not loaded", |app| {
        let image = app.world().resource::<Assets<Image>>().get(picture)?;
        image.texture_descriptor.label.is_some().then(|| image.clone())
    })
}

fn near(image: &Image) -> Option<ImageFilterMode> {
    match &image.sampler {
        ImageSampler::Descriptor(sampler) => Some(sampler.mag_filter),
        ImageSampler::Default => None,
    }
}

#[test]
fn textures_are_shown_as_their_files_settings_say() {
    let folder = Folder::new("textures");
    for name in ["plain.png", "smooth.png", "small.png", "data.png", "one.png", "broken.png"] {
        folder.picture(name, 64, 100);
    }
    folder.picture("photo.jpg", 64, 100);
    folder.settings("smooth.png", "(filter: Smooth)");
    folder.settings("small.png", "(largest: 16)");
    folder.settings("data.png", "(holds: Data)");
    folder.settings("one.png", "(mipmaps: Off)");
    folder.settings("broken.png", "(largest: many)");
    let mut app = folder.app();
    let server = server(&app);
    let mut get = |name: &str| {
        let picture = server.load::<Image>(name.to_owned());
        let image = prepared(&mut app, &picture);
        let (size, levels) = (image.width(), image.texture_descriptor.mip_level_count);
        (size, levels, matches!(near(&image), Some(ImageFilterMode::Nearest)), image.texture_descriptor.format)
    };
    let srgb = TextureFormat::Rgba8UnormSrgb;
    assert_eq!(get("plain.png"), (64, 7, true, srgb), "as the project says");
    assert_eq!(get("photo.jpg"), (64, 7, true, srgb));
    assert_eq!(get("smooth.png"), (64, 7, false, srgb));
    assert_eq!(get("small.png"), (16, 5, true, srgb));
    assert_eq!(get("data.png"), (64, 7, true, TextureFormat::Rgba8Unorm));
    assert_eq!(get("one.png"), (64, 1, true, srgb));
    assert_eq!(get("broken.png"), (64, 7, true, srgb), "settings that can't be read: as usual");

    // Over a project that has neither.
    app.insert_resource(NosRenderSettings { force_nearest_textures: false, mipmaps: false, ..default() });
    folder.picture("own.png", 64, 100);
    folder.settings("own.png", "(filter: Blocky, mipmaps: On)");
    let own = server.load::<Image>("own.png");
    let own = prepared(&mut app, &own);
    assert!(matches!(near(&own), Some(ImageFilterMode::Nearest)) && own.texture_descriptor.mip_level_count == 7);
}

/// How high the model placed is, in the world, if it's there.
fn height(app: &mut App) -> Option<f32> {
    let world = app.world_mut();
    let mut parts = world.query::<(&Mesh3d, &GlobalTransform)>();
    let (mesh, at) = parts.iter(world).next()?;
    let mesh = world.resource::<Assets<Mesh>>().get(&mesh.0)?;
    let Some(VertexAttributeValues::Float32x3(corners)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    corners.iter().map(|corner| at.transform_point(Vec3::from(*corner)).y).reduce(f32::max)
}

fn until_high(app: &mut App, high: f32, why: &str) {
    until(app, why, |app| height(app).filter(|now| (now - high).abs() < 1e-4));
}

fn place(app: &mut App, name: &str) -> Entity {
    let scene = server(app).load::<Scene>(format!("{name}#Scene0"));
    let kind = ObjectKind::Model { path: name.into(), animated: false, autoplay: None };
    app.world_mut().spawn((SceneRoot(scene), LevelObject(kind), Transform::default(), Visibility::default())).id()
}

#[test]
fn a_models_size_and_up_axis_are_in_it_for_all_who_use_it() {
    let folder = Folder::new("models");
    folder.model("chair.gltf", 2.0);
    folder.settings("chair.gltf", "(scale: 0.5, up_axis: Z, collision: Box)");
    let mut app = folder.app();
    let chair = place(&mut app, "chair.gltf");
    // Its corner at (0, 2, 0.5) is up by 0.5 in a file with Z up, and all half as big.
    until_high(&mut app, 0.25, "not stood up");
    assert_eq!(*app.world().get::<Transform>(chair).unwrap(), Transform::default(), "the object's own is the person's");
    assert_eq!(app.world().resource::<ModelImports>().of("chair.gltf").collision, ModelCollision::Box);
    assert_eq!(app.world().resource::<ModelImports>().of("other.gltf"), default());
    let points = ActorContext { ecs: app.world_mut(), entity: chair }.transform().attach_points(chair);
    assert_eq!(points, ["Grip"], "not the node its size is in");
}

#[test]
fn a_file_put_in_place_of_another_is_seen_and_a_broken_or_deleted_one_changes_nothing() {
    let folder = Folder::new("reimport");
    folder.picture("wall.png", 8, 50);
    folder.model("post.gltf", 1.0);
    let mut app = folder.app();
    let wall = server(&app).load::<Image>("wall.png");
    prepared(&mut app, &wall);
    let post = place(&mut app, "post.gltf");
    until_high(&mut app, 1.0, "not loaded");
    look_around(&mut app);
    assert_eq!(said(&mut app), [], "nothing changed");

    // Renamed into its place, as many programs save.
    let red = |app: &App| app.world().resource::<Assets<Image>>().get(&wall).unwrap().data.as_ref().unwrap()[0];
    folder.picture("new.png", 8, 200);
    std::fs::rename(folder.0.join("new.png"), folder.0.join("wall.png")).unwrap();
    let read = until_said(&mut app, |o| *o == Reimported::Read, "a renamed file wasn't seen");
    assert_eq!((read.path.as_str(), read.asked, red(&app)), ("wall.png", false, 200));
    app.update();
    assert!(prepared(&mut app, &wall).texture_descriptor.mip_level_count == 4, "prepared again");

    // Half of it, as while it's being written: said, and the old one stays.
    let whole = std::fs::read(folder.0.join("wall.png")).unwrap();
    std::fs::write(folder.0.join("wall.png"), &whole[..whole.len() / 2]).unwrap();
    let broken = until_said(&mut app, |o| matches!(o, Reimported::Failed(_)), "a broken file wasn't said");
    assert_eq!((broken.path.as_str(), red(&app)), ("wall.png", 200));
    let Reimported::Failed(why) = broken.outcome else { panic!() };
    assert!(!why.is_empty() && !["wall.png", "Loader", "::"].iter().any(|word| why.contains(word)), "in plain words: {why}");
    folder.picture("wall.png", 8, 120);
    until_said(&mut app, |o| *o == Reimported::Read, "not tried again");
    assert_eq!(red(&app), 120);

    // Gone, then back.
    std::fs::remove_file(folder.0.join("wall.png")).unwrap();
    until_said(&mut app, |o| *o == Reimported::Deleted, "a deleted file wasn't said");
    assert_eq!(red(&app), 120);
    folder.picture("wall.png", 8, 30);
    until_said(&mut app, |o| *o == Reimported::Read, "not read as it came back");
    assert_eq!(red(&app), 30);

    // Its settings alone, and a model's: built anew, the object itself the same one.
    folder.settings("post.gltf", "(scale: 3.0)");
    until_high(&mut app, 3.0, "its settings weren't seen");
    assert!(app.world().get::<SceneRoot>(post).is_some());
    folder.model("post.gltf", 2.0);
    until_high(&mut app, 6.0, "the model wasn't seen");

    // Moved by a tool: nothing's said.
    look_around(&mut app);
    said(&mut app);
    std::fs::remove_file(folder.0.join("wall.png")).unwrap();
    app.world_mut().resource_mut::<Reimports>().is_gone("wall.png");
    look_around(&mut app);
    assert_eq!(said(&mut app), []);
}

#[test]
fn a_model_in_a_level_that_plays_waits_for_stop() {
    let folder = Folder::new("playing");
    folder.model("post.gltf", 1.0);
    folder.model("later.gltf", 1.0);
    folder.picture("wall.png", 8, 50);
    let mut app = folder.app();
    let wall = server(&app).load::<Image>("wall.png");
    let later = server(&app).load::<Scene>("later.gltf#Scene0"); // in a widget, say
    place(&mut app, "post.gltf");
    until_high(&mut app, 1.0, "not loaded");
    prepared(&mut app, &wall);
    look_around(&mut app);
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    said(&mut app);

    folder.model("post.gltf", 2.0);
    let waits = until_said(&mut app, |o| *o == Reimported::AfterStop, "not said that it waits");
    assert_eq!(waits.path, "post.gltf");
    assert!(reimport(app.world_mut(), "later.gltf") && !reimport(app.world_mut(), "unused.gltf"));
    until_said(&mut app, |o| *o == Reimported::Read, "one the level doesn't show is read at once");
    folder.picture("wall.png", 8, 99);
    assert_eq!(until_said(&mut app, |o| *o == Reimported::Read, "textures at once").path, "wall.png");
    assert_eq!(height(&mut app), Some(1.0), "as it was while playing");

    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
    until_high(&mut app, 2.0, "not read after Stop");
    drop(later);
}

#[test]
fn what_is_the_matter_with_points_is_said() {
    let point = |name: &str, on: &str| ModelPoint { name: name.into(), on: on.into(), ..default() };
    let points = [point("Muzzle", "Hand"), point("Seat", ""), point("Muzzle", ""), point("Hat", "Head"), point("Hand", "")];
    let parts = ["Armature", "Hand"].map(str::to_owned);
    let trouble = trouble_with(&points, &parts);
    assert_eq!(trouble, [None, None, Some(PointTrouble::Twice), Some(PointTrouble::PartGone), Some(PointTrouble::OverFiles)]);
    assert!(trouble[3].as_ref().unwrap().said(&points[3]).contains("is on \"Head\""));
}

/// Points come with the file, stay when it's read again, and count at once when a tool
/// changes them, which nothing is read again for.
#[test]
fn points_are_kept_with_a_model_and_count_at_once() {
    let folder = Folder::new("points");
    folder.model("post.gltf", 1.0);
    folder.settings("post.gltf", "(scale: 2.0, points: [(name: \"Top\", at: (0, 1, 0)), (name: \"Grip\", on: \"Grip\")])");
    let mut app = folder.app();
    let post = place(&mut app, "post.gltf");
    until_high(&mut app, 2.0, "not loaded");
    let points = |app: &mut App| ActorContext { ecs: app.world_mut(), entity: post }.transform().attach_points(post);
    let top = |app: &mut App| ActorContext { ecs: app.world_mut(), entity: post }.transform().attach_point(post, "Top").map(|at| at.translation);
    assert_eq!(points(&mut app), ["Grip", "Top"]);
    assert_eq!(top(&mut app), Some(Vec3::Y * 2.0));
    look_around(&mut app);
    folder.model("post.gltf", 1.5);
    until_high(&mut app, 3.0, "the new file wasn't read");
    assert_eq!(points(&mut app), ["Grip", "Top"], "kept");
    look_around(&mut app);
    said(&mut app);

    let ImportSettings::Model(before) = ImportSettings::load(&folder.0.join("post.gltf")).unwrap() else { panic!() };
    let now = ModelImport { points: vec![ModelPoint { name: "Top".into(), at: [0.0, 3.0, 0.0], ..default() }], ..before.clone() };
    assert!(before.reads_as(&now) && before.points != now.points);
    assert!(!before.reads_as(&ModelImport { scale: 1.0, ..now.clone() }));
    assert!(before.reads_as(&ModelImport { events: vec![default()], ..now.clone() }));
    ImportSettings::Model(now.clone()).save(&folder.0.join("post.gltf")).unwrap();
    points_changed(app.world_mut(), "post.gltf", &now.points);
    assert_eq!(top(&mut app), Some(Vec3::Y * 6.0), "its scale is still known");
    look_around(&mut app);
    assert_eq!(said(&mut app), [], "nothing was read again");
    // Another change is.
    folder.settings("post.gltf", "(points: [(name: \"Foot\")])");
    until_high(&mut app, 1.5, "not read again");
    assert_eq!(points(&mut app), ["Grip", "Foot"]);
}

/// A tool that asks for a model's clips has its file read once more: the level's stays as
/// it is, with its baked light, and so does its clip.
#[test]
fn a_file_asked_for_in_another_way_changes_nothing_in_the_level() {
    let folder = Folder::new("two_ways");
    moving(&folder, "post.gltf", 1.5, &["Swing"]);
    let mut app = folder.app_with((bevy::animation::AnimationPlugin, crate::anim::AnimPlugin));
    let post = place(&mut app, "post.gltf");
    until_high(&mut app, 1.5, "not loaded");
    look_around(&mut app);
    let parts = |app: &mut App| app.world().get::<Children>(post).map(|children| children.to_vec());
    let before = parts(&mut app);
    assert!(before.is_some());
    let file = server(&mut app).load::<bevy::gltf::Gltf>("post.gltf");
    until(&mut app, "its clips weren't read", |app| app.world().resource::<Assets<bevy::gltf::Gltf>>().get(&file).map(drop));
    look_around(&mut app);
    assert_eq!(parts(&mut app), before);
    // And a change of it is still seen.
    moving(&folder, "post.gltf", 3.0, &["Swing"]);
    until_high(&mut app, 3.0, "the new file wasn't read");
    until(&mut app, "its parts are the old ones", |app| (parts(app) != before).then_some(()));
}

#[test]
fn a_model_that_comes_later_is_shown() {
    let folder = Folder::new("later");
    let mut app = folder.app();
    place(&mut app, "missing.gltf");
    look_around(&mut app);
    assert_eq!(height(&mut app), None);
    folder.model("missing.gltf", 1.5);
    until_high(&mut app, 1.5, "not seen as it came");
}

/// A model `high` with clips of these names, two seconds long, that move its one part.
fn moving(folder: &Folder, name: &str, high: f32, clips: &[&str]) {
    folder.model(name, high);
    let file = folder.0.join(name);
    let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    // The corners' bytes are in the file's .bin, the keys' in the text: seconds 0 and 2, then two places.
    let keys: Vec<u8> = [0.0f32, 2.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(file.with_file_name("keys.bin"), &keys).unwrap();
    let put = |list: &mut serde_json::Value, more: serde_json::Value| list.as_array_mut().unwrap().extend(more.as_array().unwrap().clone());
    put(&mut json["buffers"], serde_json::json!([{"byteLength": keys.len(), "uri": "keys.bin"}]));
    put(&mut json["bufferViews"], serde_json::json!([{"buffer": 1, "byteLength": 8}, {"buffer": 1, "byteOffset": 8, "byteLength": 24}]));
    put(&mut json["accessors"], serde_json::json!([
        {"bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [2.0]},
        {"bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3"}
    ]));
    let clip = |name: &&str| serde_json::json!({"name": name, "samplers": [{"input": 1, "output": 2}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]});
    json["animations"] = clips.iter().map(clip).collect();
    std::fs::write(file, json.to_string()).unwrap();
}

/// A model that moves goes on with its clip, from where it is in it, when its file changes.
#[test]
fn an_animated_model_goes_on_with_its_clip() {
    use crate::anim::{AnimPlugin, AnimatedModel, AnimationLibrary, PlayAnimation};
    let folder = Folder::new("animated");
    moving(&folder, "walker.gltf", 1.0, &["Idle", "Walk"]);
    let mut app = folder.app_with((bevy::animation::AnimationPlugin, AnimPlugin));
    let model = server(&app).load::<bevy::gltf::Gltf>("walker.gltf");
    let kind = ObjectKind::Model { path: "walker.gltf".into(), animated: true, autoplay: None };
    let walker = app.world_mut().spawn((AnimatedModel::new(model), LevelObject(kind), Transform::default(), Visibility::default())).id();
    until_high(&mut app, 1.0, "not loaded");
    app.world_mut().entity_mut(walker).insert(PlayAnimation::looping("Walk"));
    // What it plays, and where it is in it.
    let playing = |app: &mut App| -> Option<(String, f32)> {
        let world = app.world();
        let library = world.get::<AnimationLibrary>(walker)?;
        let player = world.get::<AnimationPlayer>(library.player?)?;
        let name = |node| library.clips.iter().find(|(_, clip)| clip.node == node).map(|(name, _)| name.clone());
        let (node, clip) = player.playing_animations().min_by(|a, b| a.1.elapsed().total_cmp(&b.1.elapsed()))?;
        Some((name(*node)?, clip.seek_time()))
    };
    let at = until(&mut app, "not walking", |app| playing(app).filter(|(name, at)| name == "Walk" && *at > 0.8)).1;
    moving(&folder, "walker.gltf", 2.0, &["Idle", "Run", "Walk"]);
    assert!(reimport(app.world_mut(), "walker.gltf"));
    until(&mut app, "not built anew", |app| height(app).filter(|high| *high > 1.5));
    let (name, now) = until(&mut app, "not playing", playing);
    assert_eq!(name, "Walk", "not its first clip");
    assert!(now >= at || now < 0.5, "from where it was ({at}), or round again: {now}");
    assert_eq!(app.world().get::<AnimationLibrary>(walker).unwrap().clip_names(), ["Idle", "Run", "Walk"], "the new clip is there");

    // The clip is gone: its first one instead.
    moving(&folder, "walker.gltf", 3.0, &["Idle"]);
    assert!(reimport(app.world_mut(), "walker.gltf"));
    until(&mut app, "not built anew", |app| height(app).filter(|high| *high > 2.5));
    assert_eq!(until(&mut app, "not playing", playing).0, "Idle");
}

/// Light baked on what shows a texture is baked again when the texture changes, after
/// Stop if a level plays; nothing is baked for a texture nothing baked shows.
#[test]
fn light_is_baked_again_for_a_changed_texture() {
    use crate::{
        bake::{BakeCountdown, StaticGeometry},
        render::NosMaterial,
    };
    let folder = Folder::new("baked");
    folder.picture("wall.png", 4, 200);
    folder.picture("poster.png", 4, 200);
    let mut app = folder.app();
    app.init_resource::<BakeCountdown>();
    let pictures = ["wall.png", "poster.png"].map(|name| server(&app).load::<Image>(name));
    pictures.iter().for_each(|picture| drop(prepared(&mut app, picture)));
    let [wall, poster] = pictures.map(|picture| {
        let material = NosMaterial { texture: Some(picture), ..default() };
        MeshMaterial3d(app.world_mut().resource_mut::<Assets<NosMaterial>>().add(material))
    });
    app.world_mut().spawn((wall, StaticGeometry));
    app.world_mut().spawn(poster);
    let baked = |app: &App| app.world().resource::<BakeCountdown>().0.is_some();
    let change = |app: &mut App, name: &str| {
        folder.picture(name, 4, 50);
        assert!(reimport(app.world_mut(), name));
        until_said(app, |outcome| *outcome == Reimported::Read, "not read");
        (0..3).for_each(|_| app.update());
    };
    change(&mut app, "poster.png");
    assert!(!baked(&app), "its light isn't baked");
    change(&mut app, "wall.png");
    assert!(baked(&app));

    app.world_mut().resource_mut::<BakeCountdown>().0 = None;
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    change(&mut app, "wall.png");
    assert!(!baked(&app), "not while playing");
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
    until(&mut app, "not baked after Stop", |app| baked(app).then_some(()));
}

/// As a level opens: what's made of a texture has its file's settings too, though the
/// texture is there a frame before it's prepared.
#[test]
fn whats_made_of_a_texture_has_its_files_settings_as_it_first_loads() {
    use crate::render::{texture_layers::SurfaceLayers, NosMaterial};
    let folder = Folder::new("made_of");
    for name in ["brick.png", "leaf.png"] {
        folder.picture(name, 128, 200);
        folder.settings(name, "(filter: Smooth, largest: 64)");
    }
    let mut app = folder.app();
    let [brick, leaf] = ["brick.png", "leaf.png"].map(|name| server(&app).load::<Image>(name));
    let mut add = |material: NosMaterial| app.world_mut().resource_mut::<Assets<NosMaterial>>().add(material);
    let wall = add(NosMaterial { layers: Some(SurfaceLayers { textures: [Some(brick), None, None], ..default() }), ..default() });
    let bush = add(NosMaterial { texture: Some(leaf.clone()), full_texture_of: Some(leaf.clone()), ..default() });
    let shown = |app: &App| {
        let materials = app.world().resource::<Assets<NosMaterial>>();
        let layers = materials.get(&wall)?.layer_textures.clone()?;
        let full = materials.get(&bush)?.texture.clone().filter(|texture| *texture != leaf)?;
        Some([layers, full])
    };
    until(&mut app, "not made", |app| shown(app));
    (0..10).for_each(|_| app.update());
    for (what, picture) in ["layers", "full far away"].into_iter().zip(shown(&app).unwrap()) {
        let picture = app.world().resource::<Assets<Image>>().get(&picture).unwrap();
        assert_eq!(picture.size(), UVec2::splat(64), "{what}");
        assert!(matches!(near(picture), Some(ImageFilterMode::Linear)), "{what}");
    }
}

/// A file written right after it was read for a tool is seen too.
#[test]
fn a_change_right_after_reimport_is_seen() {
    let folder = Folder::new("right_after");
    folder.picture("wall.png", 8, 50);
    let mut app = folder.app();
    let wall = server(&app).load::<Image>("wall.png");
    prepared(&mut app, &wall);
    look_around(&mut app);
    folder.picture("wall.png", 8, 100);
    assert!(reimport(app.world_mut(), "wall.png"));
    until_said(&mut app, |o| *o == Reimported::Read, "not read");
    folder.picture("wall.png", 8, 150);
    until_said(&mut app, |o| *o == Reimported::Read, "the change after it wasn't seen");
    assert_eq!(app.world().resource::<Assets<Image>>().get(&wall).unwrap().data.as_ref().unwrap()[0], 150);
}

/// A clip baked into a sequence moves the model's parts whatever its size and up axis
/// were then and are now.
#[test]
fn a_baked_sequence_outlives_the_models_settings() {
    use crate::anim::{sequence::ActiveSequence, AnimPlugin, AnimatedModel, AnimationLibrary, SkeletonBakeJob};
    for (nth, [then, now]) in [["()", "(scale: 0.5, up_axis: Z)"], ["(scale: 0.5, up_axis: Z)", "()"]].into_iter().enumerate() {
        let folder = Folder::new(&format!("sequence{nth}"));
        moving(&folder, "walker.gltf", 1.0, &["Walk"]);
        folder.settings("walker.gltf", then);
        let mut app = folder.app_with((bevy::animation::AnimationPlugin, AnimPlugin));
        let model = server(&app).load::<bevy::gltf::Gltf>("walker.gltf");
        let kind = ObjectKind::Model { path: "walker.gltf".into(), animated: true, autoplay: None };
        let walker = app.world_mut().spawn((AnimatedModel::new(model), LevelObject(kind), Transform::default(), Visibility::default())).id();
        let job = until(&mut app, "no clip", |app| {
            let library = app.world().get::<AnimationLibrary>(walker)?;
            SkeletonBakeJob::start(library, "Walk", app.world().resource::<Assets<AnimationClip>>(), 10.0)
        });
        app.insert_resource(job);
        let sequence = until(&mut app, "not baked", |app| {
            let active = app.world().resource::<ActiveSequence>();
            (!active.sequence.tracks.is_empty()).then(|| active.sequence.clone())
        });
        assert!(sequence.tracks.iter().any(|track| track.target == ["Grip"]), "{:?}", sequence.tracks.iter().map(|t| &t.target).collect::<Vec<_>>());

        let was = app.world().get::<AnimationLibrary>(walker).unwrap().player;
        folder.settings("walker.gltf", now);
        assert!(reimport(app.world_mut(), "walker.gltf"));
        until(&mut app, "not built anew", |app| {
            let library = app.world().get::<AnimationLibrary>(walker)?;
            (library.player.is_some() && library.player != was).then_some(())
        });
        (0..5).for_each(|_| app.update());
        let world = app.world_mut();
        world.query::<&mut AnimationPlayer>().iter_mut(world).for_each(|mut player| {
            player.stop_all();
        });
        world.insert_resource(ActiveSequence { sequence, time: 1.0, scrubbed: true, ..default() });
        app.update();
        let world = app.world_mut();
        let grips: Vec<Vec3> = world.query::<(&Name, &Transform)>().iter(world).filter(|(name, _)| name.as_str() == "Grip").map(|(_, at)| at.translation).collect();
        assert!(!grips.is_empty() && grips.iter().all(|at| (at.x - 2.0).abs() < 0.2), "from {then} to {now}: {grips:?}");
    }
}
