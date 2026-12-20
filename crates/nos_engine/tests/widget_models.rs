//! 3D models in widgets (`widget::model`) drawn for real ([`drawing`]): what they
//! show, and that nothing passes between them and the level.

mod drawing;

use std::path::{Path, PathBuf};

use bevy::{asset::io::embedded::EmbeddedAssetRegistry, prelude::*};
use drawing::Drawing;
use nos_engine::{
    anim::{AnimPlugin, AnimatedModel, AnimationLibrary},
    level::{LevelObject, ObjectKind},
    pause::{set_held, set_paused, PausePlugin},
    prelude::*,
    render::{lighting::LightingMethodOverride, NosRenderTarget},
    widget::{Anchor, Element, ElementKind, ElementOf, Length, ModelView, PanelRoot, ScreenRoot, WidgetElement, WidgetPlugin, WidgetType},
};

const SCREEN: UVec2 = UVec2::new(320, 240);
const SIGN: &str = "embedded://things/sign.gltf";
const METHODS: [LightingMethod; 2] = [LightingMethod::PerVertex, LightingMethod::PerPixel];

/// A sign twice as wide as high, red in front (+Z), green behind, with a lamp and a
/// camera of its file's own in it, and two clips of a second: Side has it 0.15 to the
/// right (a quarter of its width) all the time, Back far behind where it's at rest.
fn sign() -> String {
    let side = |z: f32, right: f32| [[-right, -0.5, z], [right, -0.5, z], [right, 0.5, z], [-right, 0.5, z]];
    let floats = |corners: &[[f32; 3]]| corners.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let bytes = [
        floats(&side(0.05, 1.0)),
        floats(&side(-0.05, -1.0)),
        floats(&[[0.0, 0.0, 1.0]; 4]),
        floats(&[[0.0, 0.0, -1.0]; 4]),
        [0u16, 1, 2, 0, 2, 3].iter().flat_map(|v| v.to_le_bytes()).collect(),
        [0.0f32, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect(),
        floats(&[[5.15, 3.0, -2.0]; 2]),
        floats(&[[5.0, 3.0, -4.0]; 2]),
    ]
    .concat();
    let view = |at: usize, length: usize| format!(r#"{{"buffer":0,"byteOffset":{at},"byteLength":{length}}}"#);
    let spots = |view: usize, z: f32| {
        format!(r#"{{"bufferView":{view},"componentType":5126,"count":4,"type":"VEC3","min":[-1,-0.5,{z}],"max":[1,0.5,{z}]}}"#)
    };
    let normals = |view: usize| format!(r#"{{"bufferView":{view},"componentType":5126,"count":4,"type":"VEC3"}}"#);
    let paint = |r: f32, g: f32| {
        // See-through in the file's numbers but opaque: still solid.
        format!(r#"{{"pbrMetallicRoughness":{{"baseColorFactor":[{r},{g},0,0.2],"metallicFactor":0,"roughnessFactor":1}}}}"#)
    };
    let clip = |name: &str, to: usize| {
        let channel = r#"{"sampler":0,"target":{"node":0,"path":"translation"}}"#;
        format!(r#"{{"name":"{name}","samplers":[{{"input":5,"output":{to}}}],"channels":[{channel}]}}"#)
    };
    format!(
        r#"{{"asset":{{"version":"2.0"}},"extensionsUsed":["KHR_lights_punctual"],
        "extensions":{{"KHR_lights_punctual":{{"lights":[{{"type":"point","intensity":5000000}}]}}}},
        "cameras":[{{"type":"perspective","perspective":{{"yfov":1,"znear":0.1}}}}],
        "scene":0,"scenes":[{{"nodes":[0,1]}}],
        "nodes":[{{"mesh":0,"translation":[5,3,-2],"scale":[0.3,0.3,0.3]}},{{"camera":0,"extensions":{{"KHR_lights_punctual":{{"light":0}}}}}}],
        "materials":[{},{}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":2}},"indices":4,"material":0}},{{"attributes":{{"POSITION":1,"NORMAL":3}},"indices":4,"material":1}}]}}],
        "buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{}"}}],
        "animations":[{},{}],
        "bufferViews":[{},{},{},{},{},{},{},{}],
        "accessors":[{},{},{},{},{{"bufferView":4,"componentType":5123,"count":6,"type":"SCALAR"}},
            {{"bufferView":5,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}},
            {{"bufferView":6,"componentType":5126,"count":2,"type":"VEC3"}},{{"bufferView":7,"componentType":5126,"count":2,"type":"VEC3"}}]}}"#,
        paint(0.8, 0.0),
        paint(0.0, 0.8),
        bytes.len(),
        base64(&bytes),
        clip("Side", 6),
        clip("Back", 7),
        view(0, 48),
        view(48, 48),
        view(96, 48),
        view(144, 48),
        view(192, 12),
        view(204, 8),
        view(212, 24),
        view(236, 24),
        spots(0, 0.05),
        spots(1, -0.05),
        normals(2),
        normals(3)
    )
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let bits = three.iter().enumerate().fold(0, |bits, (i, b)| bits | (*b as usize) << (16 - 8 * i));
        text.extend((0..4).map(|i| if i <= three.len() { LETTERS[bits >> (18 - 6 * i) & 63] as char } else { '=' }));
    }
    text
}

/// An element moved a little to the side and back, every frame.
#[derive(Component)]
struct Restless;

/// An element whose size is another one every frame.
#[derive(Component)]
struct Growing;

/// As game code does it in its tick: what shows their widget is made anew each time.
fn change_every_frame(mut moved: Query<&mut WidgetElement, With<Restless>>, mut sized: Query<&mut WidgetElement, (With<Growing>, Without<Restless>)>) {
    for mut element in &mut moved {
        element.0.layout.offset[0] = (element.0.layout.offset[0] + 1.0) % 7.0;
    }
    for mut element in &mut sized {
        let Length::Px(size) = element.0.layout.width else { continue };
        let size = if size >= 79.0 { 60.0 } else { size + 2.0 };
        (element.0.layout.width, element.0.layout.height) = (Length::Px(size), Length::Px(size));
    }
}

struct Stand {
    view: Drawing,
    root: Entity,
}

fn plain() -> NosEnvironment {
    NosEnvironment { color_levels: 0.0, dither: false, ..default() }
}

/// A screen of 320 by 240, black, with an empty widget on it.
fn stand(environment: NosEnvironment, method: LightingMethod) -> Stand {
    let mut view = Drawing::with(environment, |app| {
        app.add_plugins((WidgetPlugin, AnimPlugin, PausePlugin)).insert_state(EngineMode::Playing).add_systems(Update, change_every_frame);
    });
    let app = &mut view.app;
    let files = app.world().resource::<EmbeddedAssetRegistry>();
    files.insert_asset(PathBuf::from("sign.gltf"), Path::new("things/sign.gltf"), sign().into_bytes());
    app.insert_resource(LightingMethodOverride(Some(method)));
    app.update();
    app.world_mut().resource_mut::<NosRenderTarget>().shown_at = SCREEN;
    let root = app.world_mut().spawn((WidgetElement(Element::new("Root", ElementKind::Canvas)), ScreenRoot { z_order: 0 })).id();
    Stand { view, root }
}

impl Stand {
    /// A model element of `size` design pixels (twice as many on this screen)
    /// in the middle, seen from the front.
    fn model(&mut self, size: [f32; 2], model: &str) -> Entity {
        let mut element = Element::new("Model", WidgetType::Model.kind());
        element.layout.anchor = Anchor::Centre;
        (element.layout.width, element.layout.height) = (Length::Px(size[0]), Length::Px(size[1]));
        let view = ModelView { model: model.into(), seen_from: [0.0, 0.0], ..default() };
        self.view.app.world_mut().spawn((WidgetElement(element), ElementOf(self.root), view)).id()
    }

    fn change(&mut self, element: Entity, change: impl FnOnce(&mut ModelView)) {
        change(&mut self.view.app.world_mut().get_mut::<ModelView>(element).unwrap());
    }

    /// The cameras drawing models, and whether each is drawing now.
    fn cameras(&mut self) -> Vec<bool> {
        let mut cameras = self.view.app.world_mut().query_filtered::<&Camera, With<Camera3d>>();
        cameras.iter(self.view.app.world()).filter(|c| c.order == 4).map(|c| c.is_active).collect()
    }

    fn frames(&mut self, count: u32) {
        (0..count).for_each(|_| self.view.app.update());
    }

    /// Goes on until a model is being drawn.
    fn until_drawn(&mut self) {
        for _ in 0..1000 {
            self.view.app.update();
            if self.cameras().contains(&true) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("nothing came");
    }

    /// Goes on until what changed is drawn, and nothing more is.
    fn settle(&mut self) {
        self.until_drawn();
        let mut still = 0;
        for _ in 0..600 {
            self.view.app.update();
            still = if self.cameras().contains(&true) { 0 } else { still + 1 };
            if still > 3 {
                return;
            }
        }
        panic!("still drawing");
    }

    fn screen(&mut self) -> Image {
        let screen = self.view.app.world().resource::<NosRenderTarget>().screen.clone();
        self.view.next_frame_of(screen)
    }
}

/// The colour (linear) of the screen's pixel there.
fn at(image: &Image, x: u32, y: u32) -> Vec3 {
    let color = image.get_color_at(x, y).unwrap().to_linear();
    Vec3::new(color.red, color.green, color.blue)
}

fn close(color: Vec3, wanted: Vec3) -> bool {
    (color - wanted).abs().max_element() < 0.02
}

#[test]
fn a_model_is_shown_turned_lit_by_its_own_light_over_what_is_behind_it() {
    for method in METHODS {
        let mut stand = stand(plain(), method);
        let sign = stand.model([60.0, 60.0], SIGN);
        // Light straight at it: as bright as the level's sun would be.
        stand.change(sign, |v| (v.light_direction, v.light_strength, v.ambient) = (Vec3::NEG_Z, 0.5, 0.25));
        stand.settle();
        let shown = stand.screen();
        let middle = at(&shown, 160, 120);
        assert!(close(middle, Vec3::new(0.8 * 0.75, 0.0, 0.0)), "{method:?}: red, half and a quarter as bright: {middle}");
        // 60 design pixels of a 480-line screen are 30 here: from 145 to 175. It's
        // twice as wide as high, its diagonal all but filling that.
        let red = |x: u32, y: u32| at(&shown, x, y).x > 0.1;
        assert!(red(149, 120) && red(171, 120) && !red(146, 120) && !red(174, 120), "{method:?}: all of it fits across");
        assert!(red(160, 114) && !red(160, 111) && red(160, 125) && !red(160, 128), "{method:?}: in the middle, its own shape");
        assert_eq!(at(&shown, 160, 108), Vec3::ZERO, "{method:?}: what's behind shows through");

        // From behind, and edge on.
        stand.change(sign, |v| v.turn.x = 180.0);
        stand.settle();
        let back = stand.screen();
        assert!(close(at(&back, 160, 120), Vec3::new(0.0, 0.8 * 0.75, 0.0)), "{method:?}: {}", at(&back, 160, 120));
        stand.change(sign, |v| v.turn.x = 90.0);
        stand.settle();
        assert_eq!(at(&stand.screen(), 168, 120), Vec3::ZERO, "{method:?}");

        // Closer it goes past the element's edges, where it's cut off.
        stand.change(sign, |v| (v.turn.x, v.zoom) = (0.0, 3.0));
        stand.settle();
        let near = stand.screen();
        assert!(at(&near, 146, 106).x > 0.3 && at(&near, 143, 120) == Vec3::ZERO, "{method:?}");

        // Half as solid over black.
        stand.view.app.world_mut().get_mut::<WidgetElement>(sign).unwrap().0.opacity = 0.5;
        stand.frames(3);
        let faded = at(&stand.screen(), 160, 120);
        assert!(close(faded, Vec3::new(0.3, 0.0, 0.0)), "{method:?}: {faded}");
    }
}

/// A room with everything that could reach a model in a widget, or be reached by it.
fn busy_level(view: &mut Drawing) {
    let white = || NosMaterial::default();
    view.solid(Vec3::new(8.0, 0.2, 12.0), Vec3::new(0.0, -1.0, -5.0), white());
    view.solid(Vec3::new(8.0, 4.0, 0.2), Vec3::new(0.0, 0.0, -9.0), white());
    view.solid(Vec3::splat(0.8), Vec3::new(0.4, -0.3, -4.0), NosMaterial { base_color: Color::srgb(0.9, 0.7, 0.4), ..white() });
    let lamp = |color: Color| NosPointLight { color, intensity: 2.0, range: 9.0, ..default() };
    let world = view.app.world_mut();
    world.spawn((lamp(Color::srgb(1.0, 0.6, 0.3)), Transform::from_xyz(-1.5, 1.0, -3.5)));
    let spot = NosPointLight { angle: Some(30.0), ..lamp(Color::srgb(0.4, 0.6, 1.0)) };
    world.spawn((spot, Transform::from_xyz(2.0, 1.5, -2.0).looking_at(Vec3::new(0.4, -0.5, -5.0), Vec3::Y)));
}

#[test]
fn nothing_passes_between_the_level_and_a_model_in_a_widget() {
    for method in METHODS {
        let level = NosEnvironment { sun_direction: Vec3::new(0.4, -1.0, -0.5), fog_start: 2.0, fog_end: 12.0, ..default() };
        let mut stand = stand(level.clone(), method);
        busy_level(&mut stand.view);
        stand.frames(12);
        let before = stand.view.draw();
        let (first, second) = (stand.model([60.0, 60.0], SIGN), stand.model([40.0, 90.0], SIGN));
        stand.change(second, |v| (v.spin, v.light_strength) = (90.0, 5.0));
        stand.until_drawn();
        stand.frames(20);
        assert!(stand.cameras().contains(&true), "{method:?}: one is being drawn");
        let with = stand.view.next_frame();
        assert!(before.data == with.data, "{method:?}: the level's picture is the same, pixel for pixel");
        // Looked at from where they are, it's the level's nothing.
        stand.view.app.world_mut().get_mut::<ModelView>(second).unwrap().spin = 0.0;
        stand.view.app.world_mut().get_mut::<WidgetElement>(second).unwrap().0.visible = false;
        stand.frames(20);
        let shown = stand.screen();
        assert!(at(&shown, 160, 120).x > 0.2, "{method:?}: there");
        let environment = NosEnvironment {
            sun_intensity: 3.0,
            ambient_color: Color::srgb(0.0, 0.0, 1.0),
            ambient_intensity: 2.0,
            fog_end: 2.1,
            picture: PictureSettings { exposure: Some(3.0), ..default() },
            ..level
        };
        *stand.view.app.world_mut().resource_mut::<NosEnvironment>() = environment;
        stand.frames(20);
        assert!(!stand.cameras().contains(&true), "{method:?}: nothing to draw again");
        let now = stand.screen();
        assert!(shown.data == now.data, "{method:?}: the level's light, fog and exposure don't reach it");
        assert!(stand.view.app.world().get_entity(first).is_ok());
    }
}

#[test]
fn it_is_drawn_only_when_something_seen_changed_and_goes_with_its_element() {
    let mut stand = stand(plain(), LightingMethod::PerVertex);
    let images = |stand: &Stand| stand.view.app.world().resource::<Assets<Image>>().len();
    stand.frames(5);
    let had = images(&stand);
    let sign = stand.model([60.0, 60.0], SIGN);
    stand.settle();
    assert_eq!(stand.cameras(), [false], "a still one isn't drawn again");
    assert_eq!(images(&stand), had + 1);

    stand.change(sign, |v| v.turn.y = 20.0);
    stand.frames(2);
    assert_eq!(stand.cameras(), [true], "turned");
    stand.settle();
    // Another size: the old picture until the new one is there.
    {
        let mut element = stand.view.app.world_mut().get_mut::<WidgetElement>(sign).unwrap();
        (element.0.layout.width, element.0.layout.height) = (Length::Px(90.0), Length::Px(90.0));
    }
    for _ in 0..10 {
        let seen = at(&stand.screen(), 160, 120);
        assert!(seen.x > 0.2, "never gone: {seen}");
    }
    stand.frames(10);
    assert_eq!(images(&stand), had + 1, "the old picture went");

    // Hidden, however much it changes.
    stand.view.app.world_mut().get_mut::<WidgetElement>(sign).unwrap().0.visible = false;
    stand.change(sign, |v| v.spin = 90.0);
    stand.frames(4);
    for _ in 0..5 {
        stand.view.app.update();
        assert_eq!(stand.cameras(), [false], "not while it isn't seen");
    }
    stand.view.app.world_mut().get_mut::<WidgetElement>(sign).unwrap().0.visible = true;
    stand.frames(3);
    assert_eq!(stand.cameras(), [true]);

    // Another model: never the old one, or a half of it.
    stand.change(sign, |v| v.model = "embedded://things/none.gltf".into());
    stand.frames(8);
    assert_eq!(at(&stand.screen(), 160, 120), Vec3::ZERO, "one that isn't there shows nothing");
    stand.change(sign, |v| (v.model, v.spin) = (SIGN.into(), 0.0));
    stand.settle();
    assert!(at(&stand.screen(), 160, 120).x > 0.2);

    let root = stand.root;
    stand.view.app.world_mut().despawn(root);
    stand.frames(5);
    assert!(stand.cameras().is_empty(), "its camera goes");
    assert_eq!(images(&stand), had, "and its picture");
    let left = stand.view.app.world_mut().query::<&Mesh3d>().iter(stand.view.app.world()).count();
    assert_eq!(left, 0, "and the model");
}

/// Whether there's red, the sign's front, anywhere on that line of the screen.
fn red_from(image: &Image, line: u32) -> Option<u32> {
    (0..SCREEN.x).find(|x| at(image, *x, line).x > 0.1)
}

/// A panel slid in or a hint pulsed beside it makes all of its widget's nodes anew.
#[test]
fn it_shows_and_turns_while_what_is_beside_it_changes_every_frame() {
    let mut stand = stand(plain(), LightingMethod::PerVertex);
    let beside = Element::new("Beside", WidgetType::Spacer.kind());
    stand.view.app.world_mut().spawn((WidgetElement(beside), ElementOf(stand.root), Restless));
    let sign = stand.model([60.0, 60.0], SIGN);
    stand.until_drawn();
    stand.frames(20);
    let shown = at(&stand.screen(), 160, 120);
    assert!(shown.x > 0.2 && shown.y < 0.01, "there: {shown}");
    stand.change(sign, |v| v.turn.x = 180.0);
    stand.frames(8);
    let turned = at(&stand.screen(), 160, 120);
    assert!(turned.y > 0.1 && turned.x < 0.01, "turned: {turned}");
    stand.view.app.world_mut().get_mut::<WidgetElement>(sign).unwrap().0.visible = false;
    stand.frames(4);
    assert_eq!(stand.cameras(), [false], "hidden, whatever goes on beside it");
}

/// A window's edge dragged, a pop-up grown: each frame it's another size.
#[test]
fn it_shows_and_turns_while_its_size_changes_every_frame() {
    let mut stand = stand(plain(), LightingMethod::PerVertex);
    let images = |stand: &Stand| stand.view.app.world().resource::<Assets<Image>>().len();
    stand.frames(5);
    let had = images(&stand);
    let sign = stand.model([60.0, 60.0], SIGN);
    stand.view.app.world_mut().entity_mut(sign).insert(Growing);
    stand.until_drawn();
    stand.frames(20);
    let shown = at(&stand.screen(), 160, 120);
    assert!(shown.x > 0.2 && shown.y < 0.01, "there: {shown}");
    stand.change(sign, |v| v.turn.x = 180.0);
    stand.frames(8);
    let turned = at(&stand.screen(), 160, 120);
    assert!(turned.y > 0.1 && turned.x < 0.01, "turned: {turned}");
    assert!(images(&stand) <= had + 3, "one shown, one being drawn, one just gone: {}", images(&stand) - had);
    stand.view.app.world_mut().entity_mut(sign).remove::<Growing>();
    stand.settle();
    assert_eq!(images(&stand), had + 1);
}

impl Stand {
    /// How far into its clip the only model with one is.
    fn clip_time(&mut self) -> f32 {
        let world = self.view.app.world_mut();
        let library = world.query::<&AnimationLibrary>().single(world).unwrap().clone();
        let player = world.get::<AnimationPlayer>(library.player.unwrap()).unwrap();
        let (_, playing) = player.playing_animations().next().expect("one plays");
        playing.seek_time()
    }

    /// Whether it goes on from frame to frame.
    fn clip_goes_on(&mut self) -> bool {
        self.frames(3);
        let before = self.clip_time();
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.view.app.update();
        }
        self.clip_time() != before
    }
}

/// As its widget's own animations: a menu's goes on in the game's pause, what's in the
/// world stands still with it, and everything does while the editor holds the game.
#[test]
fn a_clip_goes_on_in_a_pause_on_the_screen_but_not_on_a_panel() {
    for on_panel in [false, true] {
        let mut stand = stand(plain(), LightingMethod::PerVertex);
        if on_panel {
            let panel = stand.view.app.world_mut().spawn(LevelObject(ObjectKind::Empty)).id();
            let root = (WidgetElement(Element::new("Root", ElementKind::Canvas)), PanelRoot(panel));
            stand.root = stand.view.app.world_mut().spawn(root).id();
        }
        let sign = stand.model([60.0, 60.0], SIGN);
        stand.change(sign, |v| v.animation = "Side".into());
        for _ in 0..300 {
            stand.view.app.update();
            std::thread::sleep(std::time::Duration::from_millis(2));
            let world = stand.view.app.world_mut();
            if world.query::<&AnimationLibrary>().iter(world).any(|l| l.player.is_some()) {
                break;
            }
        }
        assert!(stand.clip_goes_on(), "panel {on_panel}: while playing");
        // Not an object of the level, so its clips' events are never told.
        let world = stand.view.app.world_mut();
        let models: Vec<bool> = world.query::<(&AnimatedModel, Has<nos_engine::shadows::Effect>)>().iter(world).map(|(_, effect)| effect).collect();
        assert!(!models.is_empty() && models.iter().all(|effect| *effect), "{models:?}");
        set_paused(stand.view.app.world_mut(), true);
        assert_eq!(stand.clip_goes_on(), !on_panel, "panel {on_panel}: in the game's pause");
        set_held(stand.view.app.world_mut(), true);
        assert!(!stand.clip_goes_on(), "panel {on_panel}: held by the editor");
        set_held(stand.view.app.world_mut(), false);
        set_paused(stand.view.app.world_mut(), false);
        assert!(stand.clip_goes_on(), "panel {on_panel}: again after it");
    }
}

#[test]
fn another_clip_takes_over_without_it_going_away() {
    let mut stand = stand(plain(), LightingMethod::PerVertex);
    let sign = stand.model([60.0, 60.0], SIGN);
    stand.settle();
    let rest = red_from(&stand.screen(), 120).unwrap();
    let mut becomes = |clip: &str| {
        stand.change(sign, |v| v.animation = clip.into());
        let mut seen = Vec::new();
        for _ in 0..25 {
            seen.push(red_from(&stand.screen(), 120).unwrap_or_else(|| panic!("gone while {clip:?} takes over: {seen:?}")));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        seen.pop().unwrap()
    };
    assert!(becomes("Side") > rest + 3, "to the right");
    let back = becomes("Back");
    assert!(back > rest + 3, "further away, smaller, and not cut off: {back}");
    assert!(becomes("Side") < back);
    assert_eq!(becomes(""), rest, "at rest again");
    assert!(becomes("Side") > rest + 3);

    // One that isn't there leaves it at rest, drawn once.
    stand.change(sign, |v| v.animation = "Nope".into());
    stand.settle();
    assert_eq!(red_from(&stand.screen(), 120), Some(rest));
}

/// A file that couldn't be read, put right while the game plays in the editor, which
/// has it read again.
#[test]
fn a_model_put_right_shows() {
    const LATE: &str = "embedded://things/late.gltf";
    let mut stand = stand(plain(), LightingMethod::PerVertex);
    let write = |stand: &Stand, text: String| {
        let files = stand.view.app.world().resource::<EmbeddedAssetRegistry>();
        files.insert_asset(PathBuf::from("late.gltf"), Path::new("things/late.gltf"), text.into_bytes());
    };
    write(&stand, "not a model".into());
    // As while its files are watched: what's shown of it is known to be in use.
    let _used: Handle<Gltf> = stand.view.app.world().resource::<AssetServer>().load(LATE);
    stand.model([60.0, 60.0], LATE);
    for _ in 0..30 {
        stand.view.app.update();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(at(&stand.screen(), 160, 120), Vec3::ZERO);
    write(&stand, sign());
    stand.view.app.world().resource::<AssetServer>().reload(LATE);
    stand.settle();
    assert!(at(&stand.screen(), 160, 120).x > 0.2);
}
