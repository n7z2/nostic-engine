//! The woods outside the Apartment's living room window (`tools/make_woods.py`):
//! read from the level and the models' files, without a window.

use bevy::prelude::*;
use apartment_tests::{asset_root, level_path};
use nos_engine::{
    copies::LEAST_COPIES,
    prelude::*,
    render::{
        leaves::{Leaves, LitAs},
        time_of_day::{day_at, time_of},
        world_light::environment_of,
    },
};
use serde_json::Value;

fn apartment() -> Level {
    Level::load(&level_path("Apartment")).unwrap()
}

fn object<'a>(level: &'a Level, name: &str) -> &'a LevelObjectData {
    level.objects.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"))
}

/// Where a box of the level is, and its size.
fn box_of(level: &Level, name: &str) -> (Vec3, Vec3) {
    let object = object(level, name);
    let ObjectKind::Primitive { shape: Shape::Cuboid { size }, .. } = &object.kind else { panic!("{name} isn't a box") };
    (Transform::from(&object.transform).translation, Vec3::from(*size))
}

/// The window's opening on the outside of the wall: its middle, and half its width
/// and height (the bar is as high as the opening, the wall below it as wide).
fn window(level: &Level) -> (Vec3, f32, f32) {
    let (bar, bar_size) = box_of(level, "Window Bar");
    let (wall, wall_size) = box_of(level, "Wall: Window Below");
    (bar.with_z(wall.z + wall_size.z / 2.0), wall_size.x / 2.0, bar_size.y / 2.0)
}

/// The glTF of a model placed in the level: the text at the start of its `.glb`.
fn gltf_of(object: &LevelObjectData) -> Value {
    let ObjectKind::Model { path, .. } = &object.kind else { panic!("{} isn't a model", object.name) };
    let glb = std::fs::read(asset_root().join(path)).unwrap();
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&glb[20..20 + length]).unwrap()
}

fn vec3(value: &Value, or: f32) -> Vec3 {
    let at = |i: usize| value.get(i).and_then(Value::as_f64).map_or(or, |v| v as f32);
    Vec3::new(at(0), at(1), at(2))
}

/// Each mesh's name, and its corners' bounds (all its parts).
fn meshes(gltf: &Value) -> Vec<(String, Vec3, Vec3)> {
    let accessors = gltf["accessors"].as_array().unwrap();
    let meshes = gltf["meshes"].as_array().unwrap();
    meshes
        .iter()
        .map(|mesh| {
            let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
            for part in mesh["primitives"].as_array().unwrap() {
                let corners = &accessors[part["attributes"]["POSITION"].as_u64().unwrap() as usize];
                low = low.min(vec3(&corners["min"], 0.0));
                high = high.max(vec3(&corners["max"], 0.0));
            }
            (mesh["name"].as_str().unwrap().to_string(), low, high)
        })
        .collect()
}

/// Where each part of a mesh named `name` is, and its scale (all the models'
/// parts are at the top, not under others).
fn places_of(gltf: &Value, name: &str) -> Vec<(Vec3, f32)> {
    let index = meshes(gltf).iter().position(|(mesh, ..)| mesh == name).unwrap_or_else(|| panic!("no mesh {name}"));
    let nodes = gltf["nodes"].as_array().unwrap();
    let placed = nodes.iter().filter(|node| node["mesh"].as_u64() == Some(index as u64));
    placed.map(|node| (vec3(&node["translation"], 0.0), vec3(&node["scale"], 1.0).max_element())).collect()
}

/// The moon's way in at the window, from where play starts until the night's end
/// (Passing Night's `until`): towards the moon, at nine times.
fn ways_to_the_moon(level: &Level) -> Vec<Vec3> {
    let ObjectKind::Sky(sky) = &object(level, "Night Sky").kind else { panic!() };
    let start = time_of(sky).unwrap();
    let passing = level.objects.iter().filter_map(|o| o.actor.as_ref()).find(|a| a.class == "NightPassing").unwrap();
    let until: f32 = passing.fields["until"].clone().into_rust().unwrap();
    let env = environment_of(level);
    (0..9).map(|i| -day_at(start + (until - start) * i as f32 / 8.0, sky, &env).environment.sun_direction).collect()
}

#[test]
fn the_moon_shines_in_at_the_window_through_a_gap_in_the_woods() {
    let level = apartment();
    let gltf = gltf_of(object(&level, "Woods Trees"));
    let bounds = meshes(&gltf);
    let ways = ways_to_the_moon(&level);
    assert!(ways.iter().all(|way| way.y > 0.2 && way.z > 0.9), "up and out of the window: {ways:?}");
    let (middle, half_wide, half_high) = window(&level);
    let mut trees = 0;
    for (name, low, high) in &bounds {
        // Its lower half is thick with needles or leaves, half as wide as the
        // whole tree, and none of it may be in the way. Higher up, and at the
        // edges, branches may reach in.
        let thick = 0.5 * low.xz().abs().max(high.xz().abs()).max_element();
        let places = places_of(&gltf, name);
        assert!(places.len() >= LEAST_COPIES, "{name}: {} copies, drawn together", places.len());
        trees += places.len();
        for (foot, scale) in places {
            for way in &ways {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (0.0, 0.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let from = middle + Vec3::new(x * half_wide, y * half_high, 0.0);
                    // Where the way passes nearest the trunk, seen from above, and how high it is there.
                    let along = (foot - from).xz().dot(way.xz()) / way.xz().length_squared();
                    let at = from + *way * along.max(0.0);
                    let low_down = at.y < foot.y + 0.5 * high.y * scale;
                    let near = at.xz().distance(foot.xz()) < thick * scale;
                    assert!(!(low_down && near), "the {name} at {foot} stands in the moon's way at {at}");
                }
            }
        }
    }
    assert!(trees > 150, "a wood, not a few trees: {trees}");
}

/// The moon is the level's Directional Light, which the Night Sky's time of day
/// moves (Passing Night): so it stays Dynamic, lit live per pixel, never baked
/// into the lightmaps (a moving sun can't be).
#[test]
fn the_moon_moves_so_it_stays_dynamic() {
    let level = apartment();
    let mut suns = level.objects.iter().filter_map(|o| match &o.kind {
        ObjectKind::DirectionalLight(sun) => Some(sun),
        _ => None,
    });
    let moon = suns.next().expect("a moon");
    assert!(suns.next().is_none(), "one");
    assert_eq!(moon.mobility, LightMobility::Dynamic);
    let ways = ways_to_the_moon(&level);
    assert!(ways.first().unwrap().distance(*ways.last().unwrap()) > 0.05, "it moves: {ways:?}");
}

#[test]
fn the_window_shows_ground_below_the_horizon_and_rain_falls_on_it() {
    let level = apartment();
    let gltf = gltf_of(object(&level, "Woods Ground"));
    let chunks: Vec<_> = meshes(&gltf).into_iter().filter(|(name, ..)| name.starts_with("Ground")).collect();
    assert!(chunks.len() > 4, "in chunks, so what's out of view isn't drawn");
    let top = chunks.iter().map(|(_, _, high)| high.y).fold(f32::MIN, f32::max);
    let bottom = chunks.iter().map(|(_, low, _)| low.y).fold(f32::MAX, f32::min);
    let under = |x: f32, z: f32| chunks.iter().any(|(_, low, high)| (low.x..=high.x).contains(&x) && (low.z..=high.z).contains(&z));

    // Looking down from the window, anywhere it looks out to: no more black below
    // the horizon. Where it'd meet the lowest of the ground, so as far as it could be.
    let (middle, ..) = window(&level);
    let fog_end = environment_of(&level).fog_end;
    for turn in (-60..=60).step_by(5) {
        for down in [4.0f32, 10.0, 30.0] {
            let way = Quat::from_rotation_y((turn as f32).to_radians()) * Quat::from_rotation_x(down.to_radians()) * Vec3::Z;
            let far = (middle.y - bottom) / -way.y;
            let ground = middle + way * far;
            assert!(under(ground.x, ground.z), "nothing at {ground}, {turn} degrees round and {down} down");
            // Nearer the horizon it's further, where the fog hides everything.
            assert!(down > 4.0 || far > fog_end, "{far} m, the fog ends at {fog_end}");
        }
    }

    // The rain falls down to the grass by the window.
    let ObjectKind::Particles(rain) = &object(&level, "Rain").kind else { panic!() };
    let from = Transform::from(&object(&level, "Rain").transform).translation;
    assert_eq!(rain.gravity, 0.0);
    let lowest = from.y - rain.area[1] / 2.0 + rain.speed[1] * rain.life[0];
    assert!(lowest < top - 0.5, "the rain stops in the air at {lowest}");
    assert!(under(from.x, from.z + rain.area[2] / 2.0) && from.z - rain.area[2] / 2.0 < middle.z + 1.0, "over the grass");
    // Worked out on the graphics card, where nothing it does is left out (no Collision,
    // no Starts), with room for what it has out.
    assert_eq!(rain.simulate_on, nos_engine::particles::SimulateOn::GraphicsCard);
    assert!(!rain.collision.on, "particles on the graphics card don't hit the level");
    let most = rain.rate * rain.life[0].max(rain.life[1]) + rain.burst as f32;
    assert!(most < nos_engine::particles::gpu::MOST_ON_GRAPHICS_CARD as f32, "{most} out at once");
}

#[test]
fn the_woods_are_wet_grass_and_trees_lit_and_drawn_as_such() {
    let level = apartment();
    for name in ["Woods Ground", "Woods Trees"] {
        let woods = object(&level, name);
        assert_eq!(woods.folder, "Outside");
        assert!(woods.static_geometry, "{name}: baked per vertex");
        assert_eq!(woods.collision.filter, "No Collision", "{name}: to look at only, nothing to walk on");
        let materials = gltf_of(woods)["materials"].as_array().unwrap().clone();
        for material in materials.iter().filter(|m| m["name"].as_str().is_some_and(|n| n.starts_with("Wet"))) {
            let roughness = material["pbrMetallicRoughness"]["roughnessFactor"].as_f64().unwrap_or(1.0);
            assert!(roughness < 0.5, "{name}: {} is wet, shiny lit per pixel: {roughness}", material["name"]);
        }
        let cut_out = materials.iter().filter(|m| m["alphaMode"] == "MASK").count();
        assert!(cut_out >= 1, "{name}: leaves and blades are cut out, so they cast shadows");
    }
    let ground = gltf_of(object(&level, "Woods Ground"))["materials"].clone();
    let wet = ground.as_array().unwrap().iter().filter(|m| m["name"].as_str().is_some_and(|n| n.starts_with("Wet"))).count();
    assert_eq!(wet, 2, "the ground and the grass");

    let copies = |name: &str| object(&level, name).copies.clone();
    let full = |lit_as| Some(Leaves { lit_as, both_sides: true, full_far_away: true });
    let grass = copies("Woods Ground");
    assert_eq!(grass.len(), 1);
    assert_eq!((grass[0].mesh.as_str(), grass[0].leaves.clone()), ("Grass", full(LitAs::Ground)));
    assert!(grass[0].sway.as_ref().is_some_and(|sway| sway.distance > 0.0) && grass[0].together);
    let fog_end = environment_of(&level).fog_end;
    assert!(grass[0].hide.is_some_and(|hide| hide.gone <= fog_end), "thinned out by where the fog hides it");
    let trees = copies("Woods Trees");
    assert_eq!(trees.iter().map(|t| t.mesh.as_str()).collect::<Vec<_>>(), ["Alder", "Spruce"]);
    for tree in &trees {
        assert_eq!(tree.leaves, full(LitAs::Crown), "{}", tree.mesh);
        assert!(tree.sway.as_ref().is_some_and(|sway| sway.distance > 0.0) && tree.together, "{}", tree.mesh);
    }
    let layers = &object(&level, "Woods Ground").look.layers;
    assert!(layers.red.texture.is_some() && layers.green.texture.is_some(), "forest floor and mud where they're painted");
}
