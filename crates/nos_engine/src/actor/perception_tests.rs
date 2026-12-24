use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
    level::{object_data, spawn_object, LevelObjectData, ObjectKind, Shape},
    render::{NosEnvironment, NosPointLight},
    testing::{floor, run, solid, stop, test_app_with},
};

/// Writes down what it's told it sensed and lost; with `forget`, forgets all as
/// it's first told.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Watcher {
    forget: bool,
    /// Sets its hearing from code as it begins, before Properties' would be.
    own_hearing: bool,
    /// Sets only how much it hears through walls as it begins.
    own_walls: bool,
    /// Removes a pawn as it's first told it sees it.
    remove_seen: bool,
    #[serde(skip)]
    told: Vec<Stimulus>,
}

impl Actor for Watcher {
    const TICKS: bool = false;
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        if self.own_hearing {
            let me = ctx.me();
            assert!(ctx.hearing().set_range(me, 2.0));
        }
        if self.own_walls {
            let me = ctx.me();
            assert!(ctx.hearing().set_through_walls(me, 0.25));
        }
    }
    fn on_perception_changed(&mut self, ctx: &mut ActorContext, stimulus: &Stimulus) {
        self.told.push(stimulus.clone());
        if self.remove_seen && stimulus.sensed && stimulus.sense == Sense::Sight {
            ctx.world().despawn(stimulus.what);
        }
        if self.forget {
            ctx.perception().forget_all();
        }
    }
}

/// A pawn standing about, to be seen.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[require(Character)]
struct Body;

impl Actor for Body {
    const TICKS: bool = false;
}

fn app() -> App {
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Watcher>().add_actor::<Body>();
    });
    // No sun and no light from all around: only the lamps a test places light.
    let mut environment = app.world_mut().resource_mut::<NosEnvironment>();
    environment.sun_intensity = 0.0;
    environment.ambient_intensity = 0.0;
    spawn_object(app.world_mut(), &floor());
    app
}

/// A watcher at eye height 1 m at `at`, facing -Z, with `perception`.
fn watcher(app: &mut App, at: Vec3, perception: Perception, fields: &[(&str, &str)]) -> Entity {
    let mut data = ActorData::new("Watcher");
    for (field, value) in fields {
        data.set(field, value).unwrap();
    }
    let mut object = LevelObjectData::new("Watcher", Transform::from_translation(at + Vec3::Y), ObjectKind::Empty).with_actor(data);
    object.perception = perception;
    spawn_object(app.world_mut(), &object)
}

fn body(app: &mut App, at: Vec3) -> Entity {
    let object = LevelObjectData::new("Body", Transform::from_translation(at), ObjectKind::Empty).with_actor(ActorData::new("Body"));
    spawn_object(app.world_mut(), &object)
}

fn sight(sight: SightSense) -> Perception {
    Perception { sight: Some(sight), hearing: None }
}

fn put(app: &mut App, what: Entity, at: Vec3) {
    app.world_mut().get_mut::<Transform>(what).unwrap().translation = at;
    app.update();
}

fn ctx(app: &mut App, entity: Entity) -> ActorContext<'_> {
    ActorContext { ecs: app.world_mut(), entity }
}

/// What `of` was told, as (sensed, sense) in order, and then forgotten.
fn told(app: &mut App, of: Entity) -> Vec<(bool, Sense)> {
    let told = std::mem::take(&mut app.world_mut().get_mut::<Watcher>(of).unwrap().told);
    told.iter().map(|s| (s.sensed, s.sense)).collect()
}

const SEEN: (bool, Sense) = (true, Sense::Sight);
const LOST: (bool, Sense) = (false, Sense::Sight);

#[test]
fn sees_pawns_in_its_view_within_its_distance_and_is_told_as_they_come_and_go() {
    let mut app = app();
    let eyes = watcher(&mut app, Vec3::ZERO, sight(SightSense::default()), &[]);
    let pawn = body(&mut app, Vec3::new(0.0, 0.0, -5.0));
    run(&mut app, 0.1);
    assert_eq!(told(&mut app, eyes), [SEEN], "in front, 5 m");
    assert_eq!(ctx(&mut app, eyes).perception().perceived(Sense::Sight), [pawn]);
    let known = ctx(&mut app, eyes).perception().stimulus_of(pawn, Sense::Sight).unwrap();
    assert!(known.sensed && known.strength == 1.0 && known.tag.is_empty());
    assert!(known.at.abs_diff_eq(Vec3::new(0.0, 0.9, -5.0), 0.05), "its middle: {}", known.at);
    run(&mut app, 0.2);
    assert!(told(&mut app, eyes).is_empty(), "told once, not each frame it's seen");

    // Behind it, and to the side past 60 degrees: out of view.
    put(&mut app, pawn, Vec3::new(0.0, 0.0, 5.0));
    assert_eq!(told(&mut app, eyes), [LOST]);
    let lost = ctx(&mut app, eyes).perception().stimulus_of(pawn, Sense::Sight).unwrap();
    assert!(!lost.sensed && lost.at.z < -4.0, "lost where it was last seen: {}", lost.at);
    assert!(ctx(&mut app, eyes).perception().perceived(Sense::Sight).is_empty());
    put(&mut app, pawn, Vec3::new(5.0, 0.0, -2.5));
    assert!(told(&mut app, eyes).is_empty(), "65 degrees off");
    put(&mut app, pawn, Vec3::new(3.0, 0.0, -5.0));
    assert_eq!(told(&mut app, eyes), [SEEN], "31 degrees off");

    // Seen, it's kept out to the losing distance, and only seen again within the sight distance.
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -17.0));
    assert!(told(&mut app, eyes).is_empty(), "within the 18 m it keeps seeing");
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -19.0));
    assert_eq!(told(&mut app, eyes), [LOST]);
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -17.0));
    assert!(told(&mut app, eyes).is_empty(), "beyond the 15 m it sees");
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -14.0));
    assert_eq!(told(&mut app, eyes), [SEEN]);

    // Gone: lost.
    let mut c = ctx(&mut app, eyes);
    c.world().despawn(pawn);
    app.update();
    assert_eq!(told(&mut app, eyes), [LOST]);
    stop(&mut app);
    assert!(app.world().get::<Perceiving>(eyes).is_none(), "nothing kept after Stop");
}

#[test]
fn a_wall_hides_a_pawn_unless_it_needs_no_line_of_sight() {
    let mut app = app();
    let eyes = watcher(&mut app, Vec3::ZERO, sight(SightSense::default()), &[]);
    let clairvoyant = watcher(&mut app, Vec3::new(1.0, 0.0, 0.0), sight(SightSense { line_of_sight: false, ..default() }), &[]);
    spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [6.0, 4.0, 0.2] }, Transform::from_xyz(0.0, 2.0, -3.0)));
    // (Once the wall is solid.)
    run(&mut app, 0.1);
    let pawn = body(&mut app, Vec3::new(0.0, 0.0, -5.0));
    run(&mut app, 0.1);
    assert!(told(&mut app, eyes).is_empty(), "behind the wall");
    assert_eq!(told(&mut app, clairvoyant), [SEEN], "through it");
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -2.0));
    assert_eq!(told(&mut app, eyes), [SEEN], "in front of it");
}

#[test]
fn in_the_dark_a_pawn_is_seen_only_close_by_and_a_lamp_shows_it() {
    let mut app = app();
    let needs = SightSense { needs_light: 0.5, dark_distance: 3.0, ..default() };
    let eyes = watcher(&mut app, Vec3::ZERO, sight(needs), &[]);
    let pawn = body(&mut app, Vec3::new(0.0, 0.0, -8.0));
    run(&mut app, 0.1);
    assert!(told(&mut app, eyes).is_empty(), "8 m off in the dark");
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -2.5));
    assert_eq!(told(&mut app, eyes), [SEEN], "within the dark distance");
    put(&mut app, pawn, Vec3::new(0.0, 0.0, -8.0));
    assert_eq!(told(&mut app, eyes), [LOST]);

    // A lamp over where it stands.
    let lamp = NosPointLight { intensity: 2.0, range: 6.0, ..default() };
    let lamp = spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::from_xyz(0.0, 2.5, -8.0), ObjectKind::PointLight {
        color: [1.0; 3],
        intensity: lamp.intensity,
        range: lamp.range,
        mode: crate::render::LightMobility::Dynamic,
        length: 0.0,
        shadows: true,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: crate::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: crate::render::SHADOW_OFFSET,
        shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: crate::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: default(),
    }));
    run(&mut app, 0.1);
    let lit = ctx(&mut app, eyes).light().brightness_at(Vec3::new(0.0, 0.9, -8.0));
    assert!(lit > 0.5, "lit enough: {lit}");
    assert_eq!(told(&mut app, eyes), [SEEN]);
    assert!(ctx(&mut app, eyes).light().set_visible(lamp, false));
    run(&mut app, 0.1);
    assert_eq!(told(&mut app, eyes), [LOST], "the lamp off");
}

fn lamp_kind(intensity: f32, range: f32, shadows: bool) -> ObjectKind {
    ObjectKind::PointLight {
        color: [1.0; 3],
        intensity,
        range,
        mode: crate::render::LightMobility::Baked,
        length: 0.0,
        shadows,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: crate::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: crate::render::SHADOW_OFFSET,
        shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: crate::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: default(),
    }
}

#[test]
fn brightness_is_the_light_reaching_a_place_stopped_by_walls() {
    let mut app = app();
    let probe = spawn_object(app.world_mut(), &LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty));
    let here = Vec3::new(0.0, 1.0, 0.0);
    run(&mut app, 0.1);
    let lit = |app: &mut App, at: Vec3| ctx(app, probe).light().brightness_at(at);
    assert_eq!(lit(&mut app, here), 0.0, "no light at all");
    assert_eq!(lit(&mut app, Vec3::NAN), 0.0);

    // A Baked lamp 1 m off counts, fading with distance, none past its range.
    spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::from_xyz(1.0, 1.0, 0.0), lamp_kind(1.0, 4.0, true)));
    run(&mut app, 0.1);
    let near = lit(&mut app, here);
    let further = lit(&mut app, Vec3::new(-1.0, 1.0, 0.0));
    assert!(near > 0.3 && near < 1.0 && further > 0.0 && further < near, "{near}, {further}");
    assert_eq!(lit(&mut app, Vec3::new(-4.0, 1.0, 0.0)), 0.0, "out of its range");
    // A character doesn't stop it, a wall does, unless the lamp casts no shadows.
    body(&mut app, Vec3::new(0.5, 0.0, 0.0));
    run(&mut app, 0.1);
    assert_eq!(lit(&mut app, here), near, "a body in the way");
    spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [0.1, 3.0, 3.0] }, Transform::from_xyz(-0.5, 1.0, 0.0)));
    run(&mut app, 0.1);
    assert_eq!(lit(&mut app, Vec3::new(-1.0, 1.0, 0.0)), 0.0, "behind a wall");
    spawn_object(app.world_mut(), &LevelObjectData::new("Bare", Transform::from_xyz(-2.0, 1.0, 0.0), lamp_kind(1.0, 4.0, false)));
    run(&mut app, 0.1);
    assert!(lit(&mut app, here) > near, "a lamp without shadows shines through the wall");

    // The level's light from all around, and its sun.
    app.world_mut().resource_mut::<NosEnvironment>().ambient_intensity = 0.5;
    let (open, under) = (Vec3::new(-3.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0));
    let (with_ambient, under_the_wall) = (lit(&mut app, open), lit(&mut app, under));
    assert!(with_ambient > 0.0);
    app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 1.0;
    assert!(lit(&mut app, open) > with_ambient + 0.5, "the sun, nothing over it");
    assert_eq!(lit(&mut app, under), under_the_wall, "the wall's top in the way of the sun");

    // A spot light game code added: only in its cone.
    let torch = spawn_object(app.world_mut(), &LevelObjectData::new("Torch", Transform::from_xyz(10.0, 1.0, 0.0), ObjectKind::Empty));
    app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.0;
    app.world_mut().resource_mut::<NosEnvironment>().ambient_intensity = 0.0;
    assert!(ctx(&mut app, torch).light().add_spot_light(torch));
    run(&mut app, 0.1);
    assert!(lit(&mut app, Vec3::new(10.0, 1.0, -3.0)) > 0.1, "in front of it");
    assert_eq!(lit(&mut app, Vec3::new(10.0, 1.0, 3.0)), 0.0, "behind it");
}

#[test]
fn hearing_is_item_42s_with_each_noise_sensed_and_its_maker_lost_after_a_while() {
    let mut app = app();
    let ears = Perception { sight: None, hearing: Some(HearingSense { range: 8.0, through_walls: 0.5, remember_for: 1.0 }) };
    let listener = watcher(&mut app, Vec3::ZERO, ears.clone(), &[]);
    let own = watcher(&mut app, Vec3::new(0.0, 0.0, 30.0), ears, &[("own_hearing", "true")]);
    let maker = spawn_object(app.world_mut(), &LevelObjectData::new("Maker", Transform::from_xyz(5.0, 1.0, 0.0), ObjectKind::Empty));
    run(&mut app, 0.1);
    assert_eq!((ctx(&mut app, maker).hearing().range(listener), ctx(&mut app, maker).hearing().through_walls(listener)), (8.0, 0.5));
    assert_eq!(ctx(&mut app, own).hearing().range(own), 2.0, "its class's own, set first, kept");
    assert_eq!(ctx(&mut app, own).perception().hearing().range, 2.0, "and perception says so");

    ctx(&mut app, maker).hearing().emit(Vec3::new(5.0, 1.0, 0.0), 1.0, 0.0, "steps");
    app.update();
    let heard = std::mem::take(&mut app.world_mut().get_mut::<Watcher>(listener).unwrap().told);
    assert_eq!(heard.len(), 1);
    assert_eq!((heard[0].what, heard[0].sense, heard[0].sensed, heard[0].tag.as_str(), heard[0].strength), (maker, Sense::Hearing, true, "steps", 1.0));
    assert_eq!(ctx(&mut app, listener).perception().perceived(Sense::Hearing), [maker]);
    run(&mut app, 0.5);
    ctx(&mut app, maker).hearing().emit(Vec3::new(5.0, 1.0, 0.0), 1.0, 0.0, "again");
    app.update();
    assert_eq!(told(&mut app, listener), [(true, Sense::Hearing)], "each noise");
    run(&mut app, 0.9);
    assert!(told(&mut app, listener).is_empty(), "remembered for a second after the last");
    run(&mut app, 0.2);
    assert_eq!(told(&mut app, listener), [(false, Sense::Hearing)]);
    let lost = ctx(&mut app, listener).perception().stimulus_of(maker, Sense::Hearing).unwrap();
    assert!(!lost.sensed && lost.tag == "again" && lost.age >= 1.0, "{lost:?}");
    assert!(ctx(&mut app, listener).perception().stimulus_of(maker, Sense::Sight).is_none(), "never seen: it has no sight");
}

#[test]
fn a_class_that_sets_only_hearing_through_walls_still_hears_as_far_as_properties_say() {
    let mut app = app();
    let ears = Perception { sight: None, hearing: Some(HearingSense { range: 8.0, through_walls: 0.5, remember_for: 1.0 }) };
    let listener = watcher(&mut app, Vec3::ZERO, ears, &[("own_walls", "true")]);
    run(&mut app, 0.1);
    let hearing = ctx(&mut app, listener).perception().hearing();
    assert_eq!((hearing.range, hearing.through_walls), (8.0, 0.25));
}

#[test]
fn another_objects_code_setting_only_hearing_through_walls_first_leaves_properties_range() {
    let mut app = app();
    let ears = Perception { sight: None, hearing: Some(HearingSense { range: 8.0, through_walls: 0.5, remember_for: 1.0 }) };
    let listener = watcher(&mut app, Vec3::ZERO, ears, &[]);
    let other = spawn_object(app.world_mut(), &LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Empty));
    // Before the listener's first frame: a Hearing with only its share through walls.
    assert!(ctx(&mut app, other).hearing().set_through_walls(listener, 0.25));
    assert_eq!(ctx(&mut app, other).hearing().range(listener), 0.0, "not listening yet");
    run(&mut app, 0.1);
    assert_eq!((ctx(&mut app, other).hearing().range(listener), ctx(&mut app, other).hearing().through_walls(listener)), (8.0, 0.25));
}

#[test]
fn a_pawn_another_perceivers_class_removed_is_neither_seen_nor_lost_at_the_middle_of_the_level() {
    let mut app = app();
    // Needing no line of sight, the middle of the level (where a removed object would be) is in view of both.
    let eyes = SightSense { line_of_sight: false, ..default() };
    let one = watcher(&mut app, Vec3::new(0.0, 0.0, 5.0), sight(eyes), &[("remove_seen", "true")]);
    let other = watcher(&mut app, Vec3::new(1.0, 0.0, 5.0), sight(eyes), &[("remove_seen", "true")]);
    body(&mut app, Vec3::new(2.0, 0.0, 0.0));
    run(&mut app, 0.2);
    let mut told: Vec<Vec<Stimulus>> =
        [one, other].iter().map(|&of| std::mem::take(&mut app.world_mut().get_mut::<Watcher>(of).unwrap().told)).collect();
    told.sort_by_key(|t| std::cmp::Reverse(t.len()));
    assert!(told[1].is_empty(), "the second never saw it: {:?}", told[1]);
    assert_eq!(told[0].iter().map(|s| (s.sensed, s.sense)).collect::<Vec<_>>(), [SEEN, LOST], "the first saw it and lost it as it went");
    assert!(told[0][1].at.abs_diff_eq(Vec3::new(2.0, 0.9, 0.0), 0.05), "lost where it was last seen: {}", told[0][1].at);
}

#[test]
fn senses_are_turned_on_off_and_set_from_code_until_play_stops() {
    let mut app = app();
    // Placed without senses: none until code turns them on.
    let eyes = watcher(&mut app, Vec3::ZERO, Perception::default(), &[]);
    let pawn = body(&mut app, Vec3::new(0.0, 0.0, -5.0));
    run(&mut app, 0.1);
    assert!(told(&mut app, eyes).is_empty());
    assert!(!ctx(&mut app, eyes).perception().is_sense_enabled(Sense::Sight));
    assert_eq!(ctx(&mut app, eyes).perception().sight(), SightSense::default());
    assert!(ctx(&mut app, eyes).perception().set_sense_enabled(Sense::Sight, true));
    app.update();
    assert_eq!(told(&mut app, eyes), [SEEN]);

    // Set out of range: brought in.
    let odd = SightSense { distance: -1.0, lose_distance: f32::NAN, angle: 400.0, line_of_sight: false, needs_light: -2.0, dark_distance: 1.0 };
    assert!(ctx(&mut app, eyes).perception().set_sight(odd));
    let now = ctx(&mut app, eyes).perception().sight();
    assert_eq!(now, SightSense { distance: 0.0, lose_distance: 18.0, angle: 180.0, line_of_sight: false, needs_light: 0.0, dark_distance: 1.0 });
    assert!(ctx(&mut app, eyes).perception().set_sight(SightSense { distance: 2.0, lose_distance: 3.0, ..default() }));
    app.update();
    assert_eq!(told(&mut app, eyes), [LOST], "too far for it now");

    // Off: forgotten without being told.
    assert!(ctx(&mut app, eyes).perception().set_sight(SightSense::default()));
    app.update();
    assert_eq!(told(&mut app, eyes), [SEEN]);
    assert!(ctx(&mut app, eyes).perception().set_sense_enabled(Sense::Sight, false));
    app.update();
    assert!(told(&mut app, eyes).is_empty());
    assert!(ctx(&mut app, eyes).perception().stimulus_of(pawn, Sense::Sight).is_none());

    // Hearing turned on listens with what was set; turned off keeps it.
    let hearing = HearingSense { range: 4.0, through_walls: 0.0, remember_for: 2.0 };
    assert!(ctx(&mut app, eyes).perception().set_hearing(hearing));
    assert_eq!(ctx(&mut app, eyes).hearing().range(eyes), 0.0, "not listening while it's off");
    assert!(ctx(&mut app, eyes).perception().set_sense_enabled(Sense::Hearing, true));
    assert_eq!((ctx(&mut app, eyes).hearing().range(eyes), ctx(&mut app, eyes).hearing().through_walls(eyes)), (4.0, 0.0));
    assert!(ctx(&mut app, eyes).hearing().set_range(eyes, 6.0));
    assert_eq!(ctx(&mut app, eyes).perception().hearing(), HearingSense { range: 6.0, ..hearing }, "its hearing's own");
    assert!(ctx(&mut app, eyes).perception().set_sense_enabled(Sense::Hearing, false));
    assert_eq!(ctx(&mut app, eyes).perception().hearing().range, 6.0, "kept");

    // Gone: nothing to set.
    let mut c = ctx(&mut app, eyes);
    c.world().despawn(pawn);
    assert!(!ctx(&mut app, pawn).perception().set_sense_enabled(Sense::Sight, true));
    assert!(ctx(&mut app, pawn).perception().perceived(Sense::Sight).is_empty());
    stop(&mut app);
    assert!(app.world().get::<Perceiving>(eyes).is_none());
}

#[test]
fn forgetting_all_has_what_it_still_sees_seen_again() {
    let mut app = app();
    let eyes = watcher(&mut app, Vec3::ZERO, sight(SightSense::default()), &[("forget", "true")]);
    let pawn = body(&mut app, Vec3::new(0.0, 0.0, -5.0));
    app.update();
    app.update();
    assert_eq!(told(&mut app, eyes), [SEEN, SEEN], "seen again each time it looks");
    assert!(ctx(&mut app, eyes).perception().stimulus_of(pawn, Sense::Sight).is_none());
}

#[test]
fn perception_is_saved_with_the_object_only_when_it_has_a_sense() {
    let mut app = app();
    let placed = Perception { sight: Some(SightSense { angle: 45.0, ..default() }), hearing: Some(HearingSense::default()) };
    let eyes = watcher(&mut app, Vec3::ZERO, placed.clone(), &[]);
    let plain = watcher(&mut app, Vec3::X, Perception::default(), &[]);
    let saved = object_data(app.world().entity(eyes)).unwrap();
    assert_eq!(saved.perception, placed);
    let text = ron::to_string(&saved).unwrap();
    assert!(text.contains("angle:45.0"), "{text}");
    let back: LevelObjectData = ron::from_str(&text).unwrap();
    assert_eq!(back.perception, placed);
    let text = ron::to_string(&object_data(app.world().entity(plain)).unwrap()).unwrap();
    assert!(!text.contains("perception"), "none written: {text}");
    // A sense's settings left out of the file are its defaults.
    let read: Perception = ron::from_str("(sight: Some((distance: 4.0)))").unwrap();
    assert_eq!(read.sight, Some(SightSense { distance: 4.0, ..default() }));
    assert_eq!(read.hearing, None);
}
