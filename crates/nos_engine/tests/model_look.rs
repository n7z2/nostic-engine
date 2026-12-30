//! A model looked at in a tool (`widget::look`) drawn for real ([`drawing`]): what's
//! known of it, what's shown with it, and that it's still while nothing changes.

mod drawing;

use std::path::{Path, PathBuf};

use bevy::{asset::io::embedded::EmbeddedAssetRegistry, prelude::*};
use drawing::Drawing;
use nos_engine::{
    actor::{place_of_part, place_of_point},
    anim::ClipPlay,
    bake::BakeCountdown,
    look::LookPlugin,
    material::MaterialAsset,
    particles::{ParticlesLook, ParticlesPlugin},
    import::{ModelCollision, ModelImport, ModelPoint},
    prelude::*,
    render::lighting::LightingMethodOverride,
    widget::{
        look::{model_root, part_at, LookedAt, ModelLook, PlaceOnPart},
        ModelView, WidgetPlugin,
    },
};
use serde_json::json;

const RIG: &str = "embedded://things/rig.gltf";
const BONES: &str = "embedded://things/bones.gltf";
const SIZE: UVec2 = UVec2::new(240, 240);

/// A post made in centimetres, 40 by 100, on the bone Arm, which holds the bone Hand at
/// its top, which holds the empty Grip 20 higher; and a red box of a metre standing
/// 2 metres to its right, on the floor. Its clip Slide, of a second, moves the arm a metre
/// to the right and the block one up; Back moves only the arm, half a metre to the left.
fn rig() -> String {
    let (mut data, mut views, mut accessors) = (Vec::<u8>::new(), Vec::new(), Vec::new());
    let mut add = |bytes: Vec<u8>, kind: u32, count: usize, of: &str, ends: Option<[[f32; 3]; 2]>| {
        while data.len() % 4 != 0 {
            data.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": data.len(), "byteLength": bytes.len()}));
        data.extend(bytes);
        let mut accessor = json!({"bufferView": views.len() - 1, "componentType": kind, "count": count, "type": of});
        if let Some([low, high]) = ends {
            (accessor["min"], accessor["max"]) = (json!(low), json!(high));
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let floats = |all: Vec<f32>| all.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let mut cuboid = |low: Vec3, high: Vec3| {
        let (mut corners, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::<u16>::new());
        for (axis, side) in (0..3).flat_map(|axis| [(axis, 0), (axis, 1)]) {
            let first = (corners.len() / 3) as u16;
            for (u, v) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
                let mut corner = [0.0; 3];
                (corner[axis], corner[(axis + 1) % 3], corner[(axis + 2) % 3]) =
                    ([low, high][side][axis], [low, high][u][(axis + 1) % 3], [low, high][v][(axis + 2) % 3]);
                corners.extend(corner);
                let mut normal = [0.0; 3];
                normal[axis] = side as f32 * 2.0 - 1.0;
                normals.extend(normal);
            }
            let order = if side == 1 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
            indices.extend(order.map(|i| first + i));
        }
        let at = add(floats(corners), 5126, 24, "VEC3", Some([low.to_array(), high.to_array()]));
        let normals = add(floats(normals), 5126, 24, "VEC3", None);
        let indices = add(indices.iter().flat_map(|i| i.to_le_bytes()).collect(), 5123, 36, "SCALAR", None);
        (json!({"POSITION": at, "NORMAL": normals}), indices)
    };
    let (mut post, post_indices) = cuboid(Vec3::new(-20.0, 0.0, -20.0), Vec3::new(20.0, 100.0, 20.0));
    let (block, block_indices) = cuboid(Vec3::splat(-0.5), Vec3::splat(0.5));
    post["JOINTS_0"] = json!(add(vec![0; 96], 5121, 24, "VEC4", None));
    post["WEIGHTS_0"] = json!(add(floats([1.0, 0.0, 0.0, 0.0].repeat(24)), 5126, 24, "VEC4", None));
    let down = Mat4::from_translation(Vec3::NEG_Y * 100.0);
    let back = add(floats([Mat4::IDENTITY, down].iter().flat_map(|m| m.to_cols_array()).collect()), 5126, 2, "MAT4", None);
    let seconds = add(floats(vec![0.0, 1.0]), 5126, 2, "SCALAR", None);
    let mut keys = |to: Vec3, from: Vec3| add(floats([from, to].iter().flat_map(|at| at.to_array()).collect()), 5126, 2, "VEC3", None);
    let (right, left, up) = (keys(Vec3::X * 100.0, Vec3::ZERO), keys(Vec3::X * -50.0, Vec3::ZERO), keys(Vec3::new(2.0, 1.5, 0.0), Vec3::new(2.0, 0.5, 0.0)));
    let clip = |name: &str, moves: &[(u32, usize)]| {
        let samplers: Vec<_> = moves.iter().map(|(_, keys)| json!({"input": seconds, "output": keys})).collect();
        let channels: Vec<_> = moves.iter().enumerate().map(|(nth, (node, _))| json!({"sampler": nth, "target": {"node": node, "path": "translation"}})).collect();
        json!({"name": name, "samplers": samplers, "channels": channels})
    };
    let clips = [clip("Slide", &[(1, right), (5, up)]), clip("Back", &[(1, left)])];
    (accessors[seconds]["min"], accessors[seconds]["max"]) = (json!([0.0]), json!([1.0]));
    let paint = |name: &str, colour: [f32; 4]| json!({"name": name, "pbrMetallicRoughness": {"baseColorFactor": colour, "metallicFactor": 0}});
    json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, 4, 5]}],
        "nodes": [
            {"name": "Armature", "scale": [0.01, 0.01, 0.01], "children": [1]},
            {"name": "Arm", "children": [2]},
            {"name": "Hand", "translation": [0, 100, 0], "children": [3]},
            {"name": "Grip", "translation": [0, 20, 0]},
            {"name": "Post", "mesh": 0, "skin": 0},
            {"name": "Block", "mesh": 1, "translation": [2, 0.5, 0]},
        ],
        "meshes": [
            {"name": "Post", "primitives": [{"attributes": post, "indices": post_indices, "material": 0}]},
            {"name": "Cube.001", "primitives": [{"attributes": block, "indices": block_indices, "material": 1}]},
        ],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": back}],
        "materials": [paint("Wood", [0.0, 0.0, 0.8, 1.0]), paint("Paint", [0.8, 0.0, 0.0, 1.0])],
        "buffers": [{"byteLength": data.len(), "uri": format!("data:application/octet-stream;base64,{}", base64(&data))}],
        "bufferViews": views, "accessors": accessors, "animations": clips,
    })
    .to_string()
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

struct Table {
    view: Drawing,
    look: Entity,
}

/// The model looked at from the front, on black, with nothing else shown.
fn table(model: &str, method: LightingMethod) -> Table {
    table_with(
        model,
        method,
        |app| {
            app.add_plugins(WidgetPlugin);
        },
        &[],
    )
}

/// [`table`] with these plugins, and these files beside the model's.
fn table_with(model: &str, method: LightingMethod, plugins: impl FnOnce(&mut App), more: &[(&str, String)]) -> Table {
    let environment = NosEnvironment { color_levels: 0.0, dither: false, ..default() };
    let mut view = Drawing::with(environment, plugins);
    let app = &mut view.app;
    let files = app.world().resource::<EmbeddedAssetRegistry>();
    let bones = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"name":"Root","children":[1]},{"name":"Tip","translation":[0,2,0]}]}"#;
    let all = [("rig.gltf", rig()), ("bones.gltf", bones.to_owned())].into_iter().chain(more.iter().map(|(name, text)| (*name, text.clone())));
    for (name, text) in all {
        files.insert_asset(PathBuf::from(name), &Path::new("things").join(name), text.into_bytes());
    }
    app.insert_resource(LightingMethodOverride(Some(method)));
    let look = ModelLook { size: SIZE, around: 0.0, above: 0.0, background: Color::BLACK, grid: false, ..default() };
    // Light straight at it.
    let view_of = ModelView { model: model.to_owned(), seen_from: [0.0; 2], light_direction: Vec3::NEG_Z, light_strength: 0.5, ambient: 0.25, ..default() };
    let look = app.world_mut().spawn((view_of, look)).id();
    let mut table = Table { view, look };
    table.until(|at| at.picture.is_some() && at.facts.is_some());
    let facts = table.at().facts.unwrap();
    table.change(|look| look.frame(facts.low, facts.high));
    table
}

impl Table {
    fn at(&self) -> LookedAt {
        self.view.app.world().get::<LookedAt>(self.look).unwrap().clone()
    }

    fn look(&self) -> ModelLook {
        self.view.app.world().get::<ModelLook>(self.look).unwrap().clone()
    }

    fn change(&mut self, change: impl FnOnce(&mut ModelLook)) {
        change(&mut self.view.app.world_mut().get_mut::<ModelLook>(self.look).unwrap());
    }

    fn until(&mut self, there: impl Fn(&LookedAt) -> bool) {
        for _ in 0..1000 {
            self.view.app.update();
            if there(&self.at()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("it never came: {:?}", self.at());
    }

    /// Until what was asked for is read and put there.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.view.app.update();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn until_clip(&mut self, is: impl Fn(&ClipPlay) -> bool) {
        for _ in 0..2000 {
            self.view.app.update();
            if is(self.look().clip.as_ref().unwrap()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("it never got there: {:?}", self.look().clip);
    }

    fn again(&mut self) {
        self.view.app.world_mut().get_mut::<ModelView>(self.look).unwrap().turn.x += 1.0;
    }

    fn draws(&mut self) -> bool {
        let mut cameras = self.view.app.world_mut().query::<&Camera>();
        cameras.iter(self.view.app.world()).any(|camera| camera.order == 4 && camera.is_active)
    }

    /// The picture once what changed is drawn, and nothing more is.
    fn picture(&mut self) -> Image {
        let mut still = 0;
        for _ in 0..600 {
            self.view.app.update();
            still = if self.draws() { 0 } else { still + 1 };
            if still > 3 {
                let picture = self.at().picture.unwrap();
                // Read back as it's drawn: again, the same (a tool's model isn't turned), and
                // not its first frame, in which Bevy has no triangles' lines yet.
                self.again();
                self.view.app.update();
                self.again();
                return self.view.next_frame_of(picture);
            }
        }
        panic!("still drawing");
    }

    /// How many of the pixels a place and a little around it are like `wanted`.
    fn count(image: &Image, wanted: impl Fn(Vec3) -> bool) -> usize {
        let pixels = (0..image.height()).flat_map(|y| (0..image.width()).map(move |x| (x, y)));
        pixels.filter(|(x, y)| wanted(colour(image, *x, *y))).count()
    }

    /// The colour where a place of the model is.
    fn colour_of(&self, image: &Image, at: Vec3) -> Vec3 {
        let at = self.look().in_picture(at).unwrap() * SIZE.as_vec2();
        colour(image, at.x as u32, at.y as u32)
    }
}

fn colour(image: &Image, x: u32, y: u32) -> Vec3 {
    let color = image.get_color_at(x, y).unwrap().to_linear();
    Vec3::new(color.red, color.green, color.blue)
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.abs_diff_eq(b, 1e-3)
}

#[test]
fn a_model_is_drawn_in_its_size_and_its_parts_are_found_under_the_mouse() {
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        let mut table = table(RIG, method);
        let facts = table.at().facts.unwrap();
        assert!(near(facts.low, Vec3::new(-0.2, 0.0, -0.5)) && near(facts.high, Vec3::new(2.5, 1.0, 0.5)), "in metres, as its bones put it: {facts:?}");
        assert_eq!((facts.triangles, facts.vertices), (24, 48));
        let parts: Vec<_> = facts.parts.iter().map(|part| (part.name.as_str(), part.material.as_str(), part.triangles)).collect();
        assert_eq!(parts, [("Post", "Wood", 12), ("Block", "Paint", 12)]);
        let places: Vec<_> = facts.places.iter().map(|place| (place.name.as_str(), place.bone, place.on)).collect();
        let wanted = [("Armature", false, None), ("Arm", true, Some(0)), ("Hand", true, Some(1)), ("Grip", false, Some(2)), ("Post", false, None), ("Block", false, None)];
        assert_eq!(places, wanted);
        assert!(near(facts.places[3].place.translation, Vec3::Y * 1.2), "{:?}", facts.places[3]);

        let image = table.picture();
        assert_eq!(image.size(), SIZE);
        let (post, block) = (Vec3::new(0.0, 0.5, 0.2), Vec3::new(2.0, 0.5, 0.5));
        assert!((table.colour_of(&image, block) - Vec3::new(0.6, 0.0, 0.0)).abs().max_element() < 0.02, "{method:?}: {}", table.colour_of(&image, block));
        assert!((table.colour_of(&image, post) - Vec3::new(0.0, 0.0, 0.6)).abs().max_element() < 0.02, "{method:?}");
        assert_eq!(table.colour_of(&image, Vec3::new(1.0, 0.5, 0.0)), Vec3::ZERO, "{method:?}: the background");

        let found = |table: &Table, at: Vec3| part_at(table.view.app.world(), table.look, table.look().in_picture(at).unwrap());
        assert_eq!(found(&table, post), Some(facts.parts[0].entity));
        assert_eq!(found(&table, block), Some(facts.parts[1].entity));
        assert_eq!(found(&table, Vec3::new(1.0, 0.5, 0.0)), None);

        // From behind, nearer and further to the side, it's still where it's said to be.
        table.change(|look| {
            look.orbit(Vec2::new(0.9, 0.1));
            look.pan(Vec2::new(0.1, -0.05));
            look.zoom(2.0);
        });
        let image = table.picture();
        let behind = Vec3::new(2.0, 0.5, -0.5);
        assert!(table.colour_of(&image, behind).x > 0.15, "{method:?}: {}", table.colour_of(&image, behind));
        assert_eq!(found(&table, behind), Some(facts.parts[1].entity));
        // Nobody sees it: nothing is drawn, whatever changes.
        table.change(|look| (look.size, look.around) = (UVec2::ZERO, 10.0));
        for _ in 0..5 {
            table.view.app.update();
            assert!(!table.draws());
        }
    }
}

#[test]
fn what_it_is_solid_as_and_the_rest_is_shown_when_asked() {
    let mut table = table(RIG, LightingMethod::PerPixel);
    let green = |c: Vec3| c.y > 0.2 && c.x < c.y * 0.6;
    let plain = table.picture();
    assert_eq!(Table::count(&plain, green), 0);
    let mut shown = |change: fn(&mut ModelLook)| {
        let before = table.look();
        table.change(change);
        let image = table.picture();
        table.change(|look| *look = before);
        image
    };
    let solid: [fn(&mut ModelLook); 4] = [
        |look| look.solid = Some(ModelCollision::Triangles),
        |look| look.solid = Some(ModelCollision::Hull),
        |look| look.solid = Some(ModelCollision::Box),
        |look| look.solid = Some(ModelCollision::None),
    ];
    let [triangles, hull, boxed, none] = solid.map(|change| Table::count(&shown(change), green));
    assert!(triangles > hull && hull > 100, "every triangle of the block, or only its edges: {triangles} {hull}");
    assert!(boxed.abs_diff(hull) < 20 && none == 0, "{boxed} {none}");
    let lines = |image: &Image| Table::count(image, |c| c.x > 0.3 && c.y > 0.3 && c.z > 0.3);
    assert_eq!(lines(&plain), 0);
    assert!(lines(&shown(|look| look.bounds = true)) > 100);
    assert!(Table::count(&shown(|look| look.grid = true), |c| c.x > 0.0 && c.x < 0.2 && c.x == c.y) > 100, "the floor");
    let bones = Table::count(&shown(|look| look.bones = true), |c| c.z > 0.7 && c.y > 0.4);
    assert!(bones > 50, "over what they're in: {bones}");
    let wires = |image: &Image| Table::count(image, |c| c.z > 0.4 && c.y > 0.2);
    let triangles = wires(&shown(|look| look.triangles = true));
    assert!(triangles > 150, "{triangles}");
    assert_eq!(wires(&table.picture()), 0, "and gone again");
}

#[test]
fn another_model_is_tried_on_a_point_and_points_are_where_they_are_on_it() {
    let mut table = table(RIG, LightingMethod::PerPixel);
    let world = table.view.app.world();
    let root = model_root(world, table.look).unwrap();
    let settings = ModelImport::default();
    let point = ModelPoint { name: "Lamp".into(), on: "Hand".into(), at: [0.0, 0.1, 0.0], ..default() };
    let place = place_of_point(world, root, &point, &settings).unwrap();
    assert!(near(place.translation, Vec3::Y * 1.1) && place.scale == Vec3::ONE, "in metres on a skeleton in centimetres: {place:?}");
    assert!(near(place_of_part(world, root, "Grip", &settings).unwrap().translation, Vec3::Y * 1.2));
    assert_eq!(place_of_part(world, root, "Foot", &settings), None);

    let facts = table.at().facts.unwrap();
    table.change(|look| look.frame(facts.low, facts.high + Vec3::Y * 2.0));
    let over = Vec3::new(2.0, 1.6, 0.5);
    let before = table.picture();
    assert_eq!(table.colour_of(&before, over), Vec3::ZERO);
    table.change(|look| look.tried = Some((RIG.into(), PlaceOnPart { part: root, place: Transform::from_translation(Vec3::Y * 1.1) })));
    table.until(|at| at.picture.is_some());
    let image = table.picture();
    assert!(table.colour_of(&image, over).x > 0.4, "{}", table.colour_of(&image, over));
    let now = table.at().facts.unwrap();
    assert_eq!((now.high, now.parts.len()), (facts.high, 2), "it isn't part of the model");
    assert!(std::sync::Arc::ptr_eq(&now, &facts), "nor is its file read again for it");
    table.change(|look| look.tried = None);
    let image = table.picture();
    assert_eq!(table.colour_of(&image, over), Vec3::ZERO, "taken off again");
}

/// Put at moments of its clips, played, and back at rest: the model, its bones and points
/// and what's tried on it; and nothing is drawn while nothing moves.
#[test]
fn a_clip_is_stood_at_played_and_left_again() {
    let mut table = table(RIG, LightingMethod::PerPixel);
    let facts = table.at().facts.unwrap();
    let root = model_root(table.view.app.world(), table.look).unwrap();
    let hand = facts.places.iter().find(|place| place.name == "Hand").unwrap().entity;
    table.change(|look| look.frame(Vec3::new(-1.0, 0.0, -0.5), Vec3::new(3.0, 2.0, 0.5)));
    let rest = table.picture();
    let stand = |table: &mut Table, clip: &str, at: f32| table.change(|look| look.clip = Some(ClipPlay { at, ..ClipPlay::new(clip) }));
    // (A little off the middle, where no line goes.)
    let (red, blue) = (|c: Vec3| c.x > 0.5 && c.z < 0.1, |c: Vec3| c.z > 0.5 && c.x < 0.1);
    let post = |x: f32| Vec3::new(x + 0.1, 0.45, 0.2);

    stand(&mut table, "Slide", 0.5);
    // (Its clips are read first.)
    table.settle();
    let half = table.picture();
    assert!(blue(table.colour_of(&half, post(0.5))) && !blue(table.colour_of(&half, post(0.0))), "the post, half way");
    assert!(red(table.colour_of(&half, Vec3::new(2.0, 1.4, 0.5))) && !red(table.colour_of(&half, Vec3::new(2.0, 0.1, 0.5))), "the block, with a player of its own");
    let world = table.view.app.world();
    let place = place_of_point(world, root, &ModelPoint { name: "Lamp".into(), on: "Hand".into(), ..default() }, &default()).unwrap();
    assert!(near(place.translation, Vec3::new(0.5, 1.0, 0.0)), "{place:?}");
    assert_eq!(part_at(world, table.look, table.look().in_picture(post(0.5)).unwrap()), Some(facts.parts[0].entity));
    table.settle(); // after what the picture turned
    for _ in 0..10 {
        table.view.app.update();
        assert!(!table.draws(), "it stands still");
    }

    // With its bones, and another on its hand.
    table.change(|look| (look.bones, look.tried) = (true, Some((RIG.into(), PlaceOnPart { part: hand, place: default() }))));
    table.settle();
    let image = table.picture();
    let over = Vec3::new(0.6, 1.45, 0.2);
    assert!(blue(table.colour_of(&image, over)), "what's tried on the hand is there");
    stand(&mut table, "Slide", 1.0);
    let image = table.picture();
    assert!(blue(table.colour_of(&image, over + Vec3::X * 0.5)) && !blue(table.colour_of(&image, over)), "and goes along");
    let on_bone = table.look().in_picture(Vec3::new(1.0, 0.5, 0.0)).unwrap() * SIZE.as_vec2();
    let light = (-3..=3).any(|x| colour(&image, (on_bone.x as i32 + x) as u32, on_bone.y as u32).y > 0.3);
    assert!(light, "its bones too");
    table.change(|look| (look.bones, look.tried) = (false, None));

    // Another clip: what it leaves alone is at rest, not where the first had it.
    stand(&mut table, "Back", 1.0);
    let back = table.picture();
    assert!(blue(table.colour_of(&back, post(-0.5))) && red(table.colour_of(&back, Vec3::new(2.0, 0.1, 0.5))));
    for none in [Some(ClipPlay::new("Gone")), None] {
        stand(&mut table, "Slide", 0.7);
        table.picture();
        table.change(|look| look.clip = none);
        assert!(table.picture().data == rest.data, "as it was at rest");
    }
    assert!(std::sync::Arc::ptr_eq(&table.at().facts.unwrap(), &facts), "its file wasn't taken as another");

    // Played, also backwards; only while it's seen.
    table.change(|look| look.clip = Some(ClipPlay { playing: true, looping: false, speed: 2.0, ..ClipPlay::new("Slide") }));
    let at = |table: &Table| table.look().clip.unwrap().at;
    table.view.app.update();
    assert!(table.draws());
    table.until_clip(|clip| clip.at > 0.1);
    table.change(|look| look.size = UVec2::ZERO);
    let then = at(&table);
    for _ in 0..5 {
        table.view.app.update();
    }
    assert_eq!((at(&table), table.draws()), (then, false), "out of sight it waits");
    table.change(|look| look.size = SIZE);
    table.until_clip(|clip| !clip.playing);
    assert_eq!(at(&table), 1.0);
    let image = table.picture();
    assert!(blue(table.colour_of(&image, post(1.0))));
    table.change(|look| look.clip.as_mut().unwrap().play(true, true, 1.0));
    table.until_clip(|clip| !clip.playing);
    assert_eq!(at(&table), 0.0);
}

/// Read again while nobody looks, its parts are others once somebody does.
#[test]
fn a_file_read_again_out_of_sight_is_known_anew() {
    let mut table = table(RIG, LightingMethod::PerPixel);
    let (before, seen) = (table.at().facts.unwrap(), table.look());
    table.change(|look| look.size = UVec2::ZERO);
    // As the engine has it built anew where files are watched.
    let root = model_root(table.view.app.world(), table.look).unwrap();
    table.view.app.world_mut().get_mut::<SceneRoot>(root).unwrap().set_changed();
    table.until(|at| at.facts.is_none());
    table.change(|look| *look = seen);
    table.until(|at| at.facts.is_some());
    let (now, world) = (table.at().facts.unwrap(), table.view.app.world());
    assert_eq!(now.parts.len(), before.parts.len());
    assert!(now.parts.iter().all(|part| world.get_entity(part.entity).is_ok()));
    assert!(before.parts.iter().all(|part| world.get_entity(part.entity).is_err()));
}

/// A file with a skeleton and no mesh is looked at too.
#[test]
fn only_bones_are_shown_as_they_are() {
    let mut table = table(BONES, LightingMethod::PerPixel);
    let facts = table.at().facts.unwrap();
    assert_eq!((facts.low, facts.high, facts.parts.len()), (Vec3::ZERO, Vec3::Y * 2.0, 0));
    assert!(facts.places.iter().all(|place| place.bone));
    table.change(|look| look.bones = true);
    let image = table.picture();
    assert!(Table::count(&image, |c| c.z > 0.5) > 100);
    assert!(!table.at().failed);
}

/// A tool shows material files in its model's slots, by the names of its materials from
/// Blender, each lit by the model's own light; its own again where it asks for none.
#[test]
fn material_files_are_shown_in_its_slots() {
    let green = MaterialAsset { colour: [0.0, 0.8, 0.0, 1.0], ..default() }.to_text();
    let plugins = |app: &mut App| {
        app.add_plugins((WidgetPlugin, LookPlugin)).init_resource::<BakeCountdown>();
    };
    let mut table = table_with(RIG, LightingMethod::PerPixel, plugins, &[("Green.material.ron", green)]);
    let (post, block) = (Vec3::new(0.0, 0.5, 0.2), Vec3::new(2.0, 0.5, 0.5));
    let image = table.picture();
    assert!(table.colour_of(&image, post).z > 0.3, "its own blue");
    let green = |c: Vec3| c.y > 0.3 && c.x < 0.05 && c.z < 0.05;
    table.change(|look| drop(look.materials.insert("Wood".into(), "embedded://things/Green.material.ron".into())));
    table.settle();
    let image = table.picture();
    assert!(green(table.colour_of(&image, post)), "the file's, on the post: {}", table.colour_of(&image, post));
    assert!(table.colour_of(&image, block).x > 0.3, "the block keeps its own red");
    table.change(|look| look.materials.clear());
    table.settle();
    let image = table.picture();
    assert!(table.colour_of(&image, post).z > 0.3, "its own again: {}", table.colour_of(&image, post));
}


/// A particle system played alone in a picture (the Particle System tab's preview): drawn
/// there, facing its camera, with how long it's played and how many are out said; done,
/// and started again by Restart and, looping, by itself; gone while it isn't seen.
#[test]
fn a_particle_system_plays_alone_in_its_picture() {
    let folder = std::env::temp_dir().join(format!("nos_look_particles_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Puff.particles.ron");
    let puff = "(emitters: [(name: \"Puff\", particles: (rate: 0.0, burst: 40, duration: 0.2, life: (0.5, 0.5), area: (0.4, 0.4, 0.4), \
        speed: (0.0, 0.0, 0.0), spread: 0.0, wander: 0.0, drag: 0.0, size: (0.2, 0.2), color: (1.0, 1.0, 1.0, 1.0), end_color: (1.0, 1.0, 1.0, 1.0)))])";
    std::fs::write(&file, puff).unwrap();
    let mut view = Drawing::with(NosEnvironment { color_levels: 0.0, dither: false, ..default() }, |app| {
        app.add_plugins((WidgetPlugin, ParticlesPlugin));
    });
    let played = ParticlesLook { system: file.to_string_lossy().into_owned(), ..default() };
    let look = ModelLook { size: SIZE, around: 0.0, above: 0.0, distance: 3.0, background: Color::BLACK, grid: false, particles: Some(played), ..default() };
    let look = view.app.world_mut().spawn((ModelView::default(), look)).id();
    let mut table = Table { view, look };
    let said = |table: &Table| table.look().particles.unwrap();
    let mut most = 0;
    table.until(|at| at.picture.is_some());
    // White squares in the middle of its picture, while they're out.
    let mut white = 0;
    for _ in 0..200 {
        table.view.app.update();
        most = most.max(said(&table).out);
        if said(&table).out == 40 && white == 0 {
            let picture = table.at().picture.unwrap();
            let image = table.view.next_frame_of(picture);
            white = Table::count(&image, |c| c.min_element() > 0.8);
        }
        if most == 40 && white > 0 && said(&table).out == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(most, 40, "its burst");
    assert!(white > 200, "drawn in its picture, facing its camera: {white} white pixels");
    assert_eq!(said(&table).out, 0, "then done: {:?}", said(&table));
    let time = said(&table).time;
    assert!(time > 0.4, "{time} s");
    table.settle();
    assert_eq!((said(&table).out, said(&table).time), (0, time), "done, not looping: it stays so");
    // Restart.
    table.change(|look| look.particles.as_mut().unwrap().restarts += 1);
    for _ in 0..5 {
        table.view.app.update();
    }
    assert_eq!(said(&table).out, 40, "from its start again");
    // Looping, it starts again by itself once done.
    table.change(|look| look.particles.as_mut().unwrap().looping = true);
    let mut again = false;
    let mut was_done = false;
    for _ in 0..400 {
        table.view.app.update();
        was_done |= said(&table).out == 0;
        if was_done && said(&table).out == 40 {
            again = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(again, "looped: {:?}", said(&table));
    // Not seen: what plays it goes.
    table.change(|look| look.size = UVec2::ZERO);
    table.settle();
    let mut names = table.view.app.world_mut().query::<&Name>();
    let named: Vec<String> = names.iter(table.view.app.world()).map(|name| name.to_string()).collect();
    assert!(!named.iter().any(|name| name == "Particles"), "{named:?}");
    std::fs::remove_dir_all(&folder).ok();
}
