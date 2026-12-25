//! The Add menu: everything that can be put in a level without a file.

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{actor::ActorData, prelude::*};

use crate::{
    camera::EditorCameraPose,
    details::{shape_name, shapes},
    outliner::look_of,
    theme::{self, icons},
    ui::place_object,
};

struct Group {
    name: &'static str,
    icon: &'static str,
    items: Vec<Item>,
}

struct Item {
    object: LevelObjectData,
    hint: &'static str,
}

fn item(name: &str, height: f32, kind: ObjectKind, hint: &'static str) -> Item {
    let object = LevelObjectData::new(name, Transform::from_xyz(0.0, height, 0.0), kind);
    Item { object, hint }
}

/// What there is, around 0, 0, 0 on the floor.
fn groups() -> Vec<Group> {
    let shape = |shape, color| ObjectKind::Primitive {
        shape,
        color,
        texture: None,
        vertex_color_is_lighting: true,
        glow: false,
        glow_brightness: 1.0,
    };
    let grey = [0.7, 0.7, 0.7, 1.0];
    let basic = shapes().into_iter().map(|s| {
        let mut item = item(shape_name(&s), half_height(&s), shape(s, grey), "");
        item.object = item.object.with_static();
        item
    });

    let thing = |name: &str, s: Shape, color, mass, hint| {
        let mut item = item(name, half_height(&s), shape(s, color), hint);
        item.object = item.object.with_blob_shadow().with_physics(mass);
        item
    };
    let cube = |size| Shape::Cuboid { size: [size; 3] };
    let mut ball = thing("Ball", Shape::Sphere { radius: 0.15 }, [0.75, 0.2, 0.15, 1.0], 0.5, "Bounces");
    if let Some(physics) = &mut ball.object.physics {
        physics.bounciness = 0.75;
    }
    let things = vec![
        thing("Crate", cube(0.8), [0.6, 0.42, 0.22, 1.0], 30.0, "Falls and can be pushed"),
        thing("Box", cube(0.4), [0.65, 0.52, 0.36, 1.0], 3.0, "Light, for stacking"),
        thing("Barrel", Shape::Cylinder { radius: 0.35, height: 1.0 }, [0.35, 0.4, 0.42, 1.0], 40.0, "Falls over"),
        ball,
        item("TV", 0.0, ObjectKind::Tv { video: None, camera: None }, "Choose its video under Properties"),
        item("Security Camera", 2.4, ObjectKind::Camera(SecurityCamera::default()), "Show what it sees on a TV: choose it under the TV's Properties"),
        item(
            "Sequence Player",
            1.0,
            ObjectKind::SequencePlayer(Default::default()),
            "Plays a sequence (a cutscene) as play starts, or when it's sent play: choose it under Properties",
        ),
        item("Panel", 1.0, ObjectKind::Panel(PlacedWidget::default()), "A sign, a screen or a keypad, that game code fills with widgets"),
    ];

    let lamp = |length| ObjectKind::PointLight {
        color: [1.0, 0.85, 0.6],
        intensity: 1.5,
        range: 6.0,
        mode: LightMobility::Baked,
        length,
        shadows: true,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: nos_engine::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: nos_engine::render::SHADOW_OFFSET,
        shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: nos_engine::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: Default::default(),
    };
    let mut spot = item(
        "Spot Light",
        2.5,
        ObjectKind::SpotLight {
            color: [1.0, 0.85, 0.6],
            intensity: 3.0,
            range: 8.0,
            angle: 35.0,
            mode: LightMobility::Baked,
            shadows: true,
            fog_glow: 1.0,
            fades_evenly: false,
            fade_curve: nos_engine::render::FADE_CURVE,
            shine: 1.0,
            bounce: 1.0,
            bulb_size: 0.0,
            shadow_offset: nos_engine::render::SPOT_SHADOW_OFFSET,
            shadow_offset_on_slopes: nos_engine::render::SPOT_SHADOW_OFFSET_ON_SLOPES,
            shadows_in_fog: true,
            warmth: nos_engine::render::WHITE_WARMTH,
            colour_from_warmth: false,
            groups: Default::default(),
        },
        "A cone, pointing down",
    );
    let down = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    spot.object.transform = (&Transform::from_xyz(0.0, 2.5, 0.0).with_rotation(down)).into();
    let mut flicker = item("Flickering Light", 2.0, lamp(0.0), "Dynamic, so it can change while playing");
    flicker.object.flicker = true;
    if let ObjectKind::PointLight { mode, .. } = &mut flicker.object.kind {
        *mode = LightMobility::Dynamic;
    }
    // As a new level's (`default_world_light`): turned to shine down at a slant.
    let new_level = nos_engine::level::default_world_light();
    let mut sun = item("Directional Light", 4.0, new_level[0].kind.clone(), "The sun or moon, on the whole level: turn it with the gizmo. The first one counts");
    sun.object.transform.rotation = new_level[0].transform.rotation;
    let lights = vec![
        item("Point Light", 2.0, lamp(0.0), "Shines all around, like a bulb"),
        item("Tube Light", 2.0, lamp(1.2), "Light bars and neon"),
        spot,
        flicker,
        sun,
        item("Ambient Light", 4.0, new_level[1].kind.clone(), "The light from all around, on the whole level. The first one counts"),
        // Unreal's Place Actors has its Lightmass Importance Volume under Volumes.
        item(
            "Bake Bounds",
            nos_engine::lightmap::BakeBounds::default().size[1] / 2.0,
            ObjectKind::BakeBounds(nos_engine::lightmap::BakeBounds::default()),
            "A box round where play is: lit per pixel, Bake Lighting keeps its light probes and bounced light to it, so it's quicker",
        ),
    ];

    let sky = |name, sky| item(name, 0.0, ObjectKind::Sky(sky), "One per level; the first one counts");
    let clouds = |name, clouds| item(name, 0.0, ObjectKind::Clouds(clouds), "With a real height and thickness");
    let effect = |name, height, particles, hint| item(name, height, ObjectKind::Particles(particles), hint);
    let skies = vec![
        item("Height Fog", 0.0, new_level[2].kind.clone(), "Far things fade to its colour, thicker below its height. The first one counts"),
        sky("Night Sky", Sky::night()),
        sky("Dusk Sky", Sky::dusk()),
        sky("Day Sky", Sky::day()),
        sky("Storm Sky", Sky::storm()),
        clouds("Clouds", Clouds::default()),
        clouds("Day Clouds", Clouds::day()),
        clouds("Storm Clouds", Clouds::storm()),
        effect("Rain", 8.0, Particles::rain(), "Falls 10 metres around it, through roofs too"),
        effect("Snow", 6.0, Particles::snow(), "Falls 10 metres around it, through roofs too"),
        effect("Mist", 0.3, Particles::mist(), "Low over the floor"),
    ];
    let effects = vec![
        effect("Dust", 1.3, Particles::dust(), "Specks in the air of a room"),
        effect("Smoke", 0.1, Particles::smoke(), ""),
        effect("Fire", 0.1, Particles::fire(), "Put a flickering light next to it"),
        effect("Sparks", 1.5, Particles::sparks(), "A broken lamp or socket"),
        // Unreal's Place Actors puts it under Visual Effects too.
        item(
            "Effect Volume",
            PostProcessVolume::default().size[1] / 2.0,
            ObjectKind::PostProcessVolume(PostProcessVolume::default()),
            "A box: its screen effects show while the view is in it. Choose them under Properties",
        ),
    ];

    let mut player = item("Player", 0.0, ObjectKind::Player, "Where you start");
    player.object = player.object.with_blob_shadow();
    let mut person = item("Person", 0.0, ObjectKind::Mannequin, "A stand-in, until there's a model");
    person.object = person.object.with_blob_shadow();
    let mut blocker = item("Invisible Wall", 1.5, shape(Shape::Cuboid { size: [2.0, 3.0, 0.2] }, [0.9, 0.3, 0.3, 0.35]), "Only shows in the editor; stops the player");
    blocker.object.hidden_in_game = true;

    let zone = |name, zone: SoundZone| {
        let height = zone.size[1] / 2.0;
        item(name, height, ObjectKind::SoundZone(zone), "A box in which everything echoes. Set its size under Properties")
    };

    vec![
        Group { name: "Shapes", icon: icons::SHAPES, items: basic.collect() },
        Group { name: "Things", icon: icons::CUBE, items: things },
        Group { name: "Lights", icon: icons::LIGHTBULB, items: lights },
        Group { name: "Sky and weather", icon: icons::CLOUD_MOON, items: skies },
        Group { name: "Effects", icon: icons::SPARKLE, items: effects },
        Group { name: "Sounds", icon: icons::SPEAKER_HIGH, items: vec![
            item("Sound", 1.0, ObjectKind::Sound(SoundSource::ambient("")), "Choose its file under Properties, or drag one in from Assets"),
            zone("Sound Zone", SoundZone::living_room()),
            zone("Bathroom Echo", SoundZone::bathroom()),
            zone("Corridor Echo", SoundZone::corridor()),
            zone("Cellar Echo", SoundZone::cellar()),
            zone("Hall Echo", SoundZone::hall()),
        ] },
        Group { name: "Characters", icon: icons::PERSON, items: vec![player, person] },
        Group { name: "Helpers", icon: icons::CUBE_TRANSPARENT, items: vec![
            blocker,
            // Unreal's Place Actors has its Nav Mesh Bounds Volume under Volumes.
            item(
                "Navigation Bounds",
                nos_engine::nav::NavigationBounds::default().size[1] / 2.0,
                ObjectKind::NavigationBounds(nos_engine::nav::NavigationBounds::default()),
                "A box round where characters find their way: the navigation mesh is built from what's in it, and moves go round what's in the way",
            ),
            item("Empty", 0.0, ObjectKind::Empty, "Only a place, for game code"),
        ] },
        // Filled from the game's classes in `add_menu`.
        Group { name: CUSTOM_SCRIPTS, icon: icons::CODE, items: Vec::new() },
    ]
}

/// One of everything the Create menu has, for tests.
#[cfg(test)]
pub fn one_of_each() -> Vec<LevelObjectData> {
    groups().into_iter().flat_map(|group| group.items).map(|item| item.object).collect()
}

/// The game's own classes (its mechanics, made in game code): each is added as
/// an Empty with the class attached. Nothing in it comes from the engine.
const CUSTOM_SCRIPTS: &str = "Custom Scripts";

/// From its middle to the floor it stands on.
fn half_height(shape: &Shape) -> f32 {
    match *shape {
        Shape::Plane { .. } => 0.0,
        Shape::Cuboid { size } | Shape::Ramp { size } | Shape::Stairs { size, .. } | Shape::WallWithHole { size, .. } => {
            size[1] / 2.0
        }
        Shape::Sphere { radius } => radius,
        Shape::Cylinder { height, .. } | Shape::Cone { height, .. } | Shape::Pipe { height, .. } => height / 2.0,
        Shape::Capsule { radius, length } => radius + length / 2.0,
        Shape::Torus { thickness, .. } => thickness / 2.0,
    }
}

/// The place on the floor the camera looks at, if it isn't far away.
fn in_front(camera: &Transform) -> Vec3 {
    let (eye, way) = (camera.translation, *camera.forward());
    let reach = if way.y < -0.05 && eye.y > 0.0 { -eye.y / way.y } else { 6.0 };
    (eye + way * reach.clamp(2.0, 18.0)).with_y(0.0)
}

pub fn add_menu(
    ui: &mut egui::Ui,
    pose: &EditorCameraPose,
    classes: &ActorRegistry,
    commands: &mut Commands,
) {
    let at = in_front(&pose.0);
    let mut add = |ui: &mut egui::Ui, mut object: LevelObjectData| {
        let place = Vec3::from(object.transform.translation) + at;
        object.transform.translation = place.to_array();
        place_object(commands, object);
        ui.close_menu();
    };
    ui.set_width(170.0);
    for group in groups() {
        ui.menu_button(format!("{}  {}", group.icon, group.name), |ui| {
            ui.set_width(170.0);
            for Item { object, hint } in group.items {
                let (icon, color) = look_of(&object.kind, false);
                let button = entry(ui, icon, color, &object.name);
                let button = if hint.is_empty() { button } else { button.on_hover_text(hint) };
                if button.clicked() {
                    add(ui, object);
                }
            }
            if group.name == CUSTOM_SCRIPTS {
                if classes.0.is_empty() {
                    ui.weak("The game has no classes yet");
                }
                for class in classes.0.keys() {
                    if entry(ui, icons::CODE, theme::kind::EVENT, class).clicked() {
                        let mut object = item(class, 0.0, ObjectKind::Empty, "").object;
                        object.actor = Some(ActorData::new(class));
                        add(ui, object);
                    }
                }
            }
        });
    }
}

fn entry(ui: &mut egui::Ui, icon: &str, color: egui::Color32, name: &str) -> egui::Response {
    let mut text = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(13.5);
    text.append(icon, 0.0, egui::TextFormat::simple(font.clone(), color));
    text.append(name, 8.0, egui::TextFormat::simple(font, theme::TEXT));
    ui.add(egui::Button::new(text).frame(false).min_size(egui::vec2(ui.available_width(), 22.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::{level::object_data, testing::test_app};

    #[test]
    fn where_the_camera_looks() {
        let camera = |x, y, z| Transform::from_xyz(0.0, 6.0, 16.0).looking_at(Vec3::new(x, y, z), Vec3::Y);
        assert!(in_front(&camera(0.0, 0.0, 2.0)).distance(Vec3::new(0.0, 0.0, 2.0)) < 0.01);
        assert_eq!(in_front(&camera(0.0, 6.0, 0.0)), Vec3::new(0.0, 0.0, 10.0));
        assert!(in_front(&camera(0.0, 0.0, -900.0)).z > -3.0);
    }

    #[test]
    fn everything_can_be_added_and_saved() {
        let mut app = test_app(60.0);
        let objects: Vec<_> = groups().into_iter().flat_map(|g| g.items).map(|i| i.object).collect();
        assert!(objects.len() > 35);
        for mut object in objects {
            // Rounded as it will be after a round trip.
            object.transform = (&Transform::from(&object.transform)).into();
            let id = spawn_object(app.world_mut(), &object);
            assert_eq!(object_data(app.world().entity(id)).as_ref(), Some(&object));
            let text = ron::to_string(&object).unwrap();
            assert_eq!(ron::from_str::<LevelObjectData>(&text).unwrap(), object);
            // Nothing falls through the floor it's put on.
            assert!(object.transform.translation[1] >= 0.0);
        }
    }
}
